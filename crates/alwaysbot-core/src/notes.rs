//! Note vaults: folders of Markdown files, such as an Obsidian vault or any
//! file-based wiki, used as long-term memory.
//!
//! Reading: before each reply the vaults are searched for notes that match
//! what the user said, and short excerpts are handed to the brain.
//!
//! Writing (opt-in per vault): facts the bot remembers and summaries of past
//! sessions are appended as plain Markdown inside one folder of the vault, so
//! they show up in the user's own tools and stay editable by hand.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// The folder inside a vault that the bot writes to. It is never searched,
/// because its content already reaches the brain through memory.
pub const BOT_FOLDER: &str = "AlwaysBot";

/// Files larger than this are skipped when searching.
const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Upper bound on files read per vault and search, to keep replies quick.
const MAX_FILES: usize = 5000;
/// How deep folders are followed.
const MAX_DEPTH: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vault {
    /// The vault's folder.
    pub path: PathBuf,
    /// Let the bot add its facts and session summaries to the vault.
    #[serde(default)]
    pub write: bool,
}

/// A piece of a note that matched the user's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excerpt {
    /// The note's name, without its extension.
    pub title: String,
    /// Path of the note inside its vault.
    pub path: PathBuf,
    pub text: String,
}

const STOPWORDS: [&str; 60] = [
    "the", "and", "for", "are", "but", "not", "you", "all", "can", "her", "was", "one", "our",
    "out", "has", "have", "had", "how", "what", "when", "where", "who", "why", "which", "with",
    "this", "that", "these", "those", "from", "they", "them", "then", "than", "your", "about",
    "would", "could", "should", "there", "their", "will", "been", "were", "does", "did", "just",
    "into", "some", "any", "tell", "know", "want", "please", "need", "like", "its", "his", "she",
    "him",
];

/// The words of `text` that are worth searching for.
fn terms(text: &str) -> Vec<String> {
    let mut terms: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !STOPWORDS.contains(&w.as_str()))
        .collect();
    terms.sort();
    terms.dedup();
    terms
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

fn is_note(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown" | "txt"))
}

/// Collects the note files of a vault. Hidden folders (`.obsidian`, `.git`,
/// `.trash`), the bot's own folder and symlinks are skipped.
fn note_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                let own_folder = depth == 0 && name == BOT_FOLDER;
                if !own_folder && depth < MAX_DEPTH {
                    stack.push((path, depth + 1));
                }
            } else if kind.is_file() && is_note(&path) {
                let small = entry.metadata().is_ok_and(|m| m.len() <= MAX_FILE_BYTES);
                if small {
                    files.push(path);
                    if files.len() >= MAX_FILES {
                        return files;
                    }
                }
            }
        }
    }
    files
}

/// Removes a leading YAML front matter block (`---` ... `---`).
fn strip_front_matter(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("---") else {
        return text;
    };
    match rest.find("\n---") {
        Some(end) => rest[end + 4..].trim_start_matches(['-', '\r']).trim_start(),
        None => text,
    }
}

/// Cuts `text` to at most `max_chars` characters, on a word boundary.
fn shorten(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let cut: String = text.chars().take(max_chars).collect();
    let cut = cut
        .rfind(char::is_whitespace)
        .map_or(cut.as_str(), |i| &cut[..i]);
    format!("{}…", cut.trim_end())
}

