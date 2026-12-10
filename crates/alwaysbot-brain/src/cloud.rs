//! Checks an API key for a model service in the cloud and lists the models
//! it offers, for the welcome window and the settings. One GET each; no
//! text is sent to a model.

use std::time::Duration;

use alwaysbot_core::keys::CloudProvider;
use serde_json::Value;

use crate::direct::authorize;
use crate::discover::is_chat_model;

/// Words in model names that cannot hold a chat.
const NOT_CHAT: [&str; 12] = [
    "tts",
    "audio",
    "realtime",
    "transcribe",
    "dall-e",
    "image",
    "moderation",
    "davinci",
    "babbage",
    "search",
    "sora",
    "computer-use",
];

/// The service's chat models, preferred ones first. Fails with a short,
/// readable reason when the key is refused or the service cannot be
/// reached.
pub async fn models(provider: CloudProvider, key: &str) -> Result<Vec<String>, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("paste a key first".to_string());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    // OpenRouter lists its models to anyone, so the key is checked on its
    // own page.
    if provider.id == "openrouter" {
        let url = format!("{}/key", provider.base_url);
        check(
            authorize(client.get(&url), &url, key).send().await,
            provider,
        )?;
    }
    let url = format!("{}/models", provider.base_url);
    let response = check(
        authorize(client.get(&url), &url, key).send().await,
        provider,
    )?;
    let listing: Value = response.json().await.map_err(|_| {
        format!(
            "{} sent a model list AlwaysBot could not read",
            provider.name
        )
    })?;
    let names = chat_models(&listing);
    if names.is_empty() {
        return Err(format!(
            "{} lists no chat models for this key",
            provider.name
        ));
    }
    Ok(sorted(provider, names))
}

fn check(
    result: reqwest::Result<reqwest::Response>,
    provider: CloudProvider,
) -> Result<reqwest::Response, String> {
    let response = result.map_err(|e| {
        if e.is_timeout() || e.is_connect() {
            format!(
                "could not reach {}; check the internet connection",
                provider.name
            )
        } else {
            format!("could not ask {}: {e}", provider.name)
        }
    })?;
    match response.status().as_u16() {
        200..=299 => Ok(response),
        401 | 403 => Err(format!("{} did not accept this key", provider.name)),
        402 => Err(format!(
            "{} says the account has no credit left",
            provider.name
        )),
        429 => Err(format!(
            "{} is busy or the key hit its limit; try again soon",
            provider.name
        )),
        code => Err(format!("{} answered with error {code}", provider.name)),
    }
}

fn chat_models(listing: &Value) -> Vec<String> {
    let Some(models) = listing["data"].as_array() else {
        return Vec::new();
    };
    models
        .iter()
        .filter(|model| {
            // OpenRouter says what a model puts out.
            model["architecture"]["output_modalities"]
                .as_array()
                .is_none_or(|out| out.iter().any(|m| m == "text"))
        })
        .filter_map(|model| model["id"].as_str())
        .filter(|name| is_chat_model(name))
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            !NOT_CHAT.iter().any(|word| lower.contains(word))
        })
        .map(str::to_string)
        .collect()
}

fn sorted(provider: CloudProvider, mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names.dedup();
    let mut first: Vec<String> = provider
        .preferred
        .iter()
        .filter(|p| names.iter().any(|n| n == *p))
        .map(|p| p.to_string())
        .collect();
    names.retain(|n| !first.contains(n));
    first.append(&mut names);
    first
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::keys::CloudProvider;
    use serde_json::json;

    #[test]
    fn only_chat_models_are_kept_and_preferred_ones_lead() {
        let listing = json!({"data": [
            {"id": "text-embedding-3-large"},
            {"id": "gpt-4.1"},
            {"id": "gpt-image-1"},
            {"id": "a-model"},
            {"id": "gpt-5"},
            {"id": "gpt-4o-mini-tts"},
            {"id": "whisper-1"},
        ]});
        let openai = CloudProvider::by_id("openai").unwrap();
        let names = sorted(openai, chat_models(&listing));
        assert_eq!(names, ["gpt-5", "gpt-4.1", "a-model"]);
    }

    #[test]
    fn openrouter_models_that_only_draw_are_left_out() {
        let listing = json!({"data": [
            {"id": "x/painter", "architecture": {"output_modalities": ["image"]}},
            {"id": "x/talker", "architecture": {"output_modalities": ["text"]}},
        ]});
        assert_eq!(chat_models(&listing), ["x/talker"]);
    }

    #[tokio::test]
    async fn an_empty_key_is_refused_without_asking() {
        let anthropic = CloudProvider::by_id("anthropic").unwrap();
        assert_eq!(
            models(anthropic, " ").await.unwrap_err(),
            "paste a key first"
        );
    }
}
