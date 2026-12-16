//! Where an answer from the user's notes came from.
//!
//! Every excerpt handed to the brain gets a short id (`N1`, `N2`, …) and the
//! brain is asked to cite the ones it used with `[cite: N1]`. AlwaysBot
//! (never the brain) turns cited excerpts into source lines with a link
//! that opens the note: `obsidian://open?vault=…&file=…` for an Obsidian
//! vault (a folder with `.obsidian/`), otherwise a `file://` address. The
//! lines are shown in the chat and never spoken. When nothing is cited,
//! notes whose title the answer names are listed instead; otherwise none.

use std::path::{Component, Path, PathBuf};

use super::{is_note, Excerpt, Vault};

/// The id the prompt gives the excerpt at `index` (counted from 0).
pub fn excerpt_id(index: usize) -> String {
    format!("N{}", index + 1)
}

/// Whether `text` is an excerpt id such as `N1` or `n12`.
pub fn is_excerpt_id(text: &str) -> bool {
    let text = text.trim();
    let Some(digits) = text.strip_prefix(['N', 'n']) else {
        return false;
    };
    (1..=2).contains(&digits.len()) && digits.chars().all(|c| c.is_ascii_digit())
}

/// The excerpt ids in the body of a cite tag, such as `N1, N2` or
/// `N1 and N3`, upper case. Anything else in it is ignored.
pub fn cited_ids(body: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for word in body.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        if is_excerpt_id(word) {
            let id = word.to_ascii_uppercase();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

/// Percent-encodes everything but letters, digits and `-._~`, plus the
/// characters in `keep`.
fn encode(text: &[u8], keep: &[u8]) -> String {
    let mut out = String::with_capacity(text.len());
    for &byte in text {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) || keep.contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Undoes [`encode`]. `None` for a broken escape.
fn decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

#[cfg(unix)]
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

/// On Windows a full path starts with its drive (`C:\\Users`), which a
/// `file://` address writes as `/C:/Users`.
#[cfg(not(unix))]
fn path_bytes(path: &Path) -> Vec<u8> {
    let text = path.to_string_lossy().replace('\\', "/");
    let drive = text.as_bytes().get(1) == Some(&b':') && text.as_bytes()[0].is_ascii_alphabetic();
    if drive {
        format!("/{text}").into_bytes()
    } else {
        text.into_bytes()
    }
}

#[cfg(unix)]
fn bytes_path(bytes: Vec<u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(std::ffi::OsString::from_vec(bytes))
}

#[cfg(not(unix))]
fn bytes_path(bytes: Vec<u8>) -> PathBuf {
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let b = text.as_bytes();
    let drive = b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':';
    PathBuf::from(if drive { &text[1..] } else { &text[..] })
}

/// Whether the vault is an Obsidian vault.
fn is_obsidian(vault: &Path) -> bool {
    vault.join(".obsidian").is_dir()
}

/// A link that opens the excerpt's note: in Obsidian when its vault is
/// one, otherwise as a `file://` address.
pub fn note_link(excerpt: &Excerpt) -> String {
    let name = excerpt.vault.file_name().map(Path::new);
    match name.filter(|_| is_obsidian(&excerpt.vault)) {
        Some(name) => format!(
            "obsidian://open?vault={}&file={}",
            encode(&path_bytes(name), b""),
            encode(&path_bytes(&excerpt.path), b"")
        ),
        None => format!(
            "file://{}",
            encode(
                &path_bytes(&excerpt.vault.join(&excerpt.path)),
                // A Windows drive keeps its colon (`/C:/Users`).
                if cfg!(windows) { b"/:" } else { b"/" }
            )
        ),
    }
}

/// A label for a link: no brackets or line breaks, which would end it.
fn label(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('[', "(")
        .replace(']', ")")
}

/// The shown line for an excerpt: `Note: [Title › Heading](link)`.
pub fn source_line(excerpt: &Excerpt) -> String {
    let name = match &excerpt.heading {
        Some(heading) => format!("{} › {}", excerpt.title, heading),
        None => excerpt.title.clone(),
    };
    format!("Note: [{}]({})", label(&name), note_link(excerpt))
}

/// Whether `said` names `title` as a whole word or words, ignoring case.
fn names(said: &str, title: &str) -> bool {
    let title = title.trim().to_lowercase();
    if title.chars().count() < 4 {
        return false;
    }
    let said = said.to_lowercase();
    said.match_indices(&title).any(|(at, _)| {
        let before = said[..at].chars().next_back();
        let after = said[at + title.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// The source lines for an answer: the excerpts (`given`, in prompt order)
/// whose ids the brain cited, or, when it cited none of them, the ones
/// whose title the answer (`said`) names. Each note at most once.
pub fn source_lines(given: &[Excerpt], cited: &[String], said: &[&str]) -> Vec<String> {
    let mut picked: Vec<&Excerpt> = cited
        .iter()
        .filter_map(|id| {
            let n: usize = id.trim().get(1..)?.parse().ok()?;
            given.get(n.checked_sub(1)?)
        })
        .collect();
    if picked.is_empty() {
        picked = given
            .iter()
            .filter(|excerpt| said.iter().any(|text| names(text, &excerpt.title)))
            .collect();
    }
    let mut lines: Vec<String> = Vec::new();
    let mut seen: Vec<(&Path, &Path)> = Vec::new();
    for excerpt in picked {
        let note = (excerpt.vault.as_path(), excerpt.path.as_path());
        if !seen.contains(&note) {
            seen.push(note);
            lines.push(source_line(excerpt));
        }
    }
    lines
}

/// Whether a link is one of the note links made here, by its scheme.
pub fn is_note_link(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("obsidian://open?") || lower.starts_with("file:///")
}

/// Checks a note link before it is opened: it must lead to a note file
/// inside one of `vaults`. Returns what to hand to the opener: the
/// Obsidian link as it is, or the note's path for a `file://` link.
pub fn open_target(url: &str, vaults: &[Vault]) -> Result<String, String> {
    const REFUSED: &str = "Only links to notes in your connected note folders open here.";
    if url.len() > 4096 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(REFUSED.to_string());
    }
    let inside = |vault: &Vault, path: &Path| -> Option<PathBuf> {
        let root = std::fs::canonicalize(&vault.path).ok()?;
        let real = std::fs::canonicalize(path).ok()?;
        (real.starts_with(&root) && real.is_file() && is_note(&real)).then_some(real)
    };
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("obsidian://open?") {
        let query = &url["obsidian://open?".len()..];
        let mut vault_name = None;
        let mut file = None;
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').ok_or(REFUSED)?;
            let value = bytes_path(decode(value).ok_or(REFUSED)?);
            match key {
                "vault" if vault_name.is_none() => vault_name = Some(value),
                "file" if file.is_none() => file = Some(value),
                _ => return Err(REFUSED.to_string()),
            }
        }
        let (name, file) = vault_name.zip(file).ok_or(REFUSED)?;
        let plain = file
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        if !plain {
            return Err(REFUSED.to_string());
        }
        let found = vaults.iter().any(|vault| {
            vault.path.file_name() == Some(name.as_os_str())
                && is_obsidian(&vault.path)
                && inside(vault, &vault.path.join(&file)).is_some()
        });
        return if found {
            Ok(url.to_string())
        } else {
            Err(REFUSED.to_string())
        };
    }
    if let Some(rest) = url.strip_prefix("file://") {
        if !rest.starts_with('/') {
            return Err(REFUSED.to_string());
        }
        let path = bytes_path(decode(rest).ok_or(REFUSED)?);
        return vaults
            .iter()
            .find_map(|vault| inside(vault, &path))
            .map(|real| real.to_string_lossy().into_owned())
            .ok_or_else(|| REFUSED.to_string());
    }
    Err(REFUSED.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn excerpt(vault: &Path, path: &str, title: &str, heading: Option<&str>) -> Excerpt {
        Excerpt {
            title: title.to_string(),
            path: path.into(),
            text: "text".to_string(),
            heading: heading.map(str::to_string),
            vault: vault.to_path_buf(),
        }
    }

    #[test]
    fn reads_excerpt_ids() {
        assert_eq!(excerpt_id(0), "N1");
        assert!(is_excerpt_id("n12"));
        assert!(!is_excerpt_id("N"));
        assert!(!is_excerpt_id("N123"));
        assert!(!is_excerpt_id("Note"));
        assert_eq!(cited_ids("N1, n2 and N1; [N3]"), ["N1", "N2", "N3"]);
        assert!(cited_ids("the sourdough note").is_empty());
    }

    #[test]
    fn links_open_obsidian_for_an_obsidian_vault_and_the_file_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("My Notes");
        fs::create_dir_all(&plain).unwrap();
        let found = excerpt(
            &plain,
            "Recipes/Sour dough.md",
            "Sour dough",
            Some("Feeding"),
        );
        let link = note_link(&found);
        assert!(link.starts_with("file:///"));
        assert!(link.ends_with("/My%20Notes/Recipes/Sour%20dough.md"));
        assert_eq!(
            source_line(&found),
            format!("Note: [Sour dough › Feeding]({link})")
        );

        fs::create_dir_all(plain.join(".obsidian")).unwrap();
        assert_eq!(
            note_link(&found),
            "obsidian://open?vault=My%20Notes&file=Recipes%2FSour%20dough.md"
        );
        let odd = excerpt(&plain, "a.md", "[x] (y)", None);
        assert!(source_line(&odd).starts_with("Note: [(x) (y)](obsidian://"));
    }

    #[test]
    fn cited_notes_become_source_lines_and_uncited_answers_fall_back_to_titles() {
        let vault = Path::new("/nowhere/vault");
        let given = [
            excerpt(vault, "Sourdough.md", "Sourdough", Some("Feeding")),
            excerpt(vault, "Garden.md", "Garden", None),
            excerpt(vault, "Sourdough.md", "Sourdough", Some("Baking")),
        ];
        let lines = source_lines(&given, &["N2".into(), "N9".into(), "N0".into()], &[]);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("Note: [Garden]("));

        // The same note twice is listed once.
        let lines = source_lines(&given, &["N1".into(), "N3".into()], &[]);
        assert_eq!(lines.len(), 1);

        // Nothing cited: notes the answer names.
        let lines = source_lines(&given, &[], &["Your sourdough note says twice a day."]);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("Sourdough › Feeding"));
        // Nothing cited and nothing named: no lines.
        assert!(source_lines(&given, &[], &["Twice a day."]).is_empty());
        assert!(source_lines(&given, &[], &["The gardener said so."]).is_empty());
        assert!(source_lines(&[], &["N1".into()], &["Sourdough"]).is_empty());
    }

    #[test]
    fn only_links_to_notes_in_connected_vaults_open() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Vault");
        fs::create_dir_all(root.join(".obsidian")).unwrap();
        fs::create_dir_all(root.join("Sub")).unwrap();
        fs::write(root.join("Sub/A b.md"), "x").unwrap();
        fs::write(root.join("run.sh"), "x").unwrap();
        fs::write(dir.path().join("outside.md"), "x").unwrap();
        let vaults = [Vault {
            path: root.clone(),
            write: false,
        }];
        let found = excerpt(&root, "Sub/A b.md", "A b", None);
        let link = note_link(&found);
        assert_eq!(open_target(&link, &vaults).unwrap(), link);
        for bad in [
            "obsidian://open?vault=Vault&file=..%2Foutside.md",
            "obsidian://open?vault=Vault&file=run.sh",
            "obsidian://open?vault=Other&file=Sub%2FA%20b.md",
            "obsidian://open?vault=Vault&file=Sub%2FA%20b.md&x=1",
            "obsidian://new?vault=Vault&name=x",
            "https://example.com",
            "javascript:alert(1)",
        ] {
            assert!(open_target(bad, &vaults).is_err(), "{bad}");
        }

        fs::remove_dir(root.join(".obsidian")).unwrap();
        let link = note_link(&found);
        assert!(link.starts_with("file:///"));
        let opened = open_target(&link, &vaults).unwrap();
        assert!(Path::new(&opened).ends_with(Path::new("Sub").join("A b.md")));
        let outside = format!("file://{}", dir.path().join("outside.md").display());
        assert!(open_target(&outside, &vaults).is_err());
        let escape = format!("file://{}/../outside.md", root.display());
        assert!(open_target(&escape, &vaults).is_err());
        assert!(open_target("file://host/x.md", &vaults).is_err());
        assert!(is_note_link(&link));
        assert!(!is_note_link("https://example.com"));
    }
}
