//! Finds calendars and mail already on this computer, for the settings
//! window to offer: Maildir folders (from mbsync, offlineimap and neomutt
//! settings, and the usual places), notmuch, an IMAP account named in
//! neomutt's settings, and .ics folders (from vdirsyncer and khal settings,
//! and the usual places). Only file names and settings files are read, and
//! never a password.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::paths::tilde;
use crate::{ics, maildir};

/// One thing found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    /// "calendar" or "mail".
    pub part: &'static str,
    /// `calendar_from` or `mail_from`: "files", "folder", "notmuch", "imap".
    pub from: &'static str,
    /// The path for "files" and "folder", the server for "imap".
    pub value: String,
    /// The user name for "imap".
    pub user: String,
    /// What the settings window shows.
    pub label: String,
}

/// Settings files read, relative to the home folder.
const MBSYNC: [&str; 2] = [".mbsyncrc", ".config/isyncrc"];
const OFFLINEIMAP: [&str; 2] = [".offlineimaprc", ".config/offlineimap/config"];
const MUTT: [&str; 5] = [
    ".neomuttrc",
    ".config/neomutt/neomuttrc",
    ".muttrc",
    ".config/mutt/muttrc",
    ".mutt/muttrc",
];
const NOTMUCH: [&str; 2] = [".notmuch-config", ".config/notmuch/default/config"];
const VDIRSYNCER: [&str; 2] = [".config/vdirsyncer/config", ".vdirsyncer/config"];
const KHAL: [&str; 2] = [".config/khal/config", ".khal/khal.conf"];
const MAIL_PLACES: [&str; 6] = [
    "Maildir",
    "Mail",
    "mail",
    ".mail",
    ".maildir",
    ".local/share/mail",
];
const CALENDAR_PLACES: [&str; 5] = [
    ".calendars",
    ".local/share/calendars",
    "calendars",
    ".local/share/khal/calendars",
    ".local/share/evolution/calendar/system/calendar.ics",
];

/// Everything found under the home folder `home`. `env` reads environment
/// variables and `on_path` says whether a program is installed.
pub fn suggestions(
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    on_path: &dyn Fn(&str) -> bool,
) -> Vec<Suggestion> {
    let mut found = Vec::new();
    mail_folders(home, env, &mut found);
    if on_path("notmuch")
        && (env("NOTMUCH_CONFIG").is_some() || NOTMUCH.iter().any(|f| home.join(f).is_file()))
    {
        found.push(Suggestion {
            part: "mail",
            from: "notmuch",
            value: String::new(),
            user: String::new(),
            label: "notmuch (unread in your inbox)".to_string(),
        });
    }
    imap_accounts(home, &mut found);
    calendars(home, &mut found);
    found
}

fn expand(home: &Path, text: &str) -> PathBuf {
    let text = text.trim().trim_matches(['"', '\'']);
    match text.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if text == "~" => home.to_path_buf(),
        None => match text.strip_prefix("$HOME/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(text),
        },
    }
}

fn read(home: &Path, names: &[&str]) -> Vec<String> {
    names
        .iter()
        .filter_map(|name| std::fs::read_to_string(home.join(name)).ok())
        .collect()
}

/// Inboxes at `path`: itself, or `INBOX` folders one or two levels down
/// (one folder per account).
fn inboxes_at(path: &Path, out: &mut BTreeSet<PathBuf>) {
    if maildir::is_maildir(path) {
        out.insert(path.to_path_buf());
        return;
    }
    let mut level = vec![path.to_path_buf()];
    for _ in 0..2 {
        let mut next = Vec::new();
        for folder in &level {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.flatten().take(200) {
                let p = entry.path();
                if !p.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if name == "inbox" && maildir::is_maildir(&p) {
                    out.insert(p);
                } else if !name.starts_with('.') && !maildir::is_maildir(&p) {
                    next.push(p);
                }
            }
        }
        level = next;
    }
}

