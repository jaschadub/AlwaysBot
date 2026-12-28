//! Pictures in an answer. The brain writes `[picture: address | caption]`
//! or Markdown's `![caption](address)`; both become a line of the chat of
//! their own ([`line`]), which the windows draw as the picture and a
//! terminal prints as its address.
//!
//! Loading a picture from the web tells its site that it was looked at,
//! and an address can carry words along: a page the brain read could have
//! it "show" `https://evil.example/?q=<something private>`. So only
//! pictures from the sites in [`PicturesConfig`] load by themselves, and
//! any other waits for a click that names the site. Pictures on this
//! computer are shown right away. `alwaysbot_brain::pictures` does the
//! loading; what was loaded is kept in `pictures` in AlwaysBot's folder,
//! for the image viewer, until the conversation is cleared or the app
//! starts again.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{links, private};

/// Longest address or path of a picture.
pub const MAX_SOURCE: usize = 2048;
const MAX_CAPTION: usize = 120;
/// Largest picture shown.
pub const MAX_BYTES: u64 = 15 * 1024 * 1024;

/// `[pictures]` in config.toml.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PicturesConfig {
    /// Web sites whose pictures load without a click.
    pub sites: Vec<String>,
}

impl Default for PicturesConfig {
    fn default() -> Self {
        Self {
            sites: ["i.discogs.com", "i.scdn.co", "upload.wikimedia.org"]
                .map(str::to_string)
                .to_vec(),
        }
    }
}

impl PicturesConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Whether pictures of `site` load without a click.
    pub fn knows(&self, site: &str) -> bool {
        self.sites.iter().any(|one| one.eq_ignore_ascii_case(site))
    }
}

/// Where a picture is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Web(url::Url),
    File(PathBuf),
}

