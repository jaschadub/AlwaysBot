//! Asks a small model on this computer (or the user's own server) whether a
//! line heard without the wake word was said to the bot
//! (`alwaysbot_core::addressed`). Only the bot's last reply and the heard
//! line are sent, never facts, notes or history, and never to the cloud:
//! talk overheard in the room stays at home.

use std::time::{Duration, Instant};

use alwaysbot_core::addressed;
use alwaysbot_core::config::BrainConfig;
use alwaysbot_core::reach::Reach;
use serde_json::{json, Value};

use crate::direct::{api_key, authorize, client_for};

/// How long a check may take before the rules decide instead. A follow-up
/// waits this long at worst. `gemma4:e4b` on four CPU cores, no GPU, took
/// 1.8 to 2.3 s; a GPU answers far sooner.
pub const CHECK_SECONDS: f32 = 3.0;

/// Loading a model that is not in memory yet can take a while.
const WARM_SECONDS: u64 = 120;

/// A model that can tell whether a line was meant for the bot.
#[derive(Clone)]
pub struct Checker {
    client: reqwest::Client,
    url: String,
    model: String,
    api_key: Option<String>,
}

/// What a check found and how long it took.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub verdict: addressed::Verdict,
    /// Whether the model decided; false when the rules did.
    pub by_model: bool,
    pub seconds: f32,
}

impl Checker {
    /// The model in `[brain.direct]`, when it runs on this computer or the
    /// user's own server and has a name. `None` otherwise: what was heard
    /// in the room is never sent to the cloud to find out.
    pub fn for_config(brain: &BrainConfig) -> Option<Self> {
        let direct = &brain.direct;
        if brain.local_reach() == Reach::Cloud || direct.model.trim().is_empty() {
            return None;
        }
        Some(Self {
            client: client_for(&direct.base_url),
            url: format!("{}/chat/completions", direct.base_url.trim_end_matches('/')),
            model: direct.model.clone(),
            api_key: api_key(&direct.api_key_env),
        })
    }

    pub fn model(&self) -> &str {
        &self.model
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
    pub async fn said_to_bot(
        &self,
        bot_name: &str,
        last_reply: Option<&str>,
        heard: &str,
    ) -> Result<Option<bool>, String> {
        let (system, user) = addressed::question(bot_name, last_reply, heard);
        let timeout = Duration::from_secs_f32(CHECK_SECONDS);
        let answer = self.answer(&system, &user, timeout).await?;
        Ok(addressed::read_answer(&answer))
    }

    /// Loads the model, so the first check does not wait for it. Errors are
    /// for the debug output only.
    pub async fn warm(&self) -> Result<(), String> {
        let timeout = Duration::from_secs(WARM_SECONDS);
        self.answer("Answer yes or no.", "Is this a test?", timeout)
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
    use alwaysbot_core::config::Config;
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

    #[test]
    fn overheard_talk_never_goes_to_the_cloud() {
        let mut config = Config::default();
        config.brain.direct.base_url = "https://api.example.com/v1".to_string();
        assert!(Checker::for_config(&config.brain).is_none());
        let config = Config::default();
        assert!(Checker::for_config(&config.brain).is_some());
    }
}
