//! The Symbiont project's `.env` file.
//!
//! `symbi up` loads the `.env` beside its `symbiont.toml` before it reads its
//! environment, with variables already set in the real environment taking
//! precedence. AlwaysBot keeps the runtime's tokens and model settings there,
//! so they are set once and read the same way by both programs.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::paths::Paths;

/// The variable `symbi up` takes its runtime API token from.
pub const API_TOKEN: &str = "SYMBIONT_API_TOKEN";

/// The variables that give `symbi up` a model, most preferred first, as
/// Symbiont checks them: each names the key variable and the one holding the
/// endpoint's address.
pub const PROVIDERS: [Provider; 3] = [
    Provider {
        name: "OpenRouter",
        key: "OPENROUTER_API_KEY",
        base_url: "OPENROUTER_BASE_URL",
        default_base_url: "https://openrouter.ai/api/v1",
        model: "OPENROUTER_MODEL",
    },
    Provider {
        name: "OpenAI-compatible",
        key: "OPENAI_API_KEY",
        base_url: "OPENAI_BASE_URL",
        default_base_url: "https://api.openai.com/v1",
        model: "CHAT_MODEL",
    },
    Provider {
        name: "Anthropic",
        key: "ANTHROPIC_API_KEY",
        base_url: "ANTHROPIC_BASE_URL",
        default_base_url: "https://api.anthropic.com/v1",
        model: "ANTHROPIC_MODEL",
    },
];

/// One way of giving `symbi up` a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Provider {
    pub name: &'static str,
    pub key: &'static str,
    pub base_url: &'static str,
    pub default_base_url: &'static str,
    pub model: &'static str,
}

/// The model `symbi up` will answer with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeModel {
    pub provider: Provider,
    pub base_url: String,
    /// Empty when the variable is unset and Symbiont falls back to its own
    /// default model.
    pub model: String,
}

/// The `.env` of the Symbiont project in `dir`.
pub fn env_file(dir: &Path) -> PathBuf {
    dir.join(".env")
}

/// Reads `KEY=value` lines. Blank lines, comments and an `export ` prefix are
/// allowed; one pair of matching quotes around a value is removed. A missing
/// or unreadable file reads as empty.
pub fn read(path: &Path) -> BTreeMap<String, String> {
    let Ok(text) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    parse(&text)
}

fn parse(text: &str) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let value = ['"', '\'']
            .iter()
            .find_map(|q| {
                value
                    .strip_prefix(*q)
                    .and_then(|v| v.strip_suffix(*q))
                    .filter(|_| value.len() >= 2)
            })
            .unwrap_or(value);
        values.insert(key.trim().to_string(), value.to_string());
    }
    values
}

/// The value of `var` in this process's environment, or else of `file_key`
/// in the Symbiont project's `.env`. Empty values count as unset.
pub fn lookup(var: &str, file_key: &str) -> Option<String> {
    let dir = Paths::discover().ok()?.symbiont();
    lookup_in(&dir, var, file_key)
}

/// [`lookup`] for the project in `dir`.
pub fn lookup_in(dir: &Path, var: &str, file_key: &str) -> Option<String> {
    std::env::var(var)
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| read(&env_file(dir)).remove(file_key))
        .filter(|v| !v.is_empty())
}

/// The model `symbi up` in `dir` will use, from the environment it will see:
/// this process's variables over the project's `.env`. `None` when no
/// provider key is set, in which case Symbiont cannot answer.
pub fn runtime_model(dir: &Path) -> Option<RuntimeModel> {
    let file = read(&env_file(dir));
    let get = |name: &str| {
        std::env::var(name)
            .ok()
            .or_else(|| file.get(name).cloned())
            .filter(|v| !v.is_empty())
    };
    PROVIDERS.iter().find_map(|provider| {
        get(provider.key)?;
        Some(RuntimeModel {
            provider: *provider,
            base_url: get(provider.base_url)
                .unwrap_or_else(|| provider.default_base_url.to_string()),
            model: get(provider.model).unwrap_or_default(),
        })
    })
}