/// Whether `given` starts like a full path on one of Windows' drives:
/// `C:\Pictures` or `C:/Pictures`. A path to another computer
/// (`\\server\share`) does not, nor does one that depends on the folder a
/// program is in (`C:cover.png`).
pub fn on_a_drive(given: &str) -> bool {
    matches!(given.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
}

/// Reads an address (https only), a `file:///` address or a full path.
pub fn source(given: &str) -> Result<Source, String> {
    let given = given.trim();
    if given.len() > MAX_SOURCE {
        return Err("the picture's address is too long".to_string());
    }
    if let Some(rest) = given.strip_prefix("~/") {
        let home = crate::agent_access::home_folder().ok_or("there is no home folder")?;
        return Ok(Source::File(home.join(rest)));
    }
    if given.to_ascii_lowercase().starts_with("file:") {
        let url = url::Url::parse(given).map_err(|_| "that is not a file's address")?;
        // A host would be another computer.
        return match (url.host(), url.to_file_path()) {
            (None, Ok(path)) => Ok(Source::File(path)),
            _ => Err("only files on this computer are shown".to_string()),
        };
    }
    if given.starts_with('/') && !given.starts_with("//") && cfg!(unix) {
        return Ok(Source::File(PathBuf::from(given)));
    }
    if cfg!(windows) && on_a_drive(given) {
        return Ok(Source::File(PathBuf::from(given)));
    }
    let url = links::normalize(given).map_err(|why| why.to_string())?;
    if url.scheme() != "https" {
        return Err("only https addresses are shown as pictures".to_string());
    }
    Ok(Source::Web(url))
}

/// The line of the chat that shows a picture, or `None` when `given` is no
/// picture's address.
pub fn line(given: &str, caption: &str) -> Option<String> {
    let address = match source(given).ok()? {
        Source::Web(url) => url.to_string(),
        Source::File(path) => url::Url::from_file_path(path).ok()?.to_string(),
    };
    let address = address.replace('(', "%28").replace(')', "%29");
    let caption: String = caption
        .chars()
        .filter(|c| !matches!(c, '[' | ']' | '\\') && !c.is_control())
        .take(MAX_CAPTION)
        .collect();
    Some(format!("![{}]({address})", caption.trim()))
}

/// The first Markdown picture in `text`: where it is, its caption and its
/// address.
fn find(text: &str) -> Option<(std::ops::Range<usize>, &str, &str)> {
    let mut from = 0;
    while let Some(at) = text[from..].find("![").map(|at| at + from) {
        let inside = &text[at + 2..];
        if let Some((caption, rest)) = inside.split_once("](") {
            if let Some(end) = rest.find(')').filter(|_| !caption.contains('[')) {
                let length = 2 + caption.len() + 2 + end + 1;
                // An address may be followed by a title in quotes.
                let address = rest[..end].split_whitespace().next().unwrap_or_default();
                return Some((at..at + length, caption, address));
            }
        }
        from = at + 2;
    }
    None
}

/// Takes the Markdown pictures out of `text`: what is left to say, and a
/// line for each picture. One that cannot be shown leaves its caption.
pub fn split(text: &str) -> (String, Vec<String>) {
    let mut rest = text.to_string();
    let mut lines = Vec::new();
    while let Some((range, caption, address)) = find(&rest) {
        let shown = line(address, caption);
        let instead = if shown.is_some() {
            String::new()
        } else {
            caption.to_string()
        };
        lines.extend(shown);
        rest.replace_range(range, &instead);
    }
    (rest.trim().to_string(), lines)
}

/// Whether `text` ends inside a Markdown picture.
pub fn unfinished(text: &str) -> bool {
    text.rfind("![")
        .is_some_and(|at| !text[at..].contains(')') && text.len() - at <= MAX_SOURCE + MAX_CAPTION)
}

/// A picture's line for a line such as `Cover: https://example.com/a.jpg`,
/// whose only address is a picture's by its ending.
pub fn from_link_line(text: &str) -> Option<String> {
    let found = links::find_links(text);
    let [address] = found.as_slice() else {
        return None;
    };
    let url = url::Url::parse(address).ok()?;
    let path = url.path().to_ascii_lowercase();
    let is_picture = [".jpg", ".jpeg", ".png", ".webp", ".gif"]
        .iter()
        .any(|ending| path.ends_with(ending));
    let label = text.split("http").next().unwrap_or_default();
    let label = label.trim_matches(|c: char| "-*+•:<([ ".contains(c));
    is_picture.then(|| line(address, label))?
}

/// A picture's line in words, for a terminal; other lines as they are.
pub fn in_words(text: &str) -> String {
    match find(text) {
        Some((range, caption, address)) if range == (0..text.len()) => {
            let caption = if caption.is_empty() {
                "Picture"
            } else {
                caption
            };
            format!("{caption}: {address}")
        }
        _ => text.to_string(),
    }
}

/// The kind of picture in `bytes`, by how they start: its file ending and
/// type. Drawings that can hold scripts (SVG) are not among them.
pub fn kind(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(("jpg", "image/jpeg"))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(("gif", "image/gif"))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(("webp", "image/webp"))
    } else {
        None
    }
}

// --- What was loaded -------------------------------------------------------------

fn folder(home: &Path) -> PathBuf {
    home.join("pictures")
}