/// The first paragraph of `body` that matches the most terms. With no terms,
/// the first paragraph.
fn best_paragraph(body: &str, terms: &[String]) -> Option<String> {
    let mut best: Option<(usize, &str)> = None;
    for paragraph in body.split("\n\n").map(str::trim) {
        if paragraph.is_empty() {
            continue;
        }
        let lower = paragraph.to_lowercase();
        let score: usize = terms.iter().map(|t| count(&lower, t).min(3)).sum();
        if terms.is_empty() {
            best = Some((0, paragraph));
            break;
        }
        if score > 0 && best.is_none_or(|(top, _)| score > top) {
            best = Some((score, paragraph));
        }
    }
    best.map(|(_, p)| p.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Finds the notes that best match `query` across all vaults. Returns at most
/// `limit` excerpts of at most `max_chars` characters each, best first.
pub fn search(vaults: &[Vault], query: &str, limit: usize, max_chars: usize) -> Vec<Excerpt> {
    let terms = terms(query);
    if terms.is_empty() || limit == 0 {
        return Vec::new();
    }

    let mut found: Vec<(usize, Excerpt)> = Vec::new();
    for vault in vaults {
        for file in note_files(&vault.path) {
            let Ok(text) = fs::read_to_string(&file) else {
                continue; // Not UTF-8, or it vanished.
            };
            let title = file
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let body = strip_front_matter(&text);
            let title_lower = title.to_lowercase();
            let body_lower = body.to_lowercase();

            let mut score = 0;
            let mut matched = 0;
            for term in &terms {
                let hits = count(&title_lower, term) * 5 + count(&body_lower, term).min(5);
                if hits > 0 {
                    matched += 1;
                }
                score += hits;
            }
            if score == 0 {
                continue;
            }
            // A note matching several different words beats one repeating a
            // single word.
            score *= matched;

            let paragraph = best_paragraph(body, &terms)
                .or_else(|| best_paragraph(body, &[]))
                .unwrap_or_default();
            let path = file
                .strip_prefix(&vault.path)
                .unwrap_or(&file)
                .to_path_buf();
            found.push((
                score,
                Excerpt {
                    title,
                    path,
                    text: shorten(&paragraph, max_chars),
                },
            ));
        }
    }

    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
    found.into_iter().take(limit).map(|(_, e)| e).collect()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn append(path: &Path, header: &str, line: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let is_new = !path.exists();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if is_new {
        file.write_all(header.as_bytes())?;
    }
    file.write_all(line.as_bytes())
}

/// Appends a remembered fact to `AlwaysBot/Memory.md` in the vault.
pub fn write_fact(vault: &Vault, fact: &str, today: NaiveDate) -> std::io::Result<()> {
    let path = vault.path.join(BOT_FOLDER).join("Memory.md");
    append(
        &path,
        "# Memory\n\nThings your bot was asked to remember. Edit freely.\n\n",
        &format!("- {} ({today})\n", one_line(fact)),
    )
}

/// Removes a fact written by [`write_fact`] from the vault's `Memory.md`.
/// Returns whether a line was removed.
pub fn remove_fact(vault: &Vault, fact: &str) -> std::io::Result<bool> {
    let path = vault.path.join(BOT_FOLDER).join("Memory.md");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let prefix = format!("- {} (", one_line(fact));
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with(&prefix))
        .collect();
    if kept.len() == text.lines().count() {
        return Ok(false);
    }
    fs::write(&path, format!("{}\n", kept.join("\n")))?;
    Ok(true)
}

/// Appends a session summary to `AlwaysBot/Journal/<date>.md` in the vault.
pub fn write_summary(vault: &Vault, summary: &str, today: NaiveDate) -> std::io::Result<()> {
    let path = vault
        .path
        .join(BOT_FOLDER)
        .join("Journal")
        .join(format!("{today}.md"));
    append(
        &path,
        &format!("# {today}\n\n"),
        &format!("- {}\n", one_line(summary)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(write: bool) -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault {
            path: dir.path().to_path_buf(),
            write,
        };
        (dir, vault)
    }

    fn note(vault: &Vault, name: &str, text: &str) {
        let path = vault.path.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 5).unwrap()
    }

    #[test]
    fn picks_search_terms() {
        assert_eq!(
            terms("What did I write about the Sourdough starter?"),
            ["sourdough", "starter", "write"]
        );
        assert!(terms("how are you").is_empty());
    }

    #[test]
    fn finds_the_matching_note_and_paragraph() {
        let (_dir, vault) = vault(false);
        note(
            &vault,
            "Recipes/Sourdough.md",
            "---\ntags: [baking]\n---\n# Sourdough\n\nIntro text.\n\nFeed the starter every 12 hours with equal parts flour and water.\n\nBake at 230 degrees.",
        );
        note(&vault, "Projects/Garden.md", "Plant tomatoes in May.");
        note(
            &vault,
            "Daily/2026-12-01.md",
            "Bought flour for the starter.",
        );

        let found = search(
            &[vault],
            "how often do I feed my sourdough starter?",
            2,
            200,
        );
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].title, "Sourdough");
        assert_eq!(found[0].path, Path::new("Recipes/Sourdough.md"));
        assert!(found[0].text.starts_with("Feed the starter every 12 hours"));
        assert!(!found[0].text.contains("tags:"));
        assert_eq!(found[1].title, "2026-12-01");
    }

    #[test]
    fn a_title_match_alone_still_returns_some_text() {
        let (_dir, vault) = vault(false);
        note(
            &vault,
            "Passport.md",
            "Expires in March 2031.\n\nKept in the top drawer.",
        );
        let found = search(&[vault], "passport", 3, 200);
        assert_eq!(found[0].text, "Expires in March 2031.");
    }

    #[test]
    fn skips_hidden_folders_other_files_and_its_own_folder() {
        let (_dir, vault) = vault(false);
        note(&vault, ".obsidian/workspace.md", "zebra");
        note(&vault, "image.png", "zebra");
        note(&vault, "AlwaysBot/Memory.md", "- zebra");
        note(&vault, "Animals.md", "The zebra has stripes.");
        note(&vault, "Nested/AlwaysBot/Notes.md", "zebra crossing");
        let found = search(&[vault], "zebra", 10, 200);
        let titles: Vec<_> = found.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["Animals", "Notes"]);
    }

    #[test]
    fn no_match_no_terms_or_missing_vault_gives_nothing() {
        let (_dir, vault) = vault(false);
        note(&vault, "A.md", "apples");
        assert!(search(std::slice::from_ref(&vault), "bananas", 3, 200).is_empty());
        assert!(search(std::slice::from_ref(&vault), "how are you", 3, 200).is_empty());
        assert!(search(std::slice::from_ref(&vault), "apples", 0, 200).is_empty());
        let missing = Vault {
            path: PathBuf::from("/no/such/vault"),
            write: false,
        };
        assert!(search(&[missing], "apples", 3, 200).is_empty());
    }

    #[test]
    fn long_excerpts_are_cut_on_a_word() {
        let (_dir, vault) = vault(false);
        note(&vault, "Long.md", &"lighthouse keeper ".repeat(100));
        let found = search(&[vault], "lighthouse", 1, 50);
        assert!(found[0].text.chars().count() <= 51);
        assert!(found[0].text.ends_with('…'));
        assert!(!found[0].text.contains("keep…"));
    }

    #[test]
    fn writes_facts_and_summaries_as_markdown() {
        let (_dir, vault) = vault(true);
        write_fact(&vault, "likes\ngreen tea", day()).unwrap();
        write_fact(&vault, "has a dog called Rex", day()).unwrap();
        let memory = fs::read_to_string(vault.path.join("AlwaysBot/Memory.md")).unwrap();
        assert!(memory.starts_with("# Memory\n"));
        assert!(memory
            .ends_with("- likes green tea (2026-12-05)\n- has a dog called Rex (2026-12-05)\n"));
        assert_eq!(memory.matches("# Memory").count(), 1);

        assert!(remove_fact(&vault, "likes green tea").unwrap());
        assert!(!remove_fact(&vault, "likes green tea").unwrap());
        let memory = fs::read_to_string(vault.path.join("AlwaysBot/Memory.md")).unwrap();
        assert!(!memory.contains("green tea"));
        assert!(memory.ends_with("- has a dog called Rex (2026-12-05)\n"));

        write_summary(&vault, "Talked about tea.", day()).unwrap();
        let journal =
            fs::read_to_string(vault.path.join("AlwaysBot/Journal/2026-12-05.md")).unwrap();
        assert_eq!(journal, "# 2026-12-05\n\n- Talked about tea.\n");
    }

    #[test]
    fn removing_a_fact_from_a_vault_without_memory_is_a_no_op() {
        let (_dir, vault) = vault(true);
        assert!(!remove_fact(&vault, "anything").unwrap());
    }

    #[test]
    fn front_matter_is_stripped_only_when_closed() {
        assert_eq!(strip_front_matter("---\na: 1\n---\nBody"), "Body");
        assert_eq!(
            strip_front_matter("--- not front matter"),
            "--- not front matter"
        );
        assert_eq!(strip_front_matter("Plain"), "Plain");
    }
}
