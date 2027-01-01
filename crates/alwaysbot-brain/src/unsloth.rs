//! Unsloth (unsloth.ai) as a model server: telling it apart from other
//! servers, its access token, and keeping its own tools off.
//!
//! Unsloth can run Python, a terminal and web searches on the server for
//! any request, and a server started with `unsloth run` does so unless the
//! request says no. Those would act without AlwaysBot's permissions, so
//! every request AlwaysBot sends to an Unsloth server turns them off.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use alwaysbot_core::endpoints::server_root;
use alwaysbot_core::keys::{self, CloudProvider};
use alwaysbot_core::reach::Reach;
use reqwest::StatusCode;
use serde_json::{json, Value};

use crate::direct::{api_key, client_for};
use crate::discover::{is_chat_model, openai_models, FoundServer, Waiting};

pub const NAME: &str = "Unsloth";

/// The variable that holds the access token, the name Unsloth's own
/// programs use.
pub const KEY_VAR: &str = "UNSLOTH_API_KEY";

/// How every Unsloth access token starts.
const TOKEN_START: &str = "sk-unsloth-";

/// What Unsloth calls itself at `/api/health`, which needs no token.
const SERVICE: &str = "Unsloth UI Backend";

/// Longer than the connect timeout of [`client_for`], so a server that is
/// switched off shows as one that cannot be reached.
const ASK_SECONDS: u64 = 5;

/// How long "this is not Unsloth" holds: another server may be started at
/// the same address while AlwaysBot runs.
const RECHECK: Duration = Duration::from_secs(60);

/// Whether the server at `base_url` (with or without `/v1`) is Unsloth.
/// `Err` when it gave no answer to go by. No token is sent.
pub async fn is_unsloth(client: &reqwest::Client, base_url: &str) -> reqwest::Result<bool> {
    let response = client
        .get(format!("{}/api/health", server_root(base_url)))
        .timeout(Duration::from_secs(ASK_SECONDS))
        .send()
        .await?;
    if response.status().is_server_error() {
        response.error_for_status()?;
        return Ok(false);
    }
    let health: Value = response.json().await.unwrap_or_default();
    Ok(health["service"].as_str() == Some(SERVICE))
}

/// Adds to a chat request what keeps Unsloth's own tools off.
/// `enable_tools` covers the default of `unsloth run`; a server started
/// with `--enable-tools` ignores that and only heeds `tool_choice`.
fn without_tools(body: &mut Value) {
    body["enable_tools"] = json!(false);
    body["mcp_enabled"] = json!(false);
    body["tool_choice"] = json!("none");
}

/// Turns Unsloth's own tools off in the requests to one server, once it is
/// known to be Unsloth. Other servers get the request as it was, since some
/// refuse settings they do not know.
pub struct OwnTools {
    client: reqwest::Client,
    base_url: String,
    /// Known without asking: the key is Unsloth's, or the address is a
    /// cloud service's.
    known: Option<bool>,
    seen: Mutex<Option<(bool, Instant)>>,
}

impl OwnTools {
    pub fn new(client: reqwest::Client, base_url: &str, key: Option<&str>) -> Self {
        let known = if key.is_some_and(|key| key.starts_with(TOKEN_START)) {
            Some(true)
        } else {
            CloudProvider::by_url(base_url).map(|_| false)
        };
        Self {
            client,
            base_url: base_url.to_string(),
            known,
            seen: Mutex::new(None),
        }
    }

    /// For a server whose requests are never changed.
    pub fn left_alone(client: reqwest::Client) -> Self {
        Self {
            known: Some(false),
            ..Self::new(client, "", None)
        }
    }

    fn remembered(&self) -> Option<bool> {
        if self.known.is_some() {
            return self.known;
        }
        let seen = *self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.filter(|(unsloth, at)| *unsloth || at.elapsed() < RECHECK)
            .map(|(unsloth, _)| unsloth)
    }

    /// Turns the tools off in `body` where the server is Unsloth, or did
    /// not say what it is. Fails only when nothing can be reached there.
    pub async fn turn_off(&self, body: &mut Value) -> reqwest::Result<()> {
        let unsloth = match self.remembered() {
            Some(unsloth) => unsloth,
            None => match is_unsloth(&self.client, &self.base_url).await {
                Ok(unsloth) => {
                    *self.seen.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some((unsloth, Instant::now()));
                    unsloth
                }
                Err(e) if e.is_connect() => return Err(e),
                Err(_) => true,
            },
        };
        if unsloth {
            without_tools(body);
        }
        Ok(())
    }
}