fn name(source: &Source) -> String {
    let text = match source {
        Source::Web(url) => url.to_string(),
        Source::File(path) => path.display().to_string(),
    };
    Sha256::digest(text.as_bytes())
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The copy of a picture that was loaded before.
pub fn kept(home: &Path, source: &Source) -> Option<PathBuf> {
    ["png", "jpg", "gif", "webp"]
        .iter()
        .map(|ending| folder(home).join(format!("{}.{ending}", name(source))))
        .find(|path| path.is_file())
}

/// Keeps a copy of a picture, named by what it is, so the desktop opens it
/// with the image viewer and nothing else.
pub fn keep(home: &Path, source: &Source, bytes: &[u8]) -> Result<PathBuf, String> {
    let (ending, _) = kind(bytes).ok_or("that is not a picture AlwaysBot can show")?;
    let path = folder(home).join(format!("{}.{ending}", name(source)));
    private::create_folder(&folder(home))
        .and_then(|()| private::write(&path, bytes))
        .map_err(|e| format!("could not keep the picture: {e}"))?;
    Ok(path)
}

/// Deletes every copy.
pub fn clear(home: &Path) {
    let _ = std::fs::remove_dir_all(folder(home));
}

#[cfg(test)]
mod tests {
    use super::*;

    const COVER: &str = "https://i.discogs.com/a/rs:fit/czM6.jpeg";

    #[test]
    fn only_safe_places_hold_pictures() {
        assert!(matches!(source(COVER), Ok(Source::Web(_))));
        for bad in [
            "http://example.com/a.png",
            "https://127.0.0.1/a.png",
            "https://localhost/a.png",
            "https://user:pw@example.com/a.png",
            "data:image/png;base64,AAAA",
            "javascript:alert(1)",
            "file://server/share/a.png",
            "//server/share/a.png",
            r"\\server\share\a.png",
            r"\\?\C:\a.png",
            "C:a.png",
            "a.png",
        ] {
            assert!(source(bad).is_err(), "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn files_become_addresses_a_line_can_hold() {
        let made = line("/tmp/my cover (1).png", "A [nice] one").unwrap();
        assert_eq!(made, "![A nice one](file:///tmp/my%20cover%20%281%29.png)");
        let (_, _, address) = find(&made).unwrap();
        assert_eq!(
            source(address),
            Ok(Source::File("/tmp/my cover (1).png".into()))
        );
    }

    #[test]
    fn full_paths_on_a_drive_are_told_apart() {
        for good in [r"C:\Users\Dana\a.png", "d:/a.png"] {
            assert!(on_a_drive(good), "{good}");
            assert_eq!(source(good).is_ok(), cfg!(windows), "{good}");
        }
        for bad in [
            "C:a.png",
            r"\\server\a.png",
            r"\a.png",
            "https://a.example/b",
            "",
            "C:",
        ] {
            assert!(!on_a_drive(bad), "{bad}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_path_on_a_drive_becomes_an_address_a_line_can_hold() {
        let given = r"C:\Users\Dana\my cover (1).png";
        let made = line(given, "Nice").unwrap();
        assert_eq!(
            made,
            "![Nice](file:///C:/Users/Dana/my%20cover%20%281%29.png)"
        );
        let (_, _, address) = find(&made).unwrap();
        assert_eq!(source(address), Ok(Source::File(given.into())));
    }

    #[test]
    fn pictures_are_taken_out_of_the_text() {
        let (rest, lines) = split(&format!("Here it is: ![Cover]({COVER} \"x\")"));
        assert_eq!(rest, "Here it is:");
        assert_eq!(lines, [format!("![Cover]({COVER})")]);
        let (rest, lines) = split("![The cover](cover.png) is blue");
        assert_eq!((rest.as_str(), lines.len()), ("The cover is blue", 0));
        assert!(unfinished("Look: ![Dr."));
        assert!(!unfinished("Look: ![a](b) Dr."));
    }

    #[test]
    fn a_link_to_a_picture_counts_as_one() {
        assert_eq!(
            from_link_line(&format!("- Cover: {COVER}")),
            Some(format!("![Cover]({COVER})"))
        );
        assert_eq!(from_link_line("Discogs: https://www.discogs.com/"), None);
        assert_eq!(
            in_words(&format!("![Cover]({COVER})")),
            format!("Cover: {COVER}")
        );
        assert_eq!(in_words("plain"), "plain");
    }

    #[test]
    fn copies_are_kept_by_what_they_are_and_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let from = source(COVER).unwrap();
        assert!(keep(dir.path(), &from, b"<svg onload=x>").is_err());
        assert_eq!(kept(dir.path(), &from), None);
        let path = keep(dir.path(), &from, b"GIF89a...").unwrap();
        assert!(path.extension().is_some_and(|e| e == "gif"));
        assert_eq!(kept(dir.path(), &from), Some(path));
        clear(dir.path());
        assert_eq!(kept(dir.path(), &from), None);
    }
}
