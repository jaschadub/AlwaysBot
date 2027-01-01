//! The page reader's rules: which links it may open.
//!
//! A link may be opened only if it appeared in something the user sent in
//! this conversation or in a search result, never because the model or a
//! page made it up. Both are kept for [`KEEP_SECONDS`]: the user's links in
//! a small file in AlwaysBot's folder (filled by `take_turn`), and search
//! answers where Symbiont stores them (`[tool.evidence]` in the search
//! manifest). On top of that only `http`/`https` addresses without a user
//! name, to public addresses only, are opened; the helper resolves the name
//! and checks every address it gets, and again after every redirect.

use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::paths::Paths;
use crate::web::{BROWSER_TOOL, EVIDENCE_FOLDER, READER_TOOL};

/// How long a link stays openable: long enough for one conversation.
pub const KEEP_SECONDS: u64 = 12 * 60 * 60;
/// The most links kept at once; the oldest go first.
const MAX_LINKS: usize = 300;
/// The longest address taken.
const MAX_URL: usize = 2048;
const FILE: &str = "web-links.json";
/// Links on pages the browser showed, which only the browser may open.
const PAGE_FILE: &str = "browser-links.json";

/// Why a link is not opened, in words for the model to pass on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("that is not a web address")]
    NotAnAddress,
    #[error("only http:// and https:// pages can be read")]
    Scheme,
    #[error("addresses with a user name or password are not opened")]
    UserInfo,
    #[error(
        "that address is on this computer or a private network, which the page reader never opens"
    )]
    Private,
    #[error("that link did not come from the user or a search result in this conversation, so it is not opened; ask the user to paste it")]
    NotListed,
}

/// Whether an address is on the public internet. Everything else, this
/// computer, private networks, link-local and cloud metadata addresses,
/// multicast and reserved ranges, counts as private. Addresses that carry
/// an IPv4 address inside are judged by it.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        // Carrier-grade NAT, where some cloud metadata services live.
        || (a == 100 && (b & 0xc0) == 64)
        // IETF protocol assignments.
        || (a == 192 && b == 0 && c == 0)
        // Benchmarking.
        || (a == 198 && (b & 0xfe) == 18)
        // Reserved, including broadcast.
        || a >= 240)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let s = ip.segments();
    let embedded = |hi: u16, lo: u16| Ipv4Addr::from((u32::from(hi) << 16) | u32::from(lo));
    // NAT64 carries an IPv4 address in its last 32 bits, 6to4 in bits 16-48.
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        return public_v4(embedded(s[6], s[7]));
    }
    // NAT64 inside one network, and addresses translated from IPv4.
    if s[..3] == [0x64, 0xff9b, 1] || s[..6] == [0, 0, 0, 0, 0xffff, 0] {
        return false;
    }
    if s[0] == 0x2002 {
        return public_v4(embedded(s[1], s[2]));
    }
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        // IPv4-compatible (deprecated) and other addresses under ::/96.
        || s[..6] == [0, 0, 0, 0, 0, 0]
        // Unique local, link-local and the old site-local.
        || (s[0] & 0xfe00) == 0xfc00
        || (s[0] & 0xffc0) == 0xfe80
        || (s[0] & 0xffc0) == 0xfec0
        // Documentation, Teredo and other special 2001::/23 space.
        || (s[0] == 0x2001 && s[1] == 0x0db8)
        || (s[0] == 0x2001 && s[1] < 0x0200))
}

/// The address in a fixed form: no fragment, lowercase scheme and host,
/// default ports dropped. Anything that is not an http(s) address without
/// a user name is refused.
pub fn normalize(text: &str) -> Result<url::Url, Refused> {
    let text = text.trim();
    if text.len() > MAX_URL || text.chars().any(char::is_control) {
        return Err(Refused::NotAnAddress);
    }
    let mut url = url::Url::parse(text).map_err(|_| Refused::NotAnAddress)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Refused::Scheme);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Refused::UserInfo);
    }
    match url.host() {
        None => return Err(Refused::NotAnAddress),
        Some(url::Host::Ipv4(ip)) if !is_public(ip.into()) => return Err(Refused::Private),
        Some(url::Host::Ipv6(ip)) if !is_public(ip.into()) => return Err(Refused::Private),
        Some(url::Host::Domain(name)) if is_local_name(name) => return Err(Refused::Private),
        _ => {}
    }
    url.set_fragment(None);
    Ok(url)
}