fn mail_folders(home: &Path, env: &dyn Fn(&str) -> Option<String>, found: &mut Vec<Suggestion>) {
    let mut inboxes = BTreeSet::new();
    // mbsync: "Inbox ~/Mail/INBOX" in a MaildirStore, or its "Path".
    for text in read(home, &MBSYNC) {
        for line in text.lines() {
            let mut words = line.split_whitespace();
            let key = words.next().map(str::to_ascii_lowercase);
            if let (Some("inbox" | "path"), Some(rest)) = (key.as_deref(), words.next()) {
                inboxes_at(&expand(home, rest), &mut inboxes);
            }
        }
    }
    // offlineimap: "localfolders = ~/Mail/work".
    for text in read(home, &OFFLINEIMAP) {
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim().eq_ignore_ascii_case("localfolders") {
                    inboxes_at(&expand(home, value), &mut inboxes);
                }
            }
        }
    }
    // neomutt and mutt with a local folder.
    for text in read(home, &MUTT) {
        let folder = mutt_setting(&text, "folder");
        if let Some(spool) = mutt_setting(&text, "spoolfile") {
            let path = match (spool.strip_prefix(['+', '=']), &folder) {
                (Some(rest), Some(folder)) if !folder.contains("://") => {
                    expand(home, folder).join(rest)
                }
                _ if spool.contains("://") => continue,
                _ => expand(home, &spool),
            };
            inboxes_at(&path, &mut inboxes);
        }
        if let Some(folder) = folder.filter(|f| !f.contains("://")) {
            inboxes_at(&expand(home, &folder), &mut inboxes);
        }
    }
    if let Some(maildir) = env("MAILDIR") {
        inboxes_at(&expand(home, &maildir), &mut inboxes);
    }
    for place in MAIL_PLACES {
        inboxes_at(&home.join(place), &mut inboxes);
    }
    // On a case-insensitive disk (the Mac's usual one) ~/Mail and ~/mail
    // are one folder: offer it once.
    let mut seen = BTreeSet::new();
    let inboxes = inboxes
        .into_iter()
        .filter(|inbox| match same_file_key(inbox) {
            Some(key) => seen.insert(key),
            None => true,
        });
    for inbox in inboxes.take(10) {
        let unread = maildir::unread(&inbox, 0).map(|m| m.unread).unwrap_or(0);
        found.push(Suggestion {
            part: "mail",
            from: "folder",
            value: tilde_in(home, &inbox),
            user: String::new(),
            label: format!("{} ({unread} unread)", tilde_in(home, &inbox)),
        });
    }
}

/// What makes two paths the same folder, where the system can say.
#[cfg(unix)]
fn same_file_key(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

#[cfg(not(unix))]
fn same_file_key(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

/// `path` with `home` shown as `~`.
fn tilde_in(home: &Path, path: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => tilde(path),
    }
}

/// The value of `set name = value` in a mutt settings file.
fn mutt_setting(text: &str, name: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix("set ")?.trim_start();
        let (key, value) = rest.split_once('=')?;
        if key.trim() != name {
            return None;
        }
        let value = value.split(" #").next().unwrap_or(value).trim();
        Some(value.trim_matches(['"', '\'']).to_string())
    })
}

/// An IMAP account from neomutt's `folder`, `spoolfile` and `imap_user`.
fn imap_accounts(home: &Path, found: &mut Vec<Suggestion>) {
    for text in read(home, &MUTT) {
        let address = ["spoolfile", "folder"]
            .iter()
            .filter_map(|key| mutt_setting(&text, key))
            .find(|value| value.starts_with("imaps://") || value.starts_with("imap://"));
        let Some(address) = address else { continue };
        let Ok(url) = url::Url::parse(&address) else {
            continue;
        };
        let Some(host) = url.host_str() else { continue };
        let server = match url.port() {
            Some(port) if port != 993 => format!("{host}:{port}"),
            _ => host.to_string(),
        };
        let user = mutt_setting(&text, "imap_user")
            .or_else(|| {
                (!url.username().is_empty()).then(|| {
                    url::form_urlencoded::parse(url.username().as_bytes())
                        .map(|(k, _)| k.into_owned())
                        .collect::<String>()
                })
            })
            .unwrap_or_default();
        if found.iter().any(|s| s.from == "imap" && s.value == server) {
            continue;
        }
        found.push(Suggestion {
            part: "mail",
            from: "imap",
            label: format!("{server} over IMAP (from your neomutt or mutt settings)"),
            value: server,
            user,
        });
    }
}