/// Where `symbi up` in `dir` would send text to be turned into embeddings,
/// following Symbiont's own rules: `None` when it uses no service (its
/// stand-in), otherwise the address. Symbiont takes `OPENAI_API_KEY` for
/// embeddings too but not `OPENAI_BASE_URL`, so a local chat model alone
/// still sends embeddings to OpenAI's service.
pub fn embedding_url(dir: &Path) -> Option<String> {
    let file = read(&env_file(dir));
    let get = |name: &str| {
        std::env::var(name)
            .ok()
            .or_else(|| file.get(name).cloned())
            .filter(|v| !v.is_empty())
    };
    let key = get("EMBEDDING_API_KEY").or_else(|| get("OPENAI_API_KEY"));
    let base = get("EMBEDDING_API_BASE_URL").or_else(|| get("OPENAI_API_BASE_URL"));
    let ollama = match get("EMBEDDING_PROVIDER").map(|p| p.to_lowercase()) {
        Some(p) if p == "ollama" => true,
        Some(p) if p == "openai" => false,
        Some(_) => return None,
        None => match &base {
            Some(url) if url.contains("localhost") || url.contains("127.0.0.1") => true,
            Some(_) | None if key.is_some() => false,
            _ => return None,
        },
    };
    Some(base.unwrap_or_else(|| {
        if ollama {
            "http://localhost:11434".to_string()
        } else {
            "https://api.openai.com/v1".to_string()
        }
    }))
}

/// The root of a server's address, without a trailing `/v1`.
pub fn server_root(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    trimmed.strip_suffix("/v1").unwrap_or(trimmed).to_string()
}

