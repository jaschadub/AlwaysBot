//! Loads the pictures of an answer (`alwaysbot_core::pictures` has the
//! rules): over https from public addresses only, without cookies or a
//! word about who asks, with limits on size and time.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use alwaysbot_core::links;
use alwaysbot_core::pictures::{self, PicturesConfig, Source, MAX_BYTES};

const MAX_REDIRECTS: usize = 4;
const TIME: Duration = Duration::from_secs(20);

/// What came of loading a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    /// It is in this file.
    Kept(PathBuf),
    /// It is on this site, which the user has not been asked about.
    Ask(String),
}

/// Loads the picture at `given`. `agreed` when the user clicked to load it.
pub async fn load(
    home: &Path,
    config: &PicturesConfig,
    given: &str,
    agreed: bool,
) -> Result<Loaded, String> {
    let source = pictures::source(given)?;
    if let Some(path) = pictures::kept(home, &source) {
        return Ok(Loaded::Kept(path));
    }
    let bytes = match &source {
        Source::File(path) => read(path)?,
        Source::Web(url) => {
            let may = |site: &str| agreed || config.knows(site);
            match fetch(url.clone(), may, links::is_public).await? {
                Fetched::Bytes(bytes) => bytes,
                Fetched::Ask(site) => return Ok(Loaded::Ask(site)),
            }
        }
    };
    pictures::keep(home, &source, &bytes).map(Loaded::Kept)
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let gone = |_| "the picture is not there".to_string();
    let about = std::fs::metadata(path).map_err(gone)?;
    if !about.is_file() {
        return Err("the picture is not there".to_string());
    }
    if about.len() > MAX_BYTES {
        return Err("the picture is too big".to_string());
    }
    std::fs::read(path).map_err(gone)
}

#[derive(Debug)]
enum Fetched {
    Bytes(Vec<u8>),
    Ask(String),
}

/// Fetches `url`, asking `may` about every site on the way and connecting
/// only to addresses `allow` accepts (`links::is_public` outside tests).
async fn fetch(
    mut url: url::Url,
    may: impl Fn(&str) -> bool,
    allow: fn(IpAddr) -> bool,
) -> Result<Fetched, String> {
    for _ in 0..=MAX_REDIRECTS {
        let site = url.host_str().unwrap_or_default().to_string();
        if !may(&site) {
            return Ok(Fetched::Ask(site));
        }
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .timeout(TIME)
            .user_agent(concat!("AlwaysBot/", env!("CARGO_PKG_VERSION")));
        let addresses = addresses(&url, allow).await?;
        if let Some(url::Host::Domain(name)) = url.host() {
            // Connect only to the addresses just checked.
            builder = builder.resolve_to_addrs(name, &addresses);
        }
        let mut response = builder
            .build()
            .map_err(|_| "the picture could not be loaded")?
            .get(url.clone())
            .header(
                reqwest::header::ACCEPT,
                "image/png,image/jpeg,image/webp,image/gif",
            )
            .send()
            .await
            .map_err(|_| format!("{site} could not be reached"))?;
        let status = response.status();
        if status.is_redirection() {
            let next = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|to| to.to_str().ok())
                .and_then(|to| url.join(to).ok())
                .ok_or("the picture's address leads nowhere")?;
            url = match pictures::source(next.as_str())? {
                Source::Web(next) => next,
                Source::File(_) => return Err("the picture's address leads nowhere".to_string()),
            };
            continue;
        }
        if !status.is_success() {
            return Err(format!("{site} answered {}", status.as_u16()));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "the picture stopped loading".to_string())?
        {
            bytes.extend_from_slice(&chunk);
            if bytes.len() as u64 > MAX_BYTES {
                return Err("the picture is too big".to_string());
            }
        }
        return Ok(Fetched::Bytes(bytes));
    }
    Err("the picture's address leads around too often".to_string())
}

/// Where `url` leads, once every address there is one `allow` accepts.
pub(crate) async fn addresses(
    url: &url::Url,
    allow: fn(IpAddr) -> bool,
) -> Result<Vec<SocketAddr>, String> {
    let port = url.port_or_known_default().unwrap_or(443);
    let found: Vec<SocketAddr> = match url.host() {
        Some(url::Host::Domain(name)) => tokio::net::lookup_host((name, port))
            .await
            .map_err(|_| format!("{name} could not be found"))?
            .collect(),
        Some(url::Host::Ipv4(ip)) => vec![(ip, port).into()],
        Some(url::Host::Ipv6(ip)) => vec![(ip, port).into()],
        None => Vec::new(),
    };
    if found.is_empty() || !found.iter().all(|one| allow(one.ip())) {
        return Err("only public web sites are read".to_string());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn an_unknown_site_is_asked_about_before_anything_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let config = PicturesConfig::default();
        let asked = load(dir.path(), &config, "https://evil.example/?q=secret", false).await;
        assert_eq!(asked, Ok(Loaded::Ask("evil.example".into())));
    }

    #[tokio::test]
    async fn a_file_is_shown_when_it_is_a_picture() {
        let dir = tempfile::tempdir().unwrap();
        let config = PicturesConfig::default();
        let (good, bad) = (dir.path().join("a.desktop"), dir.path().join("b.png"));
        std::fs::write(&good, b"\x89PNG\r\n\x1a\n....").unwrap();
        std::fs::write(&bad, "secret words").unwrap();
        let shown = load(dir.path(), &config, good.to_str().unwrap(), false).await;
        let Ok(Loaded::Kept(kept)) = shown else {
            panic!("{shown:?}")
        };
        assert!(
            kept.extension().is_some_and(|e| e == "png"),
            "named by kind"
        );
        assert!(load(dir.path(), &config, bad.to_str().unwrap(), true)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn addresses_and_every_redirect_are_checked() {
        let server = MockServer::start().await;
        Mock::given(path("/a.png"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"GIF89a".to_vec()))
            .mount(&server)
            .await;
        Mock::given(path("/away"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "https://evil.example/x"),
            )
            .mount(&server)
            .await;
        let url = |path: &str| url::Url::parse(&format!("{}{path}", server.uri())).unwrap();
        let known = |site: &str| site == "127.0.0.1";
        let got = fetch(url("/a.png"), known, |_| true).await.unwrap();
        assert!(matches!(got, Fetched::Bytes(bytes) if bytes == b"GIF89a"));
        let away = fetch(url("/away"), known, |_| true).await.unwrap();
        assert!(matches!(away, Fetched::Ask(site) if site == "evil.example"));
        let private = fetch(url("/a.png"), |_| true, links::is_public).await;
        assert!(private.unwrap_err().contains("public"));
    }
}