/// Whether a row of `/v1/models` is a model Unsloth runs itself.
pub(crate) fn its_own(row: &Value) -> bool {
    row["owned_by"].as_str() == Some("unsloth-studio")
}

/// Whether a row of an Unsloth's `/v1/models` can answer now. It also lists
/// models on disk that are not loaded, which it refuses to answer with
/// unless its user allowed switching, models for pictures and speech, and
/// models of other services it is connected to, which answer in the cloud.
pub(crate) fn answers_now(row: &Value) -> bool {
    its_own(row) && row["loaded"].as_bool() == Some(true) && row["task"].as_str().is_none()
}

async fn list(
    client: &reqwest::Client,
    base_url: &str,
    token: Option<&str>,
) -> reqwest::Result<reqwest::Response> {
    let mut http = client
        .get(format!("{}/v1/models", server_root(base_url)))
        .timeout(Duration::from_secs(ASK_SECONDS));
    if let Some(token) = token {
        http = http.bearer_auth(token);
    }
    http.send().await
}

fn refused(status: StatusCode) -> bool {
    matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
}

/// The Unsloth at `origin`, already known to be one, with the models it
/// has loaded or what it is waiting for.
pub(crate) async fn look(
    client: &reqwest::Client,
    origin: &str,
    token: Option<&str>,
) -> Option<FoundServer> {
    let response = list(client, origin, token).await.ok()?;
    let mut found = FoundServer {
        name: NAME.to_string(),
        base_url: format!("{origin}/v1"),
        ollama: false,
        models: Vec::new(),
        key_env: token.map(|_| KEY_VAR.to_string()).unwrap_or_default(),
        waiting: None,
    };
    if refused(response.status()) {
        found.waiting = Some(Waiting::Token);
        return Some(found);
    }
    let listing: Value = response.error_for_status().ok()?.json().await.ok()?;
    let rows = listing["data"].as_array()?;
    let ready: Vec<&Value> = rows.iter().filter(|row| answers_now(row)).collect();
    found.models = openai_models(&json!({ "data": ready }))?
        .into_iter()
        .filter(|m| is_chat_model(&m.name))
        .collect();
    if found.models.is_empty() {
        found.waiting = Some(Waiting::Model);
    }
    Some(found)
}

/// The saved access token, if any.
pub(crate) fn saved_token() -> Option<String> {
    api_key(KEY_VAR)
}

