//! Asks a small model on this computer (or the user's own server) whether a
//! line heard without the wake word was said to the bot
//! (`alwaysbot_core::addressed`). Only the bot's last reply and the heard
//! line are sent, never facts, notes or history, and never to the cloud:
//! talk overheard in the room stays at home.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use alwaysbot_core::addressed;
use alwaysbot_core::config::{BrainConfig, BrainKind, Config};
use alwaysbot_core::reach::Reach;
use serde_json::{json, Value};

use crate::direct::{api_key, authorize, client_for};

#[cfg(feature = "laya")]
mod laya;

/// How long a check may take before the rules decide instead. A follow-up
/// waits this long at worst. `gemma4:e4b` on four CPU cores, no GPU, took
/// 1.8 to 2.3 s; a GPU answers far sooner.
pub const CHECK_SECONDS: f32 = 3.0;

/// Loading a model that is not in memory yet can take a while.
const WARM_SECONDS: u64 = 120;

/// What can tell whether a line was meant for the bot.
#[derive(Clone)]
pub struct Checker {
    /// Asked first, when there is one.
    #[cfg(feature = "laya")]
    laya: Option<laya::Laya>,
    /// Asked without it, or when it cannot be loaded.
    server: Option<Server>,
}

impl Checker {
    /// The model in `[brain.direct]`, when it runs on this computer or the
    /// user's own server and has a name. `None` otherwise: what was heard
    /// in the room is never sent to the cloud to find out.
    pub fn for_config(brain: &BrainConfig) -> Option<Self> {
        Server::for_config(brain).map(Self::asking)
    }

    fn asking(server: Server) -> Self {
        Self {
            #[cfg(feature = "laya")]
            laya: None,
            server: Some(server),
        }
    }

    /// What to ask in this setup: the tuned model in the user's folder
    /// (`overheard_model`), with a model server behind it, or the server
    /// alone.
    pub fn for_setup(config: &Config, symbiont_dir: &Path) -> Option<Self> {
        let server = Server::for_setup(&config.brain, symbiont_dir);
        #[cfg(feature = "laya")]
        {
            let folder = config.voice.overheard_model.trim();
            if !folder.is_empty() {
                let dir = alwaysbot_core::paths::expand_home(folder);
                return Some(Self {
                    laya: Some(laya::Laya::at(dir)),
                    server,
                });
            }
        }
        server.map(Self::asking)
    }

    /// The server's model, or the tuned model's folder when there is only
    /// that.
    pub fn model(&self) -> String {
        #[cfg(feature = "laya")]
        if let Some(laya) = &self.laya {
            return laya.dir().display().to_string();
        }
        self.server
            .as_ref()
            .map(|s| s.model().to_string())
            .unwrap_or_default()
    }

    /// Asks whether `heard` was said to the bot, after it said `last_reply`.
    /// `None` when the model did not answer yes or no in time.
    pub async fn said_to_bot(
        &self,
        bot_name: &str,
        last_reply: Option<&str>,
        heard: &str,
    ) -> Result<Option<bool>, String> {
        #[cfg(feature = "laya")]
        if let Some(laya) = &self.laya {
            match laya.said_to_bot(bot_name, last_reply, heard).await {
                Ok(yes) => return Ok(Some(yes)),
                Err(e) if self.server.is_none() => return Err(e),
                Err(_) => {}
            }
        }
        match &self.server {
            Some(server) => server.said_to_bot(bot_name, last_reply, heard).await,
            None => Ok(None),
        }
    }

    /// Which model will check overheard talk and where it is, for
    /// `alwaysbot doctor`. `Err` says what is wrong.
    pub async fn which(&self) -> Result<(String, String), String> {
        #[cfg(feature = "laya")]
        if let Some(laya) = &self.laya {
            return laya
                .warm()
                .await
                .map(|()| ("Laya".to_string(), laya.dir().display().to_string()));
        }
        match &self.server {
            Some(server) => server.which().await,
            None => Err("no model".to_string()),
        }
    }

    /// Loads the model, so the first check does not wait for it, and finds
    /// out which model answers. Errors are for the debug output only.
    pub async fn warm(&self) -> Result<(), String> {
        #[cfg(feature = "laya")]
        if let Some(laya) = &self.laya {
            match laya.warm().await {
                Err(e) if self.server.is_none() => return Err(e),
                Err(_) => {}
                ok => return ok,
            }
        }
        match &self.server {
            Some(server) => server.warm().await,
            None => Ok(()),
        }
    }
}

/// A model on a model server.
#[derive(Clone)]
struct Server {
    client: reqwest::Client,
    url: String,
    model: String,
    api_key: Option<String>,
    /// Another model to ask when this one is not there, and whether it
    /// was needed: a model missing on the server is not asked again.
    fallback: Option<Box<Server>>,
    use_fallback: Arc<AtomicBool>,
}

