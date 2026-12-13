//! API keys for model services in the cloud, and the services AlwaysBot
//! knows how to set up.
//!
//! A key typed into the welcome window or the settings is kept in
//! `keys.env` in AlwaysBot's folder, readable only by its owner, and never
//! in `config.toml`. The configuration only names the variable that holds
//! the key; a variable set in the real environment wins over the file.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use crate::paths::Paths;
use crate::symbiont_env;

/// A model service in the cloud that answers with an API key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct CloudProvider {
    /// Short name used between the windows and Rust.
    pub id: &'static str,
    pub name: &'static str,
    /// OpenAI-style address, ending in `/v1`.
    pub base_url: &'static str,
    /// The variable that holds the key.
    pub key_var: &'static str,
    /// Where a key is made, for the link next to the key field.
    pub key_page: &'static str,
    /// Models to choose first when the service lists them, best first.
    pub preferred: &'static [&'static str],
}

impl CloudProvider {
    /// The service with this id.
    pub fn by_id(id: &str) -> Option<CloudProvider> {
        CLOUD_PROVIDERS.iter().copied().find(|p| p.id == id)
    }

    /// The service a model address belongs to.
    pub fn by_url(base_url: &str) -> Option<CloudProvider> {
        let url = base_url.trim().trim_end_matches('/');
        CLOUD_PROVIDERS
            .iter()
            .copied()
            .find(|p| url == p.base_url || url == format!("{}/", p.base_url))
    }

    /// Whether requests need Anthropic's own key header next to the bearer
    /// token. The chat endpoint takes either; the model list only its own.
    pub fn is_anthropic(self) -> bool {
        self.id == "anthropic"
    }
}

/// The services offered in the welcome window and the settings.
pub const CLOUD_PROVIDERS: [CloudProvider; 3] = [
    CloudProvider {
        id: "openai",
        name: "OpenAI",
        base_url: "https://api.openai.com/v1",
        key_var: "OPENAI_API_KEY",
        key_page: "https://platform.openai.com/api-keys",
        preferred: &[
            "gpt-5.5",
            "gpt-5.2",
            "gpt-5.1",
            "gpt-5",
            "gpt-5-mini",
            "gpt-4.1",
        ],
    },
    CloudProvider {
        id: "anthropic",
        name: "Anthropic",
        base_url: "https://api.anthropic.com/v1",
        key_var: "ANTHROPIC_API_KEY",
        key_page: "https://platform.claude.com/settings/keys",
        preferred: &["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"],
    },
    CloudProvider {
        id: "openrouter",
        name: "OpenRouter",
        base_url: "https://openrouter.ai/api/v1",
        key_var: "OPENROUTER_API_KEY",
        key_page: "https://openrouter.ai/settings/keys",
        preferred: &[
            "anthropic/claude-opus-5-5",
            "anthropic/claude-sonnet-5-5",
            "openai/gpt-5.5",
            "openai/gpt-5",
        ],
    },
];

/// What a cloud service or a coding agent means for privacy and cost,
/// shown before it is chosen.
pub const CLOUD_PRIVACY: &str = "Privacy: what you say, and the recent chat and notes sent \
     with it, leave this computer and go to this service.";
pub const CLOUD_COST: &str = "Cost: the service bills your own key for every answer. \
     AlwaysBot does not charge for it or cap it.";
pub const AGENT_PRIVACY: &str = "Privacy: what you say, and the context sent with it, \
     leave this computer and go to the service this agent uses.";
pub const AGENT_COST: &str = "Cost: answers count against your own plan or key with that \
     service. AlwaysBot does not charge for it or cap it.";

/// The file that holds keys.
pub fn key_file(paths: &Paths) -> std::path::PathBuf {
    paths.home.join("keys.env")
}

/// The key held by `var`: from this process's environment, or else from
/// `keys.env`. Empty values count as unset.
pub fn lookup(var: &str) -> Option<String> {
    if var.is_empty() {
        return None;
    }
    let env = std::env::var(var).ok().filter(|v| !v.is_empty());
    env.or_else(|| {
        let paths = Paths::discover().ok()?;
        read(&key_file(&paths)).remove(var)
    })
    .filter(|v| !v.is_empty())
}

/// The key held by `var`, from the environment or else from `keys.env` in
/// the AlwaysBot folder `home`.
pub fn lookup_in(home: &Path, var: &str) -> Option<String> {
    if var.is_empty() {
        return None;
    }
    std::env::var(var)
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| read(&home.join("keys.env")).remove(var))
        .filter(|v| !v.is_empty())
}

/// Takes `var` out of `keys.env` in `home`, if it is there.
pub fn remove(home: &Path, var: &str) -> io::Result<()> {
    let path = home.join("keys.env");
    let mut values = read(&path);
    if values.remove(var).is_none() {
        return Ok(());
    }
    write_all(home, &values)
}