/// Tries `token` on the Unsloth at `base_url` on this computer and saves it
/// in AlwaysBot's folder `home` when it is accepted.
pub async fn connect(home: &Path, base_url: &str, token: &str) -> Result<(), String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("paste an access token first".to_string());
    }
    if Reach::of_url(base_url) != Reach::ThisComputer {
        return Err("setup only connects to Unsloth on this computer".to_string());
    }
    let client = client_for(base_url);
    if !matches!(is_unsloth(&client, base_url).await, Ok(true)) {
        return Err("Unsloth does not answer any more; is it still running?".to_string());
    }
    let response = list(&client, base_url, Some(token))
        .await
        .map_err(|e| format!("could not ask Unsloth: {e}"))?;
    if refused(response.status()) {
        return Err("Unsloth did not accept this token".to_string());
    }
    if !response.status().is_success() {
        return Err(format!("Unsloth answered {}", response.status()));
    }
    if keys::set_outside(KEY_VAR) {
        return Err(format!(
            "{KEY_VAR} is set in the environment and wins over a token saved here; \
             change it there"
        ));
    }
    keys::save(home, KEY_VAR, token).map_err(|e| format!("could not save the token: {e}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    pub(crate) async fn health(server: &MockServer, service: &str) {
        Mock::given(method("GET"))
            .and(path("/api/health"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"status": "healthy", "service": service})),
            )
            .mount(server)
            .await;
    }

    /// An Unsloth that wants `token` and lists `rows`.
    pub(crate) async fn stand_in(token: &str, rows: Value) -> MockServer {
        let server = MockServer::start().await;
        health(&server, SERVICE).await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("authorization", format!("Bearer {token}").as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": rows})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(401))
            .with_priority(9)
            .mount(&server)
            .await;
        server
    }

    fn rows() -> Value {
        json!([
            {"id": "unsloth/gemma-4-GGUF", "owned_by": "unsloth-studio", "loaded": true},
            {"id": "unsloth/Qwen3-GGUF", "owned_by": "unsloth-studio", "loaded": false},
            {"id": "unsloth/FLUX", "owned_by": "unsloth-studio", "loaded": true,
             "task": "text-to-image"},
            {"id": "openai/gpt-5.5", "owned_by": "openai"},
        ])
    }

    async fn sent(tools: &OwnTools) -> Value {
        let mut body = json!({"model": "m"});
        tools.turn_off(&mut body).await.unwrap();
        body
    }

    #[tokio::test]
    async fn only_unsloth_is_told_to_leave_its_tools() {
        let unsloth = stand_in("t", json!([])).await;
        let client = reqwest::Client::new();
        let base = format!("{}/v1", unsloth.uri());
        let body = sent(&OwnTools::new(client.clone(), &base, None)).await;
        assert_eq!(body["enable_tools"], json!(false));
        assert_eq!(body["mcp_enabled"], json!(false));
        assert_eq!(body["tool_choice"], json!("none"));

        // Another server (404 at the health page) gets nothing extra, and
        // is not asked before every message.
        let other = MockServer::start().await;
        let tools = OwnTools::new(client, &format!("{}/v1", other.uri()), None);
        assert_eq!(sent(&tools).await, json!({"model": "m"}));
        assert_eq!(sent(&tools).await, json!({"model": "m"}));
        assert_eq!(other.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_server_that_does_not_say_what_it_is_gets_no_tools() {
        let server = MockServer::start().await;
        Mock::given(path("/api/health"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let tools = OwnTools::new(reqwest::Client::new(), &server.uri(), None);
        assert_eq!(sent(&tools).await["enable_tools"], json!(false));
    }

    #[tokio::test]
    async fn the_key_or_a_cloud_address_says_it_without_asking() {
        // Nothing listens here, so asking would fail.
        let closed = "http://127.0.0.1:1/v1";
        let client = reqwest::Client::new();
        let with_key = OwnTools::new(client.clone(), closed, Some("sk-unsloth-abc"));
        assert_eq!(sent(&with_key).await["enable_tools"], json!(false));
        let cloud = OwnTools::new(client.clone(), "https://api.openai.com/v1", Some("sk-x"));
        assert_eq!(sent(&cloud).await, json!({"model": "m"}));
        let unknown = OwnTools::new(client, closed, None);
        assert!(unknown.turn_off(&mut json!({})).await.is_err());
    }

    #[tokio::test]
    async fn a_look_finds_loaded_chat_models_or_what_is_missing() {
        let server = stand_in("good", rows()).await;
        let client = reqwest::Client::new();
        let found = look(&client, &server.uri(), Some("good")).await.unwrap();
        let names: Vec<&str> = found.models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["unsloth/gemma-4-GGUF"]);
        assert_eq!(found.key_env, KEY_VAR);
        assert_eq!(found.waiting, None);

        for token in [None, Some("bad")] {
            let found = look(&client, &server.uri(), token).await.unwrap();
            assert_eq!(found.waiting, Some(Waiting::Token));
            assert!(found.models.is_empty());
        }

        let empty = stand_in("good", json!([])).await;
        let found = look(&client, &empty.uri(), Some("good")).await.unwrap();
        assert_eq!(found.waiting, Some(Waiting::Model));
    }

    #[tokio::test]
    async fn a_token_is_saved_only_when_it_works() {
        let server = stand_in("sk-unsloth-good", rows()).await;
        let base = format!("{}/v1", server.uri());
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("keys.env");
        let error = connect(home.path(), &base, "sk-unsloth-bad").await;
        assert!(error.unwrap_err().contains("did not accept"));
        assert!(connect(home.path(), &base, " ").await.is_err());
        let away = connect(home.path(), "http://192.168.1.20:8888/v1", "x").await;
        assert!(away.unwrap_err().contains("this computer"));
        assert!(!file.exists());
        connect(home.path(), &base, " sk-unsloth-good ")
            .await
            .unwrap();
        let saved = std::fs::read_to_string(file).unwrap();
        assert!(saved.contains("sk-unsloth-good"), "{saved}");

        // The token never goes to something that is not Unsloth.
        let other = MockServer::start().await;
        let error = connect(home.path(), &other.uri(), "sk-unsloth-good").await;
        assert!(error.is_err());
        let asked = other.received_requests().await.unwrap();
        assert!(asked
            .iter()
            .all(|r| !r.headers.contains_key("authorization")));
    }
}
