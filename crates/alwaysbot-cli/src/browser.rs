//! The opt-in browser behind the `browse_page` tool: opens one page in an
//! installed Chrome or Chromium and reads the text it shows.
//!
//! It exists for pages the page reader finds empty because a script builds
//! them. Each page gets a browser of its own, held in from three sides:
//!
//! - **The system** (`jail.rs`): Landlock lets the browser and everything
//!   it starts write only to its temporary profile and read only programs
//!   and system files, so the user's home folder, with their real browser
//!   profile in it, is out of reach. The browser's own sandbox stays on.
//! - **The network** (`proxy.rs`): every connection goes through a proxy in
//!   this process that reaches public addresses only, like the page reader,
//!   and stops after a set amount. Landlock allows TCP to that proxy alone
//!   (Linux 6.7 and newer).
//! - **The page** (`devtools.rs`): requests that do more than read are
//!   dropped, downloads refused, dialogs dismissed and new windows closed.
//!   Nothing clicks, types or signs in.
//!
//! Which program is started and which requests may go out is decided in
//! `alwaysbot_core::browser`.

mod devtools;
pub mod jail;
pub mod proxy;

use std::net::IpAddr;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime};

use alwaysbot_core::{browser, links, readable};
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;
use tokio::net::UnixStream;

use crate::lookup::{kind_of, NOTE};

/// One page from start to finish.
const TOTAL_SECONDS: u64 = 45;
/// The most text handed back to the model.
const MAX_TEXT_CHARS: usize = 16_000;
/// The most links handed back.
const MAX_LINKS: usize = 40;
const MAX_LINK_CHARS: usize = 500;
const MAX_LINK_TEXT: usize = 80;
/// What the profile folders are called, in the temporary folder.
const PROFILE_PREFIX: &str = "alwaysbot-browser-";
/// Profile folders older than this were left behind by a crash.
const STALE: Duration = Duration::from_secs(60 * 60);

/// How a page is opened.
pub struct Opener {
    /// The browser.
    pub program: PathBuf,
    /// The `alwaysbot` program, started once more to close the jail around
    /// itself and become the browser.
    pub jailer: PathBuf,
    /// Where the browser's folder for a page is made.
    pub folder: PathBuf,
    /// Which addresses may be reached (`links::is_public` outside tests).
    pub allow: fn(IpAddr) -> bool,
}

impl Opener {
    /// With the user's browser, or why there is none.
    pub fn new(configured: &str) -> Result<Self, String> {
        Ok(Self {
            program: browser::find(configured).map_err(|why| why.to_string())?,
            jailer: std::env::current_exe().map_err(|e| format!("could not start: {e}"))?,
            folder: std::env::temp_dir(),
            allow: links::is_public,
        })
    }

    /// Opens `url` and returns what the page shows, in the page reader's
    /// form plus its links.
    pub async fn open(&self, url: &url::Url) -> Result<Value, String> {
        tokio::time::timeout(Duration::from_secs(TOTAL_SECONDS), self.open_inner(url))
            .await
            .map_err(|_| "the page took too long to load".to_string())?
    }

    async fn open_inner(&self, url: &url::Url) -> Result<Value, String> {
        // A clear answer for a private or unknown address, before a
        // browser starts. The proxy checks again.
        crate::lookup::public_addresses(url, self.allow).await?;
        let profile = Profile::new(&self.folder)?;
        let proxy = proxy::Proxy::start(self.allow)
            .await
            .map_err(|_| "could not start the browser's proxy".to_string())?;
        let failed = |_| "could not start the browser".to_string();
        let (ours, theirs_in) = UnixStream::pair().map_err(failed)?;
        let (answers, theirs_out) = UnixStream::pair().map_err(failed)?;
        let mut command = tokio::process::Command::new(&self.jailer);
        command
            .args(["search", "browser-jail", "--program"])
            .arg(&self.program)
            .arg("--profile")
            .arg(&profile.0)
            .arg("--proxy-port")
            .arg(proxy.port.to_string())
            // Nothing of the user's: no tokens, no session bus, no display.
            .env_clear()
            .envs(
                ["PATH", "LANG", "LC_ALL", "TZ"]
                    .into_iter()
                    .filter_map(|name| Some((name, std::env::var_os(name)?))),
            )
            .env("HOME", &profile.0)
            .env("TMPDIR", &profile.0)
            .current_dir(&profile.0)
            .stdin(Stdio::from(blocking(theirs_in).map_err(failed)?))
            .stdout(Stdio::from(blocking(theirs_out).map_err(failed)?))
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().map_err(failed)?;
        // Ours must be the only copies left, or a browser that ends is not
        // noticed.
        drop(command);
        // Read all along, or a talkative browser would wait for room.
        let complaints = child.stderr.take().map(|mut stderr| {
            tokio::spawn(async move {
                let mut text = Vec::new();
                let _ = (&mut stderr).take(64 * 1024).read_to_end(&mut text).await;
                let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
                String::from_utf8_lossy(&text).into_owned()
            })
        });
        let page = devtools::read_page(ours, answers, url).await;
        let page = match page {
            Err(devtools::Failed::Gone) => {
                let _ = child.start_kill();
                let text = match complaints {
                    Some(read) => tokio::time::timeout(Duration::from_secs(2), read)
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .unwrap_or_default(),
                    None => String::new(),
                };
                Err(why_it_ended(&text))
            }
            Err(devtools::Failed::Page(why)) => Err(why),
            Ok(page) => Ok(page),
        };
        let _ = child.kill().await;
        page_json(page?)
    }
}

