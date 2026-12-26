//! The rules of the opt-in browser (`browse_page`): which program it is,
//! how it is started, and which of a page's requests may go out.
//!
//! The browser is an installed Chrome, Chromium, Brave or Edge, started
//! without a window, with an empty profile made for one page and deleted
//! after it. It never sees the user's own profile, sign-ins or tabs. What
//! runs it (the sandbox, the filtering proxy, the talking to it) is
//! `alwaysbot-cli/src/browser.rs`; nothing here starts anything.

use std::path::{Path, PathBuf};

use crate::program;

/// The programs looked for, in this order.
const PROGRAMS: [&str; 8] = [
    "google-chrome-stable",
    "google-chrome",
    "chromium",
    "chromium-browser",
    "brave-browser-stable",
    "brave-browser",
    "microsoft-edge-stable",
    "microsoft-edge",
];

/// Why no browser can be started, in words that say what to do.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Missing {
    #[error(
        "no browser found: install Chrome, Chromium, Brave or Edge as a normal package \
         (Firefox cannot be used for this)"
    )]
    None,
    #[error(
        "{0} is a snap, which cannot start inside AlwaysBot's sandbox: install Chrome, Brave \
         or Edge as a .deb, or name another program with `alwaysbot search browser on --program`"
    )]
    Snap(String),
    #[error("there is no program {0}")]
    NotFound(String),
}

/// Whether `program` starts a snap: a link into snapd, or Ubuntu's
/// `chromium-browser`, a script that does.
fn is_snap(program: &Path) -> bool {
    if program.starts_with("/snap") {
        return true;
    }
    let Ok(real) = program.canonicalize() else {
        return false;
    };
    if real.starts_with("/snap") || real.file_name().is_some_and(|name| name == "snap") {
        return true;
    }
    let mut start = Vec::new();
    use std::io::Read;
    let read = std::fs::File::open(&real).and_then(|f| f.take(4096).read_to_end(&mut start));
    read.is_ok() && start.starts_with(b"#!") && start.windows(9).any(|bytes| bytes == b"/snap/bin")
}

/// The browser to start: the one the user named, else the first installed
/// one that can run in the sandbox.
pub fn find(configured: &str) -> Result<PathBuf, Missing> {
    find_with(configured, program::find)
}

fn find_with(configured: &str, look: impl Fn(&str) -> Option<PathBuf>) -> Result<PathBuf, Missing> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let found = look(configured).ok_or_else(|| Missing::NotFound(configured.to_string()))?;
        return if is_snap(&found) {
            Err(Missing::Snap(configured.to_string()))
        } else {
            Ok(found)
        };
    }
    let mut snap = None;
    for name in PROGRAMS {
        match look(name) {
            Some(found) if is_snap(&found) => snap = snap.or(Some(name)),
            Some(found) => return Ok(found),
            None => {}
        }
    }
    Err(snap.map_or(Missing::None, |name| Missing::Snap(name.to_string())))
}

/// How the browser is started: no window, a profile of its own in
/// `profile`, spoken to over a pipe (never a port others could reach), and
/// every connection through the filtering proxy on `proxy_port`, those to
/// this computer included. Its own sandbox stays on: there is no
/// `--no-sandbox` here and there must never be one.
pub fn arguments(profile: &Path, proxy_port: u16) -> Vec<String> {
    let mut args = vec![
        format!("--user-data-dir={}", profile.display()),
        format!("--proxy-server=http://127.0.0.1:{proxy_port}"),
    ];
    args.extend(
        [
            "--headless",
            "--remote-debugging-pipe",
            "--proxy-bypass-list=<-loopback>",
            "--disable-quic",
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
            "--block-new-web-contents",
            "--no-first-run",
            "--no-default-browser-check",
            "--no-pings",
            "--disable-extensions",
            "--disable-default-apps",
            "--disable-sync",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-client-side-phishing-detection",
            "--disable-domain-reliability",
            "--disable-breakpad",
            "--disable-crash-reporter",
            "--metrics-recording-only",
            "--disable-dev-shm-usage",
            "--disable-gpu",
            "--mute-audio",
            "--password-store=basic",
            "--use-mock-keychain",
            "--window-size=1280,2000",
            "about:blank",
        ]
        .map(String::from),
    );
    args
}

/// Whether a request a page makes may go out: only ones that read, and
/// nothing the text does not need (pictures, fonts, sound, video). `kind`
/// is the browser's own name for what the request is for.
pub fn may_go_out(method: &str, url: &str, kind: &str) -> bool {
    let scheme = url.split(':').next().unwrap_or_default();
    let web = ["http", "https", "data", "blob", "about"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s));
    let reads = ["GET", "HEAD", "OPTIONS"].contains(&method);
    let needed = !matches!(
        kind,
        "Image" | "Media" | "Font" | "Ping" | "WebSocket" | "CSPViolationReport"
    );
    web && reads && needed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_requests_that_read_go_out() {
        assert!(may_go_out("GET", "https://a.example/", "Document"));
        assert!(may_go_out("GET", "https://a.example/app.js", "Script"));
        assert!(may_go_out("HEAD", "http://a.example/", "Fetch"));
        for (method, url, kind) in [
            ("POST", "https://a.example/buy", "Fetch"),
            ("PUT", "https://a.example/", "XHR"),
            ("DELETE", "https://a.example/", "XHR"),
            ("GET", "file:///etc/passwd", "Document"),
            ("GET", "chrome://settings", "Document"),
            ("GET", "https://a.example/x.png", "Image"),
            ("GET", "wss://a.example/", "WebSocket"),
        ] {
            assert!(!may_go_out(method, url, kind), "{method} {url} {kind}");
        }
    }

    #[test]
    fn it_starts_with_an_empty_profile_a_pipe_and_its_own_sandbox() {
        let args = arguments(Path::new("/tmp/x"), 4321);
        assert!(args.contains(&"--user-data-dir=/tmp/x".to_string()));
        assert!(args.contains(&"--remote-debugging-pipe".to_string()));
        assert!(args.contains(&"--proxy-server=http://127.0.0.1:4321".to_string()));
        assert!(args.contains(&"--proxy-bypass-list=<-loopback>".to_string()));
        assert!(!args
            .iter()
            .any(|a| a.contains("no-sandbox") || a.contains("debugging-port")));
    }

    #[cfg(unix)]
    #[test]
    fn snaps_are_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        let snap = file(
            "chromium-browser",
            "#!/bin/sh\nexec /snap/bin/chromium \"$@\"\n",
        );
        let brave = file("brave", "#!/bin/sh\nexec /opt/brave/brave \"$@\"\n");
        let both = |name: &str| match name {
            "chromium-browser" => Some(snap.clone()),
            "brave-browser" => Some(brave.clone()),
            _ => None,
        };
        assert_eq!(find_with("", both), Ok(brave.clone()));
        let only_snap = |name: &str| (name == "chromium-browser").then(|| snap.clone());
        assert_eq!(
            find_with("", only_snap),
            Err(Missing::Snap("chromium-browser".into()))
        );
        assert!(find_with("chromium-browser", both).is_err());
        assert_eq!(find_with("", |_| None), Err(Missing::None));
        assert_eq!(
            find_with("nope", |_| None),
            Err(Missing::NotFound("nope".into()))
        );
    }
}