fn calendars(home: &Path, found: &mut Vec<Suggestion>) {
    let mut places: BTreeSet<PathBuf> = BTreeSet::new();
    // vdirsyncer: [storage x] with type = "filesystem" and fileext ".ics".
    for text in read(home, &VDIRSYNCER) {
        let mut section: Option<(bool, Option<String>, bool)> = None;
        let mut finish = |section: &mut Option<(bool, Option<String>, bool)>| {
            if let Some((true, Some(path), true)) = section.take() {
                places.insert(expand(home, &path));
            }
        };
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                finish(&mut section);
                section = line.starts_with("[storage").then_some((false, None, false));
                continue;
            }
            let (Some(current), Some((key, value))) = (section.as_mut(), line.split_once('='))
            else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            match key.trim() {
                "type" => current.0 = value == "filesystem",
                "path" => current.1 = Some(value.to_string()),
                "fileext" => current.2 = value.eq_ignore_ascii_case(".ics"),
                _ => {}
            }
        }
        finish(&mut section);
    }
    // khal: "path = ~/.calendars/*" under each calendar.
    for text in read(home, &KHAL) {
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == "path" {
                    let value = value.trim().trim_end_matches('*').trim_end_matches('/');
                    places.insert(expand(home, value));
                }
            }
        }
    }
    for place in CALENDAR_PLACES {
        places.insert(home.join(place));
    }
    // A folder inside another one already listed is covered by it.
    let listed: Vec<PathBuf> = places.iter().cloned().collect();
    for place in places {
        if listed
            .iter()
            .any(|other| other != &place && place.starts_with(other))
        {
            continue;
        }
        let Ok(files) = ics::ics_files(&place) else {
            continue;
        };
        if files.is_empty() {
            continue;
        }
        let shown = tilde_in(home, &place);
        let label = if files.len() == 1 && place.is_file() {
            shown.clone()
        } else {
            let n = files.len();
            format!(
                "{shown} ({n} calendar file{})",
                if n == 1 { "" } else { "s" }
            )
        };
        found.push(Suggestion {
            part: "calendar",
            from: "files",
            value: shown,
            user: String::new(),
            label,
        });
    }
}

/// Whether `program` is in a folder of `PATH`.
pub fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|folder| folder.join(program).is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maildir(path: &Path) {
        for sub in ["cur", "new", "tmp"] {
            std::fs::create_dir_all(path.join(sub)).unwrap();
        }
    }

    #[test]
    fn finds_mail_and_calendars_where_the_usual_programs_keep_them() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        maildir(&home.join("Mail/work/INBOX"));
        maildir(&home.join("Mail/work/Sent"));
        std::fs::write(
            home.join("Mail/work/INBOX/new/1765600000.1.x"),
            "From: a\r\n\r\n",
        )
        .unwrap();
        maildir(&home.join("mbox-elsewhere/Inbox"));
        std::fs::write(
            home.join(".mbsyncrc"),
            "MaildirStore local\nPath ~/mbox-elsewhere/\nInbox ~/mbox-elsewhere/Inbox\n",
        )
        .unwrap();
        std::fs::create_dir_all(home.join(".config/neomutt")).unwrap();
        std::fs::write(
            home.join(".config/neomutt/neomuttrc"),
            "set imap_user = \"me@example.com\"\nset folder = \"imaps://imap.example.com/\"\n\
             set spoolfile = \"+INBOX\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(home.join("cal/personal")).unwrap();
        std::fs::write(home.join("cal/personal/a.ics"), "BEGIN:VCALENDAR").unwrap();
        std::fs::create_dir_all(home.join(".config/vdirsyncer")).unwrap();
        std::fs::write(
            home.join(".config/vdirsyncer/config"),
            "[storage cal_local]\ntype = \"filesystem\"\npath = \"~/cal/\"\nfileext = \".ics\"\n\
             [storage contacts]\ntype = \"filesystem\"\npath = \"~/contacts/\"\nfileext = \".vcf\"\n",
        )
        .unwrap();
        std::fs::write(home.join(".notmuch-config"), "[database]\n").unwrap();
        let found = suggestions(home, &|_| None, &|program| program == "notmuch");
        let labels: Vec<&str> = found.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "~/Mail/work/INBOX (1 unread)",
                "~/mbox-elsewhere/Inbox (0 unread)",
                "notmuch (unread in your inbox)",
                "imap.example.com over IMAP (from your neomutt or mutt settings)",
                "~/cal (1 calendar file)",
            ],
            "{found:?}"
        );
        let imap = found.iter().find(|s| s.from == "imap").unwrap();
        assert_eq!(
            (imap.value.as_str(), imap.user.as_str()),
            ("imap.example.com", "me@example.com")
        );
        assert!(suggestions(home, &|_| None, &|_| false)
            .iter()
            .all(|s| s.from != "notmuch"));
    }

    #[cfg(unix)]
    #[test]
    fn one_folder_reached_by_two_names_is_offered_once() {
        // As ~/Mail and ~/mail are on a Mac's case-insensitive disk; a link
        // under another name stands in, since on a Mac ~/mail is ~/Mail.
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        maildir(&home.join("Mail/work/INBOX"));
        std::os::unix::fs::symlink(home.join("Mail"), home.join("Maildir")).unwrap();
        let found = suggestions(home, &|_| None, &|_| false);
        let labels: Vec<&str> = found.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["~/Mail/work/INBOX (0 unread)"]);
    }

    #[test]
    fn mutt_settings_are_read_last_one_winning() {
        let text = "set folder = ~/Mail\nset folder=\"~/Other\" # comment\n";
        assert_eq!(mutt_setting(text, "folder").as_deref(), Some("~/Other"));
        assert_eq!(mutt_setting(text, "spoolfile"), None);
    }
}