fn read(path: &Path) -> BTreeMap<String, String> {
    symbiont_env::read(path)
}

/// Whether `var` is set in the real environment, so a saved key would not
/// be used.
pub fn set_outside(var: &str) -> bool {
    std::env::var(var).is_ok_and(|v| !v.is_empty())
}

/// Saves `key` as `var` in `keys.env` in `home`, replacing an earlier one.
/// The file is created readable only by its owner.
pub fn save(home: &Path, var: &str, key: &str) -> io::Result<()> {
    let key = key.trim();
    let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidInput, what.to_string());
    if var.is_empty() || !var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(bad("a key needs a plain variable name"));
    }
    if key.is_empty() || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad("the key is empty or has spaces in it"));
    }
    crate::private::create_folder(home)?;
    let path = home.join("keys.env");
    let mut values = read(&path);
    values.insert(var.to_string(), key.to_string());
    write_all(home, &values)
}

/// Saves a password or private link as `var` in `keys.env` in `home`.
/// Unlike an API key it may hold spaces inside; quotes around it survive.
pub fn save_secret(home: &Path, var: &str, secret: &str) -> io::Result<()> {
    let secret = secret.trim();
    let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidInput, what.to_string());
    if var.is_empty() || !var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(bad("a secret needs a plain variable name"));
    }
    if secret.is_empty() || secret.chars().any(char::is_control) {
        return Err(bad("it is empty or has a line break in it"));
    }
    // The file's reader takes one pair of quotes off; add a pair when the
    // value itself starts and ends with one.
    let kept = match (secret.chars().next(), secret.chars().last()) {
        (Some('"'), Some('"')) if secret.len() >= 2 => format!("'{secret}'"),
        (Some('\''), Some('\'')) if secret.len() >= 2 => format!("\"{secret}\""),
        _ => secret.to_string(),
    };
    fs::create_dir_all(home)?;
    let mut values = read(&home.join("keys.env"));
    values.insert(var.to_string(), kept);
    write_all(home, &values)
}

fn write_all(home: &Path, values: &BTreeMap<String, String>) -> io::Result<()> {
    let path = home.join("keys.env");
    let mut text = String::from("# API keys AlwaysBot uses. Keep this file private.\n");
    for (name, value) in values {
        text.push_str(&format!("{name}={value}\n"));
    }
    let tmp = home.join("keys.env.new");
    let _ = fs::remove_file(&tmp);
    let mut file = private_file(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, &path)
}

#[cfg(unix)]
fn private_file(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn private_file(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_keys_are_private_and_replace_older_ones() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), "OPENAI_API_KEY", " sk-one ").unwrap();
        save(dir.path(), "ANTHROPIC_API_KEY", "sk-ant").unwrap();
        save(dir.path(), "OPENAI_API_KEY", "sk-two").unwrap();
        let path = dir.path().join("keys.env");
        save_secret(dir.path(), "ALWAYSBOT_TEST_SECRET", " \"two words\" ").unwrap();
        assert_eq!(
            lookup_in(dir.path(), "ALWAYSBOT_TEST_SECRET").as_deref(),
            Some("\"two words\"")
        );
        remove(dir.path(), "ALWAYSBOT_TEST_SECRET").unwrap();
        assert_eq!(lookup_in(dir.path(), "ALWAYSBOT_TEST_SECRET"), None);
        let values = read(&path);
        assert_eq!(values["OPENAI_API_KEY"], "sk-two");
        assert_eq!(values["ANTHROPIC_API_KEY"], "sk-ant");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn bad_keys_and_names_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert!(save(dir.path(), "OPENAI_API_KEY", "").is_err());
        assert!(save(dir.path(), "OPENAI_API_KEY", "a b").is_err());
        assert!(save(dir.path(), "OPENAI_API_KEY", "a\nB=c").is_err());
        assert!(save(dir.path(), "BAD NAME", "k").is_err());
        assert!(!dir.path().join("keys.env").exists());
    }

    #[test]
    fn services_are_found_by_id_and_address() {
        assert_eq!(
            CloudProvider::by_id("openrouter").unwrap().name,
            "OpenRouter"
        );
        assert_eq!(
            CloudProvider::by_url("https://api.anthropic.com/v1/")
                .unwrap()
                .id,
            "anthropic"
        );
        assert!(CloudProvider::by_url("http://127.0.0.1:11434/v1").is_none());
        for p in CLOUD_PROVIDERS {
            assert_eq!(
                crate::reach::Reach::of_url(p.base_url),
                crate::reach::Reach::Cloud
            );
        }
    }
}
