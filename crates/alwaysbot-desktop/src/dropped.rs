//! Files dropped on the bot, read as text in Rust
//! (`alwaysbot_core::document`), whether the page hands over the bytes or
//! the desktop a `file://` address. Only the one file dropped is read, as
//! text; nothing next to it.

use std::path::PathBuf;

pub use alwaysbot_core::document::{text_of, MAX_FILE_BYTES};

/// The path in a `file://` address, such as one a file manager gives for a
/// dragged file.
pub fn path_of(uri: &str) -> Result<PathBuf, String> {
    let uri = uri
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'));
    let rest = uri
        .and_then(|uri| {
            uri.strip_prefix("file://")
                .or_else(|| uri.strip_prefix("FILE://"))
        })
        .ok_or("that is not a file address")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return Err("only files on this computer can be read".to_string());
    }
    let bytes = percent_decode(rest)?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
    }
    // Windows writes a drive as `file:///C:/Users/...`.
    #[cfg(not(unix))]
    {
        let text =
            String::from_utf8(bytes).map_err(|_| "the file name could not be read".to_string())?;
        let b = text.as_bytes();
        let drive = b.len() >= 3 && b[1].is_ascii_alphabetic() && b[2] == b':';
        Ok(PathBuf::from(if drive { &text[1..] } else { &text[..] }))
    }
}

fn percent_decode(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = text
                .get(at + 1..at + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .ok_or("the file address is garbled")?;
            out.push(hex);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    if out.contains(&0) {
        return Err("the file address is garbled".to_string());
    }
    Ok(out)
}

/// Reads the one file at a `file://` address: its name and its text. Only
/// a plain file is read, never a folder or a device.
pub fn read_uri(uri: &str) -> Result<(String, String), String> {
    let path = path_of(uri)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "that file".to_string());
    let meta = std::fs::metadata(&path).map_err(|e| format!("I could not open {name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name} is not a file I can read."));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{name} is too big for me to read."));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("I could not read {name}: {e}"))?;
    let text = text_of(&name, &bytes)?;
    Ok((name, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `file://` address as file managers write it, `file:///C:/...` on
    /// Windows.
    fn file_uri(path: &std::path::Path) -> String {
        let text = path.display().to_string().replace('\\', "/");
        let slash = if text.starts_with('/') { "" } else { "/" };
        format!("file://{slash}{text}").replace(' ', "%20")
    }

    #[test]
    fn a_file_address_is_read_once_and_only_as_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("my notes.md");
        std::fs::write(&file, "Buy paint").unwrap();
        let uri = file_uri(&file);
        let (name, text) = read_uri(&format!("# comment\n{uri}\n")).unwrap();
        assert_eq!(name, "my notes.md");
        assert!(text.contains("Buy paint"));
        let folder = file_uri(dir.path());
        assert!(read_uri(&folder).unwrap_err().contains("not a file"));
        assert!(read_uri("https://example.com/a.pdf").is_err());
        assert!(read_uri("file://server/share/a.pdf").is_err());
        assert!(read_uri("file:///tmp/a%00b").is_err());
    }
}
