//! Unread mail in a Maildir on this computer, as mbsync, offlineimap,
//! getmail and others keep it for neomutt, mutt, aerc and friends.
//!
//! A message is a file: those in `new/` are unread, and so are those in
//! `cur/` whose name has no `S` (seen) flag. Counting needs only the file
//! names, so a large folder is cheap; only the newest few files are opened,
//! and of those only the From and Subject lines are read.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::brief::Mail;
use crate::paths::tilde;

/// Bytes read from the start of a message to find its header.
const HEADER_BYTES: u64 = 64 * 1024;

/// The inbox at `path`: the folder itself when it holds `cur` and `new`,
/// else the one `INBOX` (any case) folder inside it, or inside one of its
/// folders (one per account), as mbsync and offlineimap make them.
pub fn inbox(path: &Path) -> Result<PathBuf, String> {
    if is_maildir(path) {
        return Ok(path.to_path_buf());
    }
    if !path.is_dir() {
        return Err(format!("{} is not there", tilde(path)));
    }
    let mut found = Vec::new();
    let mut level = vec![path.to_path_buf()];
    for _ in 0..2 {
        let mut next = Vec::new();
        for folder in &level {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.flatten().take(500) {
                let p = entry.path();
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if name.starts_with('.') || !p.is_dir() {
                    continue;
                }
                if name == "inbox" && is_maildir(&p) {
                    found.push(p);
                } else if !is_maildir(&p) {
                    next.push(p);
                }
            }
        }
        if !found.is_empty() {
            break;
        }
        level = next;
    }
    found.sort();
    match found.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(format!(
            "{} is not a mail folder (no cur and new folders inside, and no INBOX)",
            tilde(path)
        )),
        several => Err(format!(
            "{} holds several inboxes; pick one, such as {}",
            tilde(path),
            tilde(&several[0])
        )),
    }
}

/// Whether `path` is one Maildir folder.
pub fn is_maildir(path: &Path) -> bool {
    path.join("cur").is_dir() && path.join("new").is_dir()
}

/// Whether a file name in `cur/` says the message was read, or deleted.
fn seen_or_trashed(name: &str) -> bool {
    // The flags follow ":2," (or "!2," / ";2," where ":" is not allowed).
    let flags = [":2,", "!2,", ";2,"]
        .iter()
        .find_map(|mark| name.rfind(mark).map(|at| &name[at + mark.len()..]));
    flags.is_some_and(|flags| flags.contains('S') || flags.contains('T'))
}

/// When a message arrived, from the seconds at the start of its file name,
/// else the file's time.
fn arrived(path: &Path) -> u64 {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
    match digits.parse::<u64>() {
        Ok(seconds) if digits.len() >= 9 => seconds,
        _ => std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs()),
    }
}

/// The unread messages' files in one Maildir folder.
fn unread_files(inbox: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for (sub, all) in [("new", true), ("cur", false)] {
        let folder = inbox.join(sub);
        let entries = std::fs::read_dir(&folder)
            .map_err(|e| format!("{} could not be read: {e}", tilde(&folder)))?;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || (!all && seen_or_trashed(&name)) {
                continue;
            }
            found.push(entry.path());
        }
    }
    Ok(found)
}

/// Sender and subject from the start of a message file, decoded.
pub fn sender_and_subject(file: &Path) -> Option<(String, String)> {
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .ok()?
        .take(HEADER_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    header_fields(&bytes)
}

/// From and Subject in raw header bytes.
pub fn header_fields(bytes: &[u8]) -> Option<(String, String)> {
    use mailparse::MailHeaderMap;
    let (headers, _) = mailparse::parse_headers(bytes).ok()?;
    let from = headers.get_first_value("From").unwrap_or_default();
    let subject = headers.get_first_value("Subject").unwrap_or_default();
    Some((one_line(&from), one_line(&subject)))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How many unread messages the Maildir at `path` holds, and the sender
/// and subject of the newest `top`.
pub fn unread(path: &Path, top: usize) -> Result<Mail, String> {
    let inbox = inbox(path)?;
    let mut files = unread_files(&inbox)?;
    let count = files.len();
    // Only the newest are opened; sort by arrival once.
    let mut dated: Vec<(u64, PathBuf)> = files.drain(..).map(|f| (arrived(&f), f)).collect();
    dated.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let top = dated
        .iter()
        .take(top)
        .filter_map(|(_, file)| sender_and_subject(file))
        .collect();
    Ok(Mail {
        unread: count,
        more: false,
        top,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn message(dir: &Path, sub: &str, name: &str, from: &str, subject: &str) {
        std::fs::write(
            dir.join(sub).join(name),
            format!("Return-Path: <x@y>\r\nFrom: {from}\r\nSubject: {subject}\r\n\r\nBody\r\n"),
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn counts_unread_and_lists_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = dir.path().join("Personal").join("INBOX");
        for sub in ["cur", "new", "tmp"] {
            std::fs::create_dir_all(inbox.join(sub)).unwrap();
        }
        message(
            &inbox,
            "new",
            "1765600000.1.host",
            "Dana Smith <dana@example.com>",
            "Lunch?",
        );
        message(
            &inbox,
            "cur",
            "1765500000.2.host:2,",
            "bob@example.com",
            "=?utf-8?B?Q2Fmw6k=?= plans",
        );
        message(
            &inbox,
            "cur",
            "1765400000.3.host:2,FS",
            "Old <o@e.com>",
            "Read already",
        );
        message(
            &inbox,
            "cur",
            "1765300000.4.host:2,T",
            "Gone <g@e.com>",
            "Deleted",
        );
        message(
            &inbox,
            "cur",
            "1765200000.5.host!2,F",
            "Win <w@e.com>",
            "Flagged, not read",
        );
        let mail = unread(&dir.path().join("Personal"), 2).unwrap();
        assert_eq!(mail.unread, 3);
        assert_eq!(
            mail.top,
            [
                (
                    "Dana Smith <dana@example.com>".to_string(),
                    "Lunch?".to_string()
                ),
                ("bob@example.com".to_string(), "Café plans".to_string()),
            ]
        );
        // One account below: its INBOX is found from the top.
        assert_eq!(unread(dir.path(), 0).unwrap().unread, 3);
        for sub in ["cur", "new"] {
            std::fs::create_dir_all(dir.path().join("Work/Inbox").join(sub)).unwrap();
        }
        let why = unread(dir.path(), 3).unwrap_err();
        assert!(why.contains("several inboxes"), "{why}");
        assert!(unread(&dir.path().join("missing"), 3).is_err());
    }

    #[test]
    fn flags_are_read_from_the_name() {
        assert!(seen_or_trashed("123.x:2,RS"));
        assert!(!seen_or_trashed("123.x:2,F"));
        assert!(!seen_or_trashed("123.x"));
        assert!(seen_or_trashed("123.x;2,S"));
    }
}