/// What a check found and how long it took.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub verdict: addressed::Verdict,
    /// Whether the model decided; false when the rules did.
    pub by_model: bool,
    pub seconds: f32,
}

impl Server {
    /// The model in `[brain.direct]`, never one in the cloud.
    fn for_config(brain: &BrainConfig) -> Option<Self> {
        let direct = &brain.direct;
        if brain.local_reach() == Reach::Cloud || direct.model.trim().is_empty() {
            return None;
        }
        Some(Self::at(
            &direct.base_url,
            &direct.model,
            &direct.api_key_env,
        ))
    }

    fn at(base_url: &str, model: &str, key_name: &str) -> Self {
        Self {
            client: client_for(base_url),
            url: format!("{}/chat/completions", base_url.trim_end_matches('/')),
            model: model.to_string(),
            api_key: api_key(key_name),
            fallback: None,
            use_fallback: Arc::new(AtomicBool::new(false)),
        }
    }

    /// The model to ask in this setup. With Symbiont as the brain, the
    /// model Symbiont answers with comes first when it is at home: it is
    /// the one already loaded, so the check neither waits for a second
    /// model nor pushes the first out of memory. `[brain.direct]` stands
    /// in when it is missing. Never a model in the cloud.
    fn for_setup(brain: &BrainConfig, symbiont_dir: &Path) -> Option<Self> {
        let direct = Self::for_config(brain);
        if brain.kind != BrainKind::Symbiont {
            return direct;
        }
        let runtime = alwaysbot_core::symbiont_env::runtime_model(symbiont_dir).filter(|m| {
            !m.model.trim().is_empty() && Reach::of_model(&m.base_url, &m.model) != Reach::Cloud
        });
        let Some(runtime) = runtime else {
            return direct;
        };
        let mut first = Self::at(&runtime.base_url, &runtime.model, runtime.provider.key);
        if let Some(direct) = direct.filter(|d| d.model != first.model || d.url != first.url) {
            first.fallback = Some(Box::new(direct));
        }
        Some(first)
    }

    /// The model that answers checks now.
    fn active(&self) -> &Server {
        match &self.fallback {
            Some(fallback) if self.use_fallback.load(Ordering::Relaxed) => fallback.active(),
            _ => self,
        }
    }

    fn model(&self) -> &str {
        &self.active().model
    }

    fn body(&self, system: &str, user: &str, plain: bool) -> Value {
        let mut body = json!({
            "model": self.model,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user},
            ],
            "stream": false,
            "temperature": 0,
            "max_tokens": 4,
        });
        if !plain {
            // A thinking model would spend its few words thinking. Servers
            // that do not know the setting ignore it; one that refuses it
            // is asked again without.
            body["reasoning_effort"] = json!("none");
        }
        body
    }

    async fn post(&self, body: &Value, timeout: Duration) -> Result<reqwest::Response, String> {
        let mut http = self.client.post(&self.url).timeout(timeout).json(body);
        if let Some(key) = &self.api_key {
            http = authorize(http, &self.url, key);
        }
        http.send().await.map_err(|e| e.to_string())
    }

    /// The model's word on `system` and `user`, or why there is none.
    async fn answer(&self, system: &str, user: &str, timeout: Duration) -> Result<String, String> {
        let started = Instant::now();
        let mut response = self.post(&self.body(system, user, false), timeout).await?;
        if response.status().is_client_error() {
            let left = timeout.saturating_sub(started.elapsed());
            response = self.post(&self.body(system, user, true), left).await?;
        }
        let status = response.status();
        if !status.is_success() {
            return Err(format!("{} answered {status}", self.url));
        }
        let value: Value = response.json().await.map_err(|e| e.to_string())?;
        Ok(value["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .to_string())
    }

    /// Asks whether `heard` was said to the bot, after it said `last_reply`.
    /// `None` when the model did not answer yes or no in time.
    async fn said_to_bot(
        &self,
        bot_name: &str,
        last_reply: Option<&str>,
        heard: &str,
    ) -> Result<Option<bool>, String> {
        let (system, user) = addressed::question(bot_name, last_reply, heard);
        let timeout = Duration::from_secs_f32(CHECK_SECONDS);
        let answer = self.answer_or_fall_back(&system, &user, timeout).await?;
        Ok(addressed::read_answer(&answer))
    }

    /// Asks the active model; when it is not there, switches to the
    /// fallback for good and asks that in the time left.
    async fn answer_or_fall_back(
        &self,
        system: &str,
        user: &str,
        timeout: Duration,
    ) -> Result<String, String> {
        let started = Instant::now();
        let active = self.active();
        match active.answer(system, user, timeout).await {
            Err(e) if !std::ptr::eq(active, self) || self.fallback.is_none() => Err(e),
            Err(e) => {
                self.use_fallback.store(true, Ordering::Relaxed);
                let left = timeout.saturating_sub(started.elapsed());
                let fallback = self.active();
                fallback
                    .answer(system, user, left)
                    .await
                    .map_err(|e2| format!("{e}; then {}: {e2}", fallback.model))
            }
            ok => ok,
        }
    }

    /// Whether the server lists this model: `Ok(true)` yes, `Ok(false)` it
    /// answered without it, `Err` when it could not be asked.
    async fn listed(&self) -> Result<bool, String> {
        let base = self.url.trim_end_matches("/chat/completions");
        let mut http = self
            .client
            .get(format!("{base}/models"))
            .timeout(Duration::from_secs(5));
        if let Some(key) = &self.api_key {
            http = authorize(http, base, key);
        }
        let response = http.send().await.map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(format!("{base}/models answered {}", response.status()));
        }
        let value: Value = response.json().await.map_err(|e| e.to_string())?;
        let names = value["data"].as_array().cloned().unwrap_or_default();
        Ok(names
            .iter()
            .filter_map(|m| m["id"].as_str())
            .any(|id| id == self.model || id.strip_suffix(":latest") == Some(&self.model)))
    }

    /// Which model will check overheard talk, for `alwaysbot doctor`: the
    /// first in line that its server lists. `Err` says what is wrong.
    async fn which(&self) -> Result<(String, String), String> {
        let mut tried = Vec::new();
        let mut next = Some(self);
        while let Some(checker) = next {
            match checker.listed().await {
                Ok(true) => return Ok((checker.model.clone(), checker.url.clone())),
                Ok(false) => tried.push(format!("{} is not on that server", checker.model)),
                Err(e) => tried.push(format!("{}: {e}", checker.model)),
            }
            next = checker.fallback.as_deref();
        }
        Err(tried.join("; "))
    }

    /// Loads the model, so the first check does not wait for it, and finds
    /// out which model answers. Errors are for the debug output only.
    async fn warm(&self) -> Result<(), String> {
        let timeout = Duration::from_secs(WARM_SECONDS);
        self.answer_or_fall_back("Answer yes or no.", "Is this a test?", timeout)
            .await
            .map(|_| ())
    }
}