/// Names that never point at the public internet.
fn is_local_name(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    name == "localhost"
        || !name.contains('.')
        || [
            ".localhost",
            ".local",
            ".lan",
            ".internal",
            ".home.arpa",
            ".home",
            ".corp",
        ]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

/// The web addresses written in a piece of text, in order and once each.
/// Punctuation that usually ends a sentence or wraps a link is left off.
pub fn find_links(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(start) = find_scheme(rest) {
        let candidate = &rest[start..];
        let end = candidate
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`' | '\\'))
            .unwrap_or(candidate.len());
        let mut link = &candidate[..end];
        loop {
            let trimmed = link.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
            let unopened = (trimmed.ends_with(')') && !trimmed.contains('('))
                || (trimmed.ends_with(']') && !trimmed.contains('['));
            let trimmed = if unopened {
                &trimmed[..trimmed.len() - 1]
            } else {
                trimmed
            };
            if trimmed == link {
                break;
            }
            link = trimmed;
        }
        if let Ok(url) = normalize(link) {
            let url = url.to_string();
            if !found.contains(&url) {
                found.push(url);
            }
        }
        rest = &candidate[end.max(1)..];
    }
    found
}

fn find_scheme(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    match (lower.find("https://"), lower.find("http://")) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The links in a search answer: the result addresses of SearXNG, Tavily
/// and Ollama (`results[].url`) and of Brave (`web.results[].url`), plus
/// any address in a coding agent's text answer (`answer`). Only result
/// addresses count; pictures and icons in the same answer do not.
pub fn result_links(answer: &Value) -> Vec<String> {
    let mut links = Vec::new();
    let lists = [&answer["results"], &answer["web"]["results"]];
    for list in lists {
        for item in list.as_array().into_iter().flatten() {
            if let Some(url) = item["url"].as_str() {
                if let Ok(url) = normalize(url) {
                    links.push(url.to_string());
                }
            }
        }
    }
    if let Some(text) = answer["answer"].as_str() {
        links.extend(find_links(text));
    }
    links.dedup();
    links
}

fn now_seconds(now: SystemTime) -> u64 {
    now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    url: String,
    /// Seconds since 1970 when it was seen.
    at: u64,
}

/// Links seen in the user's messages and in the coding agent's answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Links {
    links: Vec<Entry>,
}

impl Links {
    pub fn path(paths: &Paths) -> PathBuf {
        paths.home.join(FILE)
    }

    /// The links on pages the browser opened. They count only for the
    /// browser, which asks before each page: a page may point anywhere, and
    /// the page reader does not ask.
    pub fn page_path(paths: &Paths) -> PathBuf {
        paths.home.join(PAGE_FILE)
    }

    /// The list in a file; a missing or unreadable file is an empty list.
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let partial = path.with_extension("json.partial");
        crate::private::write(&partial, text)?;
        fs::rename(partial, path)
    }

    /// Adds links; returns how many were new.
    pub fn add(&mut self, links: &[String], now: SystemTime) -> usize {
        let at = now_seconds(now);
        let mut new = 0;
        for url in links {
            match self.links.iter_mut().find(|entry| entry.url == *url) {
                Some(entry) => entry.at = at,
                None => {
                    self.links.push(Entry {
                        url: url.clone(),
                        at,
                    });
                    new += 1;
                }
            }
        }
        self.prune(now);
        new
    }

    /// Drops links older than [`KEEP_SECONDS`] and the oldest beyond
    /// [`MAX_LINKS`].
    pub fn prune(&mut self, now: SystemTime) {
        let oldest = now_seconds(now).saturating_sub(KEEP_SECONDS);
        self.links.retain(|entry| entry.at >= oldest);
        self.links.sort_by_key(|entry| std::cmp::Reverse(entry.at));
        self.links.truncate(MAX_LINKS);
    }

    pub fn contains(&self, url: &str, now: SystemTime) -> bool {
        let oldest = now_seconds(now).saturating_sub(KEEP_SECONDS);
        self.links
            .iter()
            .any(|entry| entry.url == url && entry.at >= oldest)
    }

    pub fn len(&self) -> usize {
        self.links.len()
    }

    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }
}

/// Where Symbiont keeps tool evidence: `TOOLCLAD_EVIDENCE_DIR`, else
/// `symbiont-evidence-<uid>` in the temporary folder, as Symbiont 3.0
/// does. `uid` is the user's number.
pub fn evidence_root(configured: Option<&str>, uid: u32) -> PathBuf {
    match configured.filter(|dir| !dir.trim().is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => std::env::temp_dir().join(format!("symbiont-evidence-{uid}")),
    }
}

/// The result links of the search answers Symbiont kept under `root` in
/// the last [`KEEP_SECONDS`]. Older answers are deleted on the way.
///
/// The default place is in the temporary folder, where anyone on the
/// computer can make a folder first, so one that belongs to someone else
/// than `uid`, or that others may write to, counts as empty.
pub fn evidence_links(root: &Path, uid: Option<u32>, now: SystemTime) -> Vec<String> {
    let mut links = Vec::new();
    if !own_folder(root, uid) || !own_folder(&root.join(EVIDENCE_FOLDER), uid) {
        return links;
    }
    let folder = root.join(EVIDENCE_FOLDER);
    let Ok(entries) = fs::read_dir(&folder) else {
        return links;
    };
    let keep = Duration::from_secs(KEEP_SECONDS);
    for entry in entries.flatten() {
        let path = entry.path();
        let file = path.join("output");
        // Symlinks are not followed: Symbiont never makes any here.
        let Ok(meta) = fs::symlink_metadata(&file) else {
            continue;
        };
        if !meta.file_type().is_file() || meta.len() > 8 * 1024 * 1024 {
            continue;
        }
        let age = meta
            .modified()
            .ok()
            .and_then(|at| now.duration_since(at).ok())
            .unwrap_or_default();
        if age > keep {
            let _ = fs::remove_file(&file);
            let _ = fs::remove_dir(&path);
            continue;
        }
        if let Some(answer) = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        {
            links.extend(result_links(&answer));
        }
    }
    links
}

/// Whether `folder` is a real folder of the user `uid` that not everyone
/// may write to. Without a `uid` the owner is not looked at.
#[cfg(unix)]
fn own_folder(folder: &Path, uid: Option<u32>) -> bool {
    use std::os::unix::fs::MetadataExt;
    fs::symlink_metadata(folder).is_ok_and(|meta| {
        meta.is_dir() && uid.is_none_or(|uid| meta.uid() == uid) && meta.mode() & 0o002 == 0
    })
}

#[cfg(not(unix))]
fn own_folder(folder: &Path, _uid: Option<u32>) -> bool {
    fs::symlink_metadata(folder).is_ok_and(|meta| meta.is_dir())
}

/// Remembers the links in a message the user sent, for the page reader.
/// Does nothing unless the reader or the browser is set up in the Symbiont project. The
/// file holds addresses only, never the message.
pub fn note_user_links(paths: &Paths, text: &str) {
    let tools = paths.symbiont().join("tools");
    let on = |tool: &str| tools.join(format!("{tool}.clad.toml")).exists();
    if !on(READER_TOOL) && !on(BROWSER_TOOL) {
        return;
    }
    let found = find_links(text);
    if found.is_empty() {
        return;
    }
    let path = Links::path(paths);
    let mut links = Links::load(&path);
    links.add(&found, SystemTime::now());
    let _ = links.save(&path);
}

/// Forgets every link the user sent and every link on a page the browser
/// opened, as `/clear` does with the conversation.
pub fn forget_user_links(paths: &Paths) {
    let _ = fs::remove_file(Links::path(paths));
    let _ = fs::remove_file(Links::page_path(paths));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn only_public_addresses_count_as_public() {
        for private in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.100.200",
            "0.0.0.0",
            "0.1.2.3",
            "224.0.0.1",
            "255.255.255.255",
            "240.0.0.1",
            "192.0.0.8",
            "198.18.0.1",
            "192.0.2.1",
            "::1",
            "::",
            "fe80::1",
            "fc00::1",
            "fd12:3456::1",
            "ff02::1",
            "fec0::1",
            "2001:db8::1",
            "2001::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::127.0.0.1",
            "64:ff9b::a9fe:a9fe",
            "2002:7f00:1::",
            "64:ff9b:1::a00:1",
            "::ffff:0:127.0.0.1",
        ] {
            assert!(!is_public(ip(private)), "{private}");
        }
        for public in [
            "1.1.1.1",
            "93.184.216.34",
            "100.128.0.1",
            "2606:4700:4700::1111",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
            "2002:808:808::",
        ] {
            assert!(is_public(ip(public)), "{public}");
        }
    }

    #[test]
    fn addresses_are_checked_and_normalized() {
        assert_eq!(
            normalize("HTTPS://Example.COM:443/a?b=1#top")
                .unwrap()
                .as_str(),
            "https://example.com/a?b=1"
        );
        let refused = |text: &str, why: Refused| assert_eq!(normalize(text), Err(why), "{text}");
        refused("ftp://example.com/x", Refused::Scheme);
        refused("file:///etc/passwd", Refused::Scheme);
        refused("javascript:alert(1)", Refused::Scheme);
        refused("https://user:pw@example.com/", Refused::UserInfo);
        refused("http://127.0.0.1:8080/", Refused::Private);
        refused("http://[::1]/", Refused::Private);
        refused("http://169.254.169.254/latest/meta-data", Refused::Private);
        refused("http://2130706433/", Refused::Private);
        refused("http://0x7f.1/", Refused::Private);
        refused("http://localhost:11434/", Refused::Private);
        refused("http://printer.local/", Refused::Private);
        refused("http://nas/", Refused::Private);
        refused("not a link", Refused::NotAnAddress);
        refused(
            &format!("https://example.com/{}", "a".repeat(3000)),
            Refused::NotAnAddress,
        );
    }

    #[test]
    fn links_are_found_in_text() {
        let text = "Look at https://example.com/a_(b), and (https://news.example.org/x?y=1). \
                    Also http://example.net/page. and https://example.com/a_(b) again, \
                    <https://wrapped.example.com/> but not http://192.168.1.1/ or ftp://x.";
        assert_eq!(
            find_links(text),
            [
                "https://example.com/a_(b)",
                "https://news.example.org/x?y=1",
                "http://example.net/page",
                "https://wrapped.example.com/",
            ]
        );
        assert!(find_links("no links here").is_empty());
        assert_eq!(
            find_links("[sources] Moon: https://en.wikipedia.org/wiki/Moon"),
            ["https://en.wikipedia.org/wiki/Moon"]
        );
    }

    #[test]
    fn search_answers_give_their_result_links_only() {
        let searxng = json!({"query": "x", "results": [
            {"url": "https://a.example.com/1", "title": "A", "content": "see https://evil.example/"},
            {"url": "http://10.0.0.1/admin", "title": "private"},
            {"title": "no url"}
        ], "infoboxes": [{"img_src": "https://img.example.com/i.png"}]});
        assert_eq!(result_links(&searxng), ["https://a.example.com/1"]);
        let brave = json!({"query": {"original": "x"}, "web": {"results": [
            {"url": "https://b.example.com/", "title": "B", "profile": {"img": "https://imgs.example/x"}}
        ]}});
        assert_eq!(result_links(&brave), ["https://b.example.com/"]);
        let agent = json!({"answer": "It is 5.\nSources:\nhttps://c.example.com/page"});
        assert_eq!(result_links(&agent), ["https://c.example.com/page"]);
    }

    #[test]
    fn the_list_forgets_old_links() {
        let start = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut links = Links::default();
        assert_eq!(links.add(&["https://a.example/".into()], start), 1);
        assert_eq!(links.add(&["https://a.example/".into()], start), 0);
        assert!(links.contains("https://a.example/", start));
        assert!(!links.contains("https://b.example/", start));
        let later = start + Duration::from_secs(KEEP_SECONDS + 1);
        assert!(!links.contains("https://a.example/", later));
        links.prune(later);
        assert!(links.is_empty());

        let many: Vec<String> = (0..MAX_LINKS + 20)
            .map(|i| format!("https://e.example/{i}"))
            .collect();
        links.add(&many, start);
        assert_eq!(links.len(), MAX_LINKS);
    }

    #[test]
    fn the_list_survives_a_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        assert!(Links::load(&path).is_empty());
        let now = SystemTime::now();
        let mut links = Links::default();
        links.add(&["https://a.example/".into()], now);
        links.save(&path).unwrap();
        assert!(Links::load(&path).contains("https://a.example/", now));
        fs::write(&path, "not json").unwrap();
        assert!(Links::load(&path).is_empty());
    }

    #[test]
    fn evidence_gives_recent_search_results() {
        let root = tempfile::tempdir().unwrap();
        let call = root.path().join(EVIDENCE_FOLDER).join("1-abc");
        fs::create_dir_all(&call).unwrap();
        fs::write(
            call.join("output"),
            json!({"results": [{"url": "https://found.example/x"}]}).to_string(),
        )
        .unwrap();
        let other = root.path().join(EVIDENCE_FOLDER).join("2-def");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("output"), "not json").unwrap();
        let now = SystemTime::now();
        assert_eq!(
            evidence_links(root.path(), None, now),
            ["https://found.example/x"]
        );
        // A day later the answer is too old and is removed.
        let later = now + Duration::from_secs(KEEP_SECONDS + 60);
        assert!(evidence_links(root.path(), None, later).is_empty());
        assert!(!call.exists());
        assert!(evidence_links(&root.path().join("missing"), None, now).is_empty());
    }

    #[test]
    fn user_links_are_kept_only_with_the_reader() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let path = Links::path(&paths);
        note_user_links(&paths, "read https://a.example/");
        assert!(!path.exists());
        let tools = paths.symbiont().join("tools");
        fs::create_dir_all(&tools).unwrap();
        fs::write(tools.join("read_page.clad.toml"), "").unwrap();
        note_user_links(&paths, "read https://a.example/ please");
        assert!(Links::load(&path).contains("https://a.example/", SystemTime::now()));
        forget_user_links(&paths);
        assert!(!path.exists());
    }

    #[test]
    fn the_evidence_root_follows_symbiont() {
        assert_eq!(evidence_root(Some("/x/y"), 5), PathBuf::from("/x/y"));
        assert!(evidence_root(None, 1000).ends_with("symbiont-evidence-1000"));
        assert!(evidence_root(Some(" "), 7).ends_with("symbiont-evidence-7"));
    }

    #[cfg(unix)]
    #[test]
    fn search_answers_are_read_only_from_the_users_own_folder() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let root = tempfile::tempdir().unwrap();
        let call = root.path().join(EVIDENCE_FOLDER).join("call");
        fs::create_dir_all(&call).unwrap();
        fs::write(
            call.join("output"),
            r#"{"results":[{"url":"https://example.com/a"}]}"#,
        )
        .unwrap();
        let mine = fs::metadata(root.path()).unwrap().uid();
        let now = SystemTime::now();
        assert_eq!(evidence_links(root.path(), Some(mine), now).len(), 1);
        assert!(evidence_links(root.path(), Some(mine + 1), now).is_empty());
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o777)).unwrap();
        assert!(evidence_links(root.path(), Some(mine), now).is_empty());
        let link = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        std::os::unix::fs::symlink(root.path(), link.path().join("l")).unwrap();
        assert!(evidence_links(&link.path().join("l"), Some(mine), now).is_empty());
    }
}
