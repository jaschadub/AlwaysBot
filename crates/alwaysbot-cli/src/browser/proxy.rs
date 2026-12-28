//! The browser's only way out: a small web proxy on 127.0.0.1 that looks
//! up every name itself and connects to public addresses only, so no page,
//! redirect or script reaches this computer or the home network. It lives
//! as long as one page.
//!
//! A skill's script (`skills/run.rs`) gets the same proxy, held to `https://`
//! on the web sites the user allowed for it.

use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use alwaysbot_core::links;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

/// All of one page, both ways, its scripts included.
const MAX_BYTES: u64 = 40 * 1024 * 1024;
/// All of one command of a skill.
const MAX_SKILL_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_HEAD: usize = 64 * 1024;
const MAX_CONNECTIONS: usize = 128;
/// The first byte of every `https://` connection.
const TLS_HANDSHAKE: u8 = 0x16;

pub struct Proxy {
    pub port: u16,
    task: JoinHandle<()>,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        // The connections are in the task's own set and end with it.
        self.task.abort();
    }
}

impl Proxy {
    pub async fn start(allow: fn(IpAddr) -> bool) -> std::io::Result<Self> {
        Self::with(allow, None, MAX_BYTES).await
    }

    /// Only for tunnels to port 443 of `sites`, by their exact names.
    pub async fn for_sites(sites: Vec<String>) -> std::io::Result<Self> {
        Self::with(links::is_public, Some(sites.into()), MAX_SKILL_BYTES).await
    }

    async fn with(
        allow: fn(IpAddr) -> bool,
        sites: Option<Arc<[String]>>,
        most: u64,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let task = tokio::spawn(async move {
            let left = Arc::new(AtomicU64::new(most));
            let room = Arc::new(Semaphore::new(MAX_CONNECTIONS));
            let mut connections = tokio::task::JoinSet::new();
            loop {
                while connections.try_join_next().is_some() {}
                let Ok(permit) = room.clone().acquire_owned().await else {
                    return;
                };
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let (left, sites) = (left.clone(), sites.clone());
                connections.spawn(async move {
                    let _permit = permit;
                    let _ = serve(stream, allow, sites.as_deref(), &left).await;
                });
            }
        });
        Ok(Self { port, task })
    }
}

/// What the browser asks the proxy for.
#[derive(Debug, PartialEq, Eq)]
enum Wanted {
    /// A tunnel to a site, for `https://`.
    Tunnel(url::Url),
    /// One plain `http://` request, as it goes on to the site.
    Plain(url::Url, String),
}

/// Whether `wanted` stays within `sites`, when there is such a list.
fn within(wanted: &Wanted, sites: Option<&[String]>) -> bool {
    let Some(sites) = sites else { return true };
    match wanted {
        Wanted::Tunnel(url) => {
            url.port_or_known_default() == Some(443)
                && url
                    .host_str()
                    .is_some_and(|host| sites.iter().any(|site| site == host))
        }
        Wanted::Plain(..) => false,
    }
}

/// Reads the head of a request to the proxy. The address goes through the
/// page reader's own check, and only reading requests are passed on.
fn wanted(head: &str) -> Option<Wanted> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target, version) = (first.next()?, first.next()?, first.next()?);
    if !version.starts_with("HTTP/1.") || first.next().is_some() {
        return None;
    }
    if method == "CONNECT" {
        if target.contains(['/', '@', '?', '#']) {
            return None;
        }
        return links::normalize(&format!("https://{target}/"))
            .ok()
            .map(Wanted::Tunnel);
    }
    if !matches!(method, "GET" | "HEAD" | "OPTIONS") || !target.starts_with("http://") {
        return None;
    }
    let url = links::normalize(target).ok()?;
    let mut request = format!("{method} {}", url.path());
    if let Some(query) = url.query() {
        request.push_str(&format!("?{query}"));
    }
    request.push_str(" HTTP/1.1\r\n");
    for line in lines.take_while(|line| !line.is_empty()) {
        let name = line.split(':').next().unwrap_or_default().trim();
        let ours = ["connection", "proxy-connection", "proxy-authorization"];
        if !ours.iter().any(|header| name.eq_ignore_ascii_case(header)) {
            request.push_str(line);
            request.push_str("\r\n");
        }
    }
    // One request for each connection, so a second one cannot go to a site
    // that was not checked.
    request.push_str("Connection: close\r\n\r\n");
    Some(Wanted::Plain(url, request))
}

