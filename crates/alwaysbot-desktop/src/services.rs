//! The cloud model services and the privacy and cost notes that the welcome
//! window and the settings show next to them.

use alwaysbot_core::keys::{self, CloudProvider, CLOUD_PROVIDERS};
use serde::Serialize;

/// A cloud service as the windows show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Service {
    pub id: &'static str,
    pub name: &'static str,
    pub base_url: &'static str,
    pub key_var: &'static str,
    /// Where a key is made.
    pub key_page: &'static str,
    /// Models to suggest before the key is checked.
    pub suggested: Vec<&'static str>,
    /// A key is saved or set in the environment.
    pub has_key: bool,
    /// The key comes from the environment, so a typed one is not used.
    pub key_from_environment: bool,
}

/// What a brain outside this computer means, shown before it is picked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notes {
    pub cloud_privacy: &'static str,
    pub cloud_cost: &'static str,
    pub agent_privacy: &'static str,
    pub agent_cost: &'static str,
}

pub fn notes() -> Notes {
    Notes {
        cloud_privacy: keys::CLOUD_PRIVACY,
        cloud_cost: keys::CLOUD_COST,
        agent_privacy: keys::AGENT_PRIVACY,
        agent_cost: keys::AGENT_COST,
    }
}

fn service(provider: CloudProvider) -> Service {
    Service {
        id: provider.id,
        name: provider.name,
        base_url: provider.base_url,
        key_var: provider.key_var,
        key_page: provider.key_page,
        suggested: provider.preferred.to_vec(),
        has_key: keys::lookup(provider.key_var).is_some(),
        key_from_environment: keys::set_outside(provider.key_var),
    }
}

pub fn all() -> Vec<Service> {
    CLOUD_PROVIDERS.into_iter().map(service).collect()
}

/// Checks a key and lists the service's chat models. An empty key means
/// the one already saved. A key that works is saved, readable only by the
/// user.
pub async fn check_key(id: &str, key: &str) -> Result<Vec<String>, String> {
    let provider = CloudProvider::by_id(id).ok_or("unknown service")?;
    let typed = key.trim();
    let key = if typed.is_empty() {
        keys::lookup(provider.key_var)
            .ok_or_else(|| format!("paste your {} key first", provider.name))?
    } else {
        typed.to_string()
    };
    let models = alwaysbot_brain::cloud::models(provider, &key).await?;
    if !typed.is_empty() {
        save_key(provider, typed)?;
    }
    Ok(models)
}

/// Saves a key for a service in AlwaysBot's folder.
pub fn save_key(provider: CloudProvider, key: &str) -> Result<(), String> {
    let paths = alwaysbot_core::paths::Paths::discover().map_err(|e| e.to_string())?;
    keys::save(&paths.home, provider.key_var, key)
        .map_err(|e| format!("could not save the key: {e}"))
}

/// Opens one of the pages the windows link to (where keys are made, where
/// Ollama is downloaded) in the browser. Other addresses are refused.
pub fn open_page(url: &str) -> Result<(), String> {
    let known = url == alwaysbot_brain::discover::OLLAMA_DOWNLOAD_PAGE
        || CLOUD_PROVIDERS.iter().any(|p| p.key_page == url);
    if !known {
        return Err("only the pages AlwaysBot names open from here".to_string());
    }
    crate::sheet::sheet_open_link(url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_named_pages_open() {
        assert!(open_page("https://example.com").is_err());
        assert!(open_page("file:///etc/passwd").is_err());
    }

    #[test]
    fn every_service_is_offered_with_its_key_variable() {
        let all = all();
        assert_eq!(all.len(), 3);
        assert!(all.iter().any(|s| s.key_var == "ANTHROPIC_API_KEY"));
        assert!(notes().cloud_cost.contains("does not charge"));
    }
}