/// A socket's file descriptor for another program, which expects reads that
/// wait.
fn blocking(socket: UnixStream) -> std::io::Result<OwnedFd> {
    let socket = socket.into_std()?;
    socket.set_nonblocking(false)?;
    Ok(socket.into())
}

/// Why the browser ended before it answered, from what it printed.
fn why_it_ended(stderr: &str) -> String {
    if let Some(line) = stderr.lines().find_map(|l| l.strip_prefix(jail::REFUSED)) {
        return line.trim().to_string();
    }
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("no usable sandbox") || lower.contains("without --no-sandbox") {
        return "the browser could not turn on its own sandbox, so it was not used; use Chrome, \
                Brave, Edge or Chromium installed as a normal package, not as root"
            .to_string();
    }
    "the browser ended before it opened the page; `alwaysbot search browse <address>` tries it by \
     hand"
        .to_string()
}

/// The browser's folder for one page, deleted with everything in it.
struct Profile(PathBuf);

impl Profile {
    fn new(parent: &Path) -> Result<Self, String> {
        sweep(parent, SystemTime::now());
        let name = uuid::Uuid::new_v4().simple().to_string();
        let folder = parent.join(format!("{PROFILE_PREFIX}{}", &name[..16]));
        let failed = |_| "could not make the browser's folder".to_string();
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&folder)
            .map_err(failed)?;
        // The jail names folders by where they really are.
        let real = folder.canonicalize().map_err(failed)?;
        Ok(Self(real))
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        // The browser's helpers end a moment after it does and may still
        // be writing.
        let folder = self.0.clone();
        let clean = move || {
            for _ in 0..20 {
                match std::fs::remove_dir_all(&folder) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    _ => return,
                }
            }
        };
        if std::fs::remove_dir_all(&self.0).is_err() {
            std::thread::spawn(clean);
        }
    }
}

/// Deletes profiles a crash left behind. Others' cannot be deleted from a
/// shared temporary folder, and links are not followed.
fn sweep(parent: &Path, now: SystemTime) {
    for entry in std::fs::read_dir(parent).into_iter().flatten().flatten() {
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(PROFILE_PREFIX));
        let old = entry.metadata().is_ok_and(|meta| {
            meta.is_dir()
                && meta
                    .modified()
                    .ok()
                    .and_then(|at| now.duration_since(at).ok())
                    .is_some_and(|age| age > STALE)
        });
        if ours && old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// What the page showed, as the answer for the model.
fn page_json(page: devtools::Shown) -> Result<Value, String> {
    if let Some(status) = page.status.filter(|status| *status >= 400) {
        return Err(format!("the page answered {status}"));
    }
    if kind_of(&page.kind).is_none() {
        return Err(format!(
            "that link is not a text page ({}); only web pages and plain text are read",
            page.kind
        ));
    }
    let clean = |text: &str| alwaysbot_core::text::clean_controls(text).into_owned();
    let (text, cut) = readable::cut_to(clean(&page.text).trim(), MAX_TEXT_CHARS);
    let mut found: Vec<Value> = Vec::new();
    let mut seen = vec![page.url.clone()];
    for (label, address) in &page.links {
        if found.len() >= MAX_LINKS {
            break;
        }
        let Ok(address) = links::normalize(address) else {
            continue;
        };
        let address = address.to_string();
        let label = clean(label)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if label.is_empty() || address.len() > MAX_LINK_CHARS || seen.contains(&address) {
            continue;
        }
        let label: String = label.chars().take(MAX_LINK_TEXT).collect();
        found.push(json!({"text": label, "url": address}));
        seen.push(address);
    }
    Ok(json!({
        "url": page.url,
        "title": clean(&page.title),
        "text": text,
        "cut": cut || page.cut,
        "links": found,
        "note": NOTE,
    }))
}

/// The addresses in an answer's `links`.
pub fn links_of(answer: &Value) -> Vec<String> {
    answer["links"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|link| link["url"].as_str().map(str::to_string))
        .collect()
}

#[cfg(test)]
mod tests;