async fn serve(
    mut browser: TcpStream,
    allow: fn(IpAddr) -> bool,
    sites: Option<&[String]>,
    left: &AtomicU64,
) -> std::io::Result<()> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    // One byte at a time, so nothing after the head is swallowed.
    let mut reader = tokio::io::BufReader::new(&mut browser);
    let read = async {
        while !head.ends_with(b"\r\n\r\n") && head.len() < MAX_HEAD {
            if reader.read(&mut byte).await? == 0 {
                break;
            }
            head.push(byte[0]);
        }
        Ok::<_, std::io::Error>(())
    };
    tokio::time::timeout(Duration::from_secs(20), read).await??;
    let rest = reader.buffer().to_vec();
    // A refused tunnel gets an answer the browser reports as such; a refused
    // plain request gets none, or the page would take the refusal for the
    // site's own words.
    let tunnel = head.starts_with(b"CONNECT ");
    let request = wanted(&String::from_utf8_lossy(&head)).filter(|wanted| within(wanted, sites));
    let site = match &request {
        Some(Wanted::Tunnel(url) | Wanted::Plain(url, _)) => connect(url, allow).await,
        None => None,
    };
    let (Some(wanted), Some(mut site)) = (request, site) else {
        if tunnel {
            browser
                .write_all(
                    b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                )
                .await?;
        }
        return Ok(());
    };
    match wanted {
        Wanted::Tunnel(_) => {
            browser
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await?;
            // Only the start of a secure connection goes through: anything
            // else, such as an unencrypted web socket, has no business here.
            let mut start = rest;
            if start.is_empty() {
                start = vec![0u8; 16 * 1024];
                let n = browser.read(&mut start).await?;
                start.truncate(n);
            }
            if start.first() != Some(&TLS_HANDSHAKE) {
                return Ok(());
            }
            site.write_all(&start).await?;
            let (from_browser, to_browser) = browser.split();
            let (from_site, to_site) = site.split();
            tokio::try_join!(
                carry(from_browser, to_site, left),
                carry(from_site, to_browser, left)
            )?;
        }
        Wanted::Plain(_, request) => {
            site.write_all(request.as_bytes()).await?;
            carry(site, browser, left).await?;
        }
    }
    Ok(())
}

/// Connects to `url`'s host at an address that was just checked.
async fn connect(url: &url::Url, allow: fn(IpAddr) -> bool) -> Option<TcpStream> {
    let addresses = crate::lookup::public_addresses(url, allow).await.ok()?;
    let connect = TcpStream::connect(&addresses[..]);
    tokio::time::timeout(Duration::from_secs(8), connect)
        .await
        .ok()?
        .ok()
}

/// Copies until the end, or until the page has used up its share.
async fn carry(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    left: &AtomicU64,
) -> std::io::Result<()> {
    let mut buffer = vec![0u8; 16 * 1024];
    loop {
        let n = from.read(&mut buffer).await?;
        if n == 0 {
            return to.shutdown().await;
        }
        let spent = left.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
            left.checked_sub(n as u64)
        });
        if spent.is_err() {
            return Err(std::io::Error::other("the page is too big"));
        }
        to.write_all(&buffer[..n]).await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_to_the_proxy_are_read_strictly() {
        let tunnel = |target: &str| wanted(&format!("CONNECT {target} HTTP/1.1\r\n\r\n"));
        assert!(matches!(tunnel("a.example:443"), Some(Wanted::Tunnel(_))));
        for refused in [
            "127.0.0.1:443",
            "localhost:443",
            "192.168.1.1:8443",
            "[::1]:443",
            "router.lan:443",
            "169.254.169.254:80",
            "user@a.example:443",
            "a.example:443/x",
        ] {
            assert_eq!(tunnel(refused), None, "{refused}");
        }
        let head = "GET http://a.example/x?y=1 HTTP/1.1\r\nHost: a.example\r\n\
                    Proxy-Connection: keep-alive\r\n\r\n";
        let Some(Wanted::Plain(url, request)) = wanted(head) else {
            panic!("not read");
        };
        assert_eq!(url.as_str(), "http://a.example/x?y=1");
        assert_eq!(
            request,
            "GET /x?y=1 HTTP/1.1\r\nHost: a.example\r\nConnection: close\r\n\r\n"
        );
        for refused in [
            "POST http://a.example/ HTTP/1.1\r\n\r\n",
            "GET http://127.0.0.1:8080/ HTTP/1.1\r\n\r\n",
            "GET /v1/approvals HTTP/1.1\r\n\r\n",
            "GET ftp://a.example/ HTTP/1.1\r\n\r\n",
            "garbage",
            "",
        ] {
            assert_eq!(wanted(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_skill_reaches_only_its_own_sites() {
        let sites = ["api.example.com".to_string()];
        let ok = |head: &str| {
            within(
                &wanted(&format!("{head} HTTP/1.1\r\n\r\n")).unwrap(),
                Some(&sites),
            )
        };
        assert!(ok("CONNECT api.example.com:443"));
        assert!(ok("CONNECT API.example.com:443"));
        for refused in [
            "CONNECT api.example.com:22",
            "CONNECT example.com:443",
            "CONNECT api.example.com.evil.example:443",
            "GET http://api.example.com/",
        ] {
            assert!(!ok(refused), "{refused}");
        }
    }

    #[tokio::test]
    async fn a_private_address_gets_no_connection() {
        let proxy = Proxy::start(links::is_public).await.unwrap();
        for (request, wanted) in [
            ("CONNECT 10.0.0.1:443 HTTP/1.1\r\n\r\n", "HTTP/1.1 403"),
            ("GET http://127.0.0.1:1/ HTTP/1.1\r\n\r\n", ""),
        ] {
            let mut stream = TcpStream::connect(("127.0.0.1", proxy.port)).await.unwrap();
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            assert!(answer.starts_with(wanted), "{request}: {answer}");
            assert_eq!(answer.is_empty(), wanted.is_empty(), "{request}: {answer}");
        }
    }

    #[tokio::test]
    async fn a_page_that_sends_too_much_is_cut_off() {
        let left = AtomicU64::new(10);
        let mut out = Vec::new();
        assert!(carry(&b"12345678"[..], &mut out, &left).await.is_ok());
        assert!(carry(&b"12345678"[..], &mut out, &left).await.is_err());
        assert_eq!(out, b"12345678");
    }
}
