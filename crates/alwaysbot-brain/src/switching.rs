//! `/brain` and `/model` with a look at the server: a model the `direct`
//! brain's server does not have is refused before the next message fails.
//! The rest is [`alwaysbot_core::switching`].

use alwaysbot_core::commands::Command;
use alwaysbot_core::config::{Config, DirectConfig};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::switching::{self, Change};

use crate::direct::{model_status, ModelStatus};

/// Does what `/brain` or `/name` asks, as [`switching::change`] does, then
/// asks the server for its models when the `direct` brain got a new model
/// or server. A model it does not list puts the settings back as they were.
/// A server that does not answer keeps the change: it may only be asleep.
pub async fn change(paths: &Paths, command: &Command) -> Option<Change> {
    let before = Config::load(&paths.config()).ok();
    let change = switching::change(paths, command)?;
    if !change.changed {
        return Some(change);
    }
    let (Some(before), Ok(after)) = (before, Config::load(&paths.config())) else {
        return Some(change);
    };
    let Some(picked) = switching::picked_model(&before.brain, &after.brain) else {
        return Some(change);
    };
    let asked = DirectConfig {
        base_url: picked.base_url,
        model: picked.model,
        api_key_env: picked.api_key_env,
        ..DirectConfig::default()
    };
    let ModelStatus::Missing { available } = model_status(&asked).await else {
        return Some(change);
    };
    if before.save(&paths.config()).is_err() {
        return Some(change);
    }
    Some(switching::missing_model(&asked.model, &available))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"data": [{"id": "gemma4:e4b"}]})),
            )
            .mount(&server)
            .await;
        server
    }

    fn home(base_url: &str) -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let mut config = Config::default();
        config.brain.direct.base_url = base_url.to_string();
        config.save(&paths.config()).unwrap();
        (dir, paths)
    }

    fn model(paths: &Paths) -> String {
        Config::load(&paths.config()).unwrap().brain.direct.model
    }

    #[tokio::test]
    async fn a_model_the_server_lacks_is_refused_and_nothing_changes() {
        let server = server().await;
        let (_dir, paths) = home(&format!("{}/v1", server.uri()));
        let was = model(&paths);
        let asked = Command::Brain(Some("model nosuch:1b".to_string()));
        let told = change(&paths, &asked).await.unwrap();
        assert!(!told.changed);
        let text = alwaysbot_core::reply::stored_text(&told.events);
        assert!(text.contains("gemma4:e4b"), "{text}");
        assert_eq!(model(&paths), was);

        // The default model is gemma4:e4b, so pick it again from another.
        let mut config = Config::load(&paths.config()).unwrap();
        config.brain.direct.model = "other:1b".to_string();
        config.save(&paths.config()).unwrap();
        let asked = Command::Brain(Some("model gemma4:e4b".to_string()));
        assert!(change(&paths, &asked).await.unwrap().changed);
        assert_eq!(model(&paths), "gemma4:e4b");
    }

    #[tokio::test]
    async fn a_server_that_does_not_answer_keeps_the_change() {
        let (_dir, paths) = home("http://127.0.0.1:9/v1");
        let asked = Command::Brain(Some("model nosuch:1b".to_string()));
        let told = change(&paths, &asked).await.unwrap();
        assert!(told.changed);
        assert_eq!(model(&paths), "nosuch:1b");
    }
}