/// Decides whether `heard`, picked up without the wake word, was said to
/// the bot: by rule when that is clear, else by `checker`'s model, else
/// (no model, no answer in time) by rule again.
pub async fn check(
    checker: Option<&Checker>,
    bot_name: &str,
    last_reply: Option<&str>,
    heard: &str,
) -> Checked {
    let started = Instant::now();
    let done = |verdict, by_model| Checked {
        verdict,
        by_model,
        seconds: started.elapsed().as_secs_f32(),
    };
    let quick = addressed::quick(heard, bot_name, last_reply);
    if quick != addressed::Verdict::Unsure {
        return done(quick, false);
    }
    if let Some(checker) = checker {
        match checker.said_to_bot(bot_name, last_reply, heard).await {
            Ok(Some(true)) => return done(addressed::Verdict::ForMe("the model says so"), true),
            Ok(Some(false)) => {
                return done(addressed::Verdict::NotForMe("the model says so"), true)
            }
            Ok(None) => {}
            Err(e) => {
                if std::env::var_os("ALWAYSBOT_VOICE_DEBUG").is_some() {
                    eprintln!("follow-up check: the model gave no answer ({e}); rules decide");
                }
            }
        }
    }
    done(addressed::by_rule(heard, last_reply), false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// A model server on loopback that answers every request with `word`
    /// and keeps the requests' bodies.
    async fn model_server(
        word: &'static str,
        refuse_reasoning: bool,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let bodies = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = bodies.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                loop {
                    let n = socket.read(&mut buffer).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..n]);
                    let text = String::from_utf8_lossy(&request);
                    if let Some(head) = text.find("\r\n\r\n") {
                        let length = text[..head]
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if request.len() >= head + 4 + length {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&request).to_string();
                let body = text
                    .split("\r\n\r\n")
                    .nth(1)
                    .unwrap_or_default()
                    .to_string();
                if text.starts_with("GET ") {
                    let reply = json!({"data": [{"id": "small"}]}).to_string();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                        reply.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                    continue;
                }
                kept.lock().unwrap().push(body.clone());
                let (status, reply) = if refuse_reasoning && body.contains("reasoning_effort") {
                    ("400 Bad Request", "{}".to_string())
                } else {
                    (
                        "200 OK",
                        json!({"choices": [{"message": {"content": word}}]}).to_string(),
                    )
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });
        (format!("http://{address}/v1"), bodies)
    }

    fn brain_at(url: &str) -> BrainConfig {
        let mut config = Config::default();
        config.brain.direct.base_url = url.to_string();
        config.brain.direct.model = "small".to_string();
        config.brain
    }

    fn with(brain: &BrainConfig) -> Config {
        Config {
            brain: brain.clone(),
            ..Config::default()
        }
    }

    const REPLY: &str = "It will be sunny tomorrow in Lisbon.";

    #[tokio::test]
    async fn the_model_decides_what_the_rules_cannot() {
        let (url, bodies) = model_server("No", false).await;
        let checker = Checker::for_config(&brain_at(&url)).unwrap();
        let heard = "Did you pick up the kids already?";
        let checked = check(Some(&checker), "Nova", Some(REPLY), heard).await;
        assert_eq!(
            checked.verdict,
            addressed::Verdict::NotForMe("the model says so")
        );
        assert!(checked.by_model);
        // Only the last reply and the heard line went out.
        let sent = bodies.lock().unwrap().join("\n");
        assert!(sent.contains("pick up the kids"));
        assert!(sent.contains("sunny tomorrow"));
    }

    #[tokio::test]
    async fn clear_cases_never_reach_the_model() {
        let (url, bodies) = model_server("No", false).await;
        let checker = Checker::for_config(&brain_at(&url)).unwrap();
        let checked = check(Some(&checker), "Nova", Some(REPLY), "Nova, and Saturday?").await;
        assert!(checked.verdict.for_me());
        assert!(!checked.by_model);
        assert!(bodies.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_server_that_refuses_the_thinking_setting_is_asked_without() {
        let (url, bodies) = model_server("yes", true).await;
        let checker = Checker::for_config(&brain_at(&url)).unwrap();
        let checked = check(Some(&checker), "Nova", Some(REPLY), "Is that in Celsius?").await;
        assert_eq!(
            checked.verdict,
            addressed::Verdict::ForMe("the model says so")
        );
        assert_eq!(bodies.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn without_a_model_the_rules_decide() {
        let heard = "Honey, where did you put my keys?";
        let checked = check(None, "Nova", Some(REPLY), heard).await;
        assert!(!checked.verdict.for_me());
        // Nothing listening: the rules decide, quickly.
        let checker = Checker::for_config(&brain_at("http://127.0.0.1:9/v1")).unwrap();
        let checked = check(Some(&checker), "Nova", Some(REPLY), heard).await;
        assert!(!checked.verdict.for_me());
        assert!(!checked.by_model);
    }

    #[tokio::test]
    async fn with_symbiont_its_own_model_is_asked_and_direct_stands_in() {
        let (url, bodies) = model_server("No", false).await;
        let dir = tempfile::tempdir().unwrap();
        // Symbiont's model is not there (nothing listens); direct is.
        std::fs::write(
            dir.path().join(".env"),
            "OPENAI_API_KEY=ollama\nOPENAI_BASE_URL=http://127.0.0.1:9/v1\nCHAT_MODEL=big\n",
        )
        .unwrap();
        let mut brain = brain_at(&url);
        brain.kind = BrainKind::Symbiont;
        let checker = Checker::for_setup(&with(&brain), dir.path()).unwrap();
        assert_eq!(checker.model(), "big");
        checker.warm().await.unwrap();
        assert_eq!(checker.model(), "small");
        let checked = check(Some(&checker), "Nova", Some(REPLY), "Who's at the door?").await;
        assert!(checked.by_model);
        assert!(!bodies.lock().unwrap().is_empty());
        assert_eq!(checker.which().await.unwrap().0, "small");
        // Another brain: only direct.
        brain.kind = BrainKind::Direct;
        assert_eq!(
            Checker::for_setup(&with(&brain), dir.path())
                .unwrap()
                .model(),
            "small"
        );
    }

    #[test]
    fn overheard_talk_never_goes_to_the_cloud() {
        let mut config = Config::default();
        config.brain.direct.base_url = "https://api.example.com/v1".to_string();
        assert!(Checker::for_config(&config.brain).is_none());
        let config = Config::default();
        assert!(Checker::for_config(&config.brain).is_some());
    }

    /// A folder without a model in it: the server is asked as before, and
    /// `alwaysbot doctor` says what is missing.
    #[cfg(feature = "laya")]
    #[tokio::test]
    async fn without_its_files_the_tuned_model_leaves_it_to_the_server() {
        let (url, _) = model_server("No", false).await;
        let dir = tempfile::tempdir().unwrap();
        let mut config = with(&brain_at(&url));
        config.voice.overheard_model = dir.path().display().to_string();
        let checker = Checker::for_setup(&config, dir.path()).unwrap();
        checker.warm().await.unwrap();
        let checked = check(Some(&checker), "Nova", Some(REPLY), "Who's at the door?").await;
        assert!(checked.by_model);
        assert!(!checked.verdict.for_me());
        assert!(checker.which().await.unwrap_err().contains("question.json"));
    }
}
