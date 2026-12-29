//! The user's own model server, such as a computer with a big graphics card
//! at home: checking that it answers, which models it has, and which model
//! on this computer stands in while it is away.
//!
//! Only the model list is asked for here; nothing is sent to a model.

use std::time::Duration;

use alwaysbot_core::endpoints::{self, ListedModel};
use alwaysbot_core::reach::Reach;
use serde::Serialize;
use serde_json::Value;

use crate::direct::{api_key, client_for};
use crate::discover::{is_chat_model, ollama_models, openai_models, LocalModel};

/// Which protocol listed the models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ServerApi {
    /// Ollama's own `/api/tags`, which gives sizes too.
    Ollama,
    /// An OpenAI-style `/v1/models` (llama.cpp, vLLM, LM Studio, LocalAI...).
    OpenAi,
}

impl ServerApi {
    pub fn label(self) -> &'static str {
        match self {
            ServerApi::Ollama => "Ollama",
            ServerApi::OpenAi => "an OpenAI-compatible server",
        }
    }
}

/// What a server said when asked for its models.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerCheck {
    /// The address the `direct` brain will use, ending in `/v1`.
    pub base_url: String,
    pub api: ServerApi,
    /// Its chat models; models that cannot chat (embeddings and the like)
    /// are left out.
    pub models: Vec<ListedModel>,
    pub reach: Reach,
}

/// The models in a listing from either protocol.
pub fn models_from(listing: &Value) -> Option<(ServerApi, Vec<ListedModel>)> {
    let (api, models) = match ollama_models(listing) {
        Some(models) => (ServerApi::Ollama, models),
        None => (ServerApi::OpenAi, openai_models(listing)?),
    };
    Some((api, chat_models(models)))
}

fn chat_models(models: Vec<LocalModel>) -> Vec<ListedModel> {
    models
        .into_iter()
        .filter(|m| is_chat_model(&m.name))
        .map(|m| ListedModel {
            name: m.name,
            size: m.size,
        })
        .collect()
}

/// Why a server could not be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ServerError {
    #[error(
        "nothing answers at {0}. Check that the server is on and listens on the network, \
         not only on itself (for Ollama, start it with OLLAMA_HOST=0.0.0.0)"
    )]
    Unreachable(String),
    #[error("{0} wants a key. Put it in an environment variable and pass its name with --key-env")]
    NeedsKey(String),
    #[error("{0} answered, but not with a list of models; is it a model server?")]
    NotAModelServer(String),
}

/// Asks the server at `base_url` (ending in `/v1`) for its models: Ollama's
/// `/api/tags` first, then the OpenAI-style `/v1/models`.
pub async fn check(base_url: &str, api_key_env: &str) -> Result<ServerCheck, ServerError> {
    let client = client_for(base_url);
    let timeout = Duration::from_secs(6);
    let key = api_key(api_key_env);
    let get = |url: String| {
        let mut request = client.get(url).timeout(timeout);
        if let Some(key) = &key {
            request = request.bearer_auth(key);
        }
        request.send()
    };
    let root = endpoints::server_root(base_url);
    let mut answered = false;
    if let Ok(response) = get(format!("{root}/api/tags")).await {
        answered = true;
        if response.status().is_success() {
            if let Ok(listing) = response.json::<Value>().await {
                if let Some(models) = ollama_models(&listing) {
                    return Ok(found(base_url, ServerApi::Ollama, chat_models(models)));
                }
            }
        }
    }
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    match get(url).await {
        Ok(response) if matches!(response.status().as_u16(), 401 | 403) => {
            Err(ServerError::NeedsKey(base_url.to_string()))
        }
        Ok(response) if response.status().is_success() => {
            match response
                .json::<Value>()
                .await
                .ok()
                .as_ref()
                .and_then(models_from)
            {
                Some((api, models)) => Ok(found(base_url, api, models)),
                None => Err(ServerError::NotAModelServer(base_url.to_string())),
            }
        }
        Ok(_) => Err(ServerError::NotAModelServer(base_url.to_string())),
        Err(_) if answered => Err(ServerError::NotAModelServer(base_url.to_string())),
        Err(_) => Err(ServerError::Unreachable(base_url.to_string())),
    }
}