/// Adds the given variables to the `.env` in `dir` where it does not set
/// them yet, keeping everything already there, and makes the file readable
/// only by its owner. Returns the names that were added.
pub fn add_missing(dir: &Path, entries: &[(&str, String)]) -> io::Result<Vec<String>> {
    let path = env_file(dir);
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let present = parse(&existing);
    let missing: Vec<_> = entries
        .iter()
        .filter(|(key, _)| !present.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        let mut text = String::new();
        if !existing.is_empty() && !existing.ends_with('\n') {
            text.push('\n');
        }
        for (key, value) in &missing {
            text.push_str(&format!("{key}={value}\n"));
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        file.write_all(text.as_bytes())?;
    }
    restrict(&path)?;
    Ok(missing.iter().map(|(key, _)| key.to_string()).collect())
}

/// Sets `key` to `value` in the `.env` in `dir`: the line that sets it now
/// is replaced, or a line is added. Everything else stays as it was, and
/// the file is readable only by its owner.
pub fn set(dir: &Path, key: &str, value: &str) -> io::Result<()> {
    let path = env_file(dir);
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let mut replaced = false;
    let mut lines: Vec<String> = existing
        .lines()
        .map(|line| {
            let bare = line.trim().strip_prefix("export ").unwrap_or(line.trim());
            let sets_key = bare
                .split_once('=')
                .is_some_and(|(name, _)| name.trim() == key);
            if sets_key && !replaced && !line.trim_start().starts_with('#') {
                replaced = true;
                format!("{key}={value}")
            } else {
                line.to_string()
            }
        })
        .collect();
    if !replaced {
        lines.push(format!("{key}={value}"));
    }
    let mut text = lines.join("\n");
    text.push('\n');
    crate::private::write(&path, text)
}

#[cfg(unix)]
fn restrict(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if path.exists() {
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn restrict(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_forms_symbi_writes_and_people_type() {
        let values = parse(
            "# made by symbi init\nSYMBIONT_MASTER_KEY=abc\n\nexport CHAT_MODEL=\"gemma3:12b\"\nX='y'\nbroken line\n",
        );
        assert_eq!(values["SYMBIONT_MASTER_KEY"], "abc");
        assert_eq!(values["CHAT_MODEL"], "gemma3:12b");
        assert_eq!(values["X"], "y");
        assert_eq!(values.len(), 3);
    }

    #[test]
    fn adds_only_what_is_missing_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(env_file(dir.path()), "SYMBIONT_MASTER_KEY=abc").unwrap();
        let added = add_missing(
            dir.path(),
            &[
                ("SYMBIONT_MASTER_KEY", "other".into()),
                ("SYMBIONT_API_TOKEN", "t1".into()),
            ],
        )
        .unwrap();
        assert_eq!(added, vec!["SYMBIONT_API_TOKEN"]);
        let values = read(&env_file(dir.path()));
        assert_eq!(values["SYMBIONT_MASTER_KEY"], "abc");
        assert_eq!(values["SYMBIONT_API_TOKEN"], "t1");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(env_file(dir.path()))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let again = add_missing(dir.path(), &[("SYMBIONT_API_TOKEN", "t2".into())]).unwrap();
        assert!(again.is_empty());
    }

    #[test]
    fn finds_the_model_symbi_will_use() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(runtime_model(dir.path()), None);
        fs::write(
            env_file(dir.path()),
            "OPENAI_API_KEY=ollama\nOPENAI_BASE_URL=http://127.0.0.1:11434/v1\nCHAT_MODEL=qwen3:8b\n",
        )
        .unwrap();
        let model = runtime_model(dir.path()).unwrap();
        assert_eq!(model.provider.key, "OPENAI_API_KEY");
        assert_eq!(model.base_url, "http://127.0.0.1:11434/v1");
        assert_eq!(model.model, "qwen3:8b");
    }

    #[test]
    fn a_local_chat_model_alone_still_sends_embeddings_away() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(embedding_url(dir.path()), None);
        fs::write(
            env_file(dir.path()),
            "OPENAI_API_KEY=local\nOPENAI_BASE_URL=http://127.0.0.1:11434/v1\n",
        )
        .unwrap();
        assert_eq!(
            embedding_url(dir.path()).as_deref(),
            Some("https://api.openai.com/v1")
        );
        fs::write(
            env_file(dir.path()),
            "OPENAI_API_KEY=local\nOPENAI_BASE_URL=http://127.0.0.1:11434/v1\n\
             EMBEDDING_PROVIDER=ollama\nEMBEDDING_API_BASE_URL=http://127.0.0.1:11434\n",
        )
        .unwrap();
        assert_eq!(
            embedding_url(dir.path()).as_deref(),
            Some("http://127.0.0.1:11434")
        );
        assert_eq!(
            server_root("http://127.0.0.1:11434/v1/"),
            "http://127.0.0.1:11434"
        );
    }

    #[test]
    fn the_file_answers_when_the_environment_does_not() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(env_file(dir.path()), "SYMBIONT_API_TOKEN=from-file\n").unwrap();
        assert_eq!(
            lookup_in(
                dir.path(),
                "ALWAYSBOT_TEST_SURELY_UNSET_VARIABLE",
                API_TOKEN
            ),
            Some("from-file".to_string())
        );
        assert_eq!(
            lookup_in(dir.path(), "ALWAYSBOT_TEST_SURELY_UNSET_VARIABLE", "NOPE"),
            None
        );
    }

    #[test]
    fn set_replaces_one_line_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            env_file(dir.path()),
            "# made by symbi init\nSYMBIONT_API_TOKEN=old\nCHAT_MODEL=m\n",
        )
        .unwrap();
        set(dir.path(), "SYMBIONT_API_TOKEN", "alwaysbot.abc").unwrap();
        let text = std::fs::read_to_string(env_file(dir.path())).unwrap();
        assert_eq!(
            text,
            "# made by symbi init\nSYMBIONT_API_TOKEN=alwaysbot.abc\nCHAT_MODEL=m\n"
        );
        set(dir.path(), "NEW", "1").unwrap();
        assert_eq!(read(&env_file(dir.path()))["NEW"], "1");
    }
}