fn found(base_url: &str, api: ServerApi, models: Vec<ListedModel>) -> ServerCheck {
    ServerCheck {
        base_url: base_url.to_string(),
        api,
        models,
        reach: Reach::of_url(base_url),
    }
}

/// The model on this computer that answers while the server is away, from
/// the server in `[brain.direct]`: the configured model when this computer
/// has it, else its smallest one. `None` when that server is not on this
/// computer, does not answer or has no chat model.
pub async fn standby(local: &alwaysbot_core::config::DirectConfig) -> Option<String> {
    let reach = local
        .reach
        .unwrap_or_else(|| Reach::of_model(&local.base_url, &local.model));
    if reach != Reach::ThisComputer {
        return None;
    }
    let listed = check(&local.base_url, &local.api_key_env).await.ok()?;
    endpoints::pick_standby_model(&listed.models, &local.model)
}

/// The model on this computer that stands in right now: the model saved in
/// `[brain.direct]`, when a server on this computer answers and has it.
/// Unlike [`standby`] it picks nothing else, because nothing else would be
/// asked until `alwaysbot server use` saves it.
pub async fn standing_in(local: &alwaysbot_core::config::DirectConfig) -> Option<String> {
    let reach = local
        .reach
        .unwrap_or_else(|| Reach::of_model(&local.base_url, &local.model));
    if reach != Reach::ThisComputer {
        return None;
    }
    let listed = check(&local.base_url, &local.api_key_env).await.ok()?;
    listed
        .models
        .iter()
        .any(|m| endpoints::same_model(&m.name, &local.model))
        .then(|| local.model.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn reads_both_kinds_of_model_list() {
        let ollama = json!({"models": [
            {"name": "qwen3.8:27b", "size": 17_000_000_000_u64},
            {"name": "nomic-embed-text:latest", "size": 270_000_000_u64},
        ]});
        let (api, models) = models_from(&ollama).unwrap();
        assert_eq!(api, ServerApi::Ollama);
        assert_eq!(
            models,
            vec![ListedModel {
                name: "qwen3.8:27b".into(),
                size: Some(17_000_000_000)
            }]
        );
        let openai =
            json!({"object": "list", "data": [{"id": "Qwen/Qwen3-32B"}, {"id": "bge-m3"}]});
        let (api, models) = models_from(&openai).unwrap();
        assert_eq!(api, ServerApi::OpenAi);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].name, "Qwen/Qwen3-32B");
        assert_eq!(models[0].size, None);
        assert!(models_from(&json!({"error": "no"})).is_none());
    }

    #[tokio::test]
    async fn asks_ollama_first() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/tags"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"models": [{"name": "gemma4:26b", "size": 16_u64}]})),
            )
            .mount(&server)
            .await;
        let base = format!("{}/v1", server.uri());
        let found = check(&base, "").await.unwrap();
        assert_eq!(found.api, ServerApi::Ollama);
        assert_eq!(found.models[0].name, "gemma4:26b");
        assert_eq!(found.reach, Reach::ThisComputer);
    }

    #[tokio::test]
    async fn falls_back_to_the_openai_list_with_the_key() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("authorization", "Bearer sekrit"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"data": [{"id": "big"}]})),
            )
            .mount(&server)
            .await;
        // A variable name no other test uses.
        std::env::set_var("ALWAYSBOT_TEST_SERVER_KEY", "sekrit");
        let base = format!("{}/v1", server.uri());
        let found = check(&base, "ALWAYSBOT_TEST_SERVER_KEY").await.unwrap();
        assert_eq!(found.api, ServerApi::OpenAi);
        assert_eq!(found.models[0].name, "big");
        // Without the key the server turns the list down.
        let error = check(&base, "").await.unwrap_err();
        assert!(matches!(error, ServerError::NotAModelServer(_)), "{error}");
    }

    #[tokio::test]
    async fn says_when_a_key_is_wanted() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let error = check(&format!("{}/v1", server.uri()), "")
            .await
            .unwrap_err();
        assert!(matches!(error, ServerError::NeedsKey(_)));
        assert!(error.to_string().contains("--key-env"));
    }

    #[tokio::test]
    async fn a_closed_port_is_unreachable() {
        let error = check("http://127.0.0.1:1/v1", "").await.unwrap_err();
        assert!(matches!(error, ServerError::Unreachable(_)));
        assert!(error.to_string().contains("OLLAMA_HOST"));
    }
}
