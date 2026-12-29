//! Where the `direct` brain sends its requests besides a model on this
//! computer: the user's own server (a home GPU) or a personal agent such as
//! OpenClaw or Hermes Agent that serves an OpenAI-style chat endpoint.
//!
//! Both are settings of the `direct` brain, not brains of their own: they
//! speak the same protocol. A personal agent comes before the server, and
//! the server before the model in `[brain.direct]`, which stays the model
//! on this computer that answers when the server is away.

use serde::{Deserialize, Serialize};

use crate::config::{validate_model, ConfigError, DirectConfig};
use crate::reach::{is_passed_on, Reach};

/// Ollama's port, assumed for an address given without one.
pub const OLLAMA_PORT: u16 = 11434;

/// What the chat says when the user's own server does not answer and the
/// model on this computer stands in.
pub const SERVER_AWAY: &str = "Home GPU unavailable";

/// The user's own model server, such as a computer with a big graphics card
/// at home. `[brain.server]` in the configuration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    /// Whether the `direct` brain answers with the server. Turning it off
    /// keeps the address for next time.
    pub on: bool,
    /// Base URL ending in `/v1`.
    pub base_url: String,
    pub model: String,
    /// Environment variable holding a key, for a server that wants one.
    /// Read from the environment or the Symbiont project's `.env`; the key
    /// itself is never written to the configuration.
    pub api_key_env: String,
    /// Where the server runs, for an address that does not show it, such as
    /// a name of the user's own that public DNS resolves.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
}

impl ServerConfig {
    /// Whether nothing was ever set, so the table can stay out of the file.
    pub fn is_unset(&self) -> bool {
        *self == ServerConfig::default()
    }

    pub fn reach(&self) -> Reach {
        self.reach
            .unwrap_or_else(|| Reach::of_model(&self.base_url, &self.model))
    }

    /// The server as a `direct` endpoint, with the temperature of the model
    /// on this computer.
    pub fn as_direct(&self, local: &DirectConfig) -> DirectConfig {
        DirectConfig {
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            api_key_env: self.api_key_env.clone(),
            temperature: local.temperature,
            reach: Some(self.reach()),
        }
    }
}

/// A personal agent AlwaysBot knows how to reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentPreset {
    /// OpenClaw's gateway, with its OpenAI-style endpoint turned on
    /// (`gateway.http.endpoints.chatCompletions.enabled`).
    #[default]
    Openclaw,
    /// Hermes Agent's API server (`API_SERVER_ENABLED=true`, then
    /// `hermes gateway`).
    Hermes,
}

impl AgentPreset {
    pub const ALL: [AgentPreset; 2] = [AgentPreset::Openclaw, AgentPreset::Hermes];

    /// The name used on the command line, in the file and in answer labels.
    pub fn as_str(self) -> &'static str {
        match self {
            AgentPreset::Openclaw => "openclaw",
            AgentPreset::Hermes => "hermes",
        }
    }

    /// The name people know it by.
    pub fn title(self) -> &'static str {
        match self {
            AgentPreset::Openclaw => "OpenClaw",
            AgentPreset::Hermes => "Hermes Agent",
        }
    }

    /// Where the agent's endpoint listens unless told otherwise.
    pub fn base_url(self) -> &'static str {
        match self {
            AgentPreset::Openclaw => "http://127.0.0.1:18789/v1",
            AgentPreset::Hermes => "http://127.0.0.1:8642/v1",
        }
    }

    /// The model name that picks the agent: OpenClaw routes
    /// `openclaw/<agentId>`, Hermes Agent lists itself as `hermes-agent`.
    pub fn model(self) -> &'static str {
        match self {
            AgentPreset::Openclaw => "openclaw/default",
            AgentPreset::Hermes => "hermes-agent",
        }
    }

    /// The variable the agent's own docs keep its key in, which AlwaysBot
    /// reads too.
    pub fn key_env(self) -> &'static str {
        match self {
            AgentPreset::Openclaw => "OPENCLAW_GATEWAY_TOKEN",
            AgentPreset::Hermes => "API_SERVER_KEY",
        }
    }

    /// How to turn the endpoint on, in one sentence.
    pub fn how_to_enable(self) -> &'static str {
        match self {
            AgentPreset::Openclaw => {
                "turn on gateway.http.endpoints.chatCompletions.enabled in OpenClaw's \
                 configuration and restart the gateway"
            }
            AgentPreset::Hermes => {
                "put API_SERVER_ENABLED=true and an API_SERVER_KEY in ~/.hermes/.env, then \
                 run `hermes gateway`"
            }
        }
    }

    /// The model name for an OpenClaw agent id: `main` becomes
    /// `openclaw/main`; a full name is kept.
    pub fn model_for(self, name: &str) -> String {
        let name = name.trim();
        match self {
            AgentPreset::Openclaw
                if !name.is_empty()
                    && !name.starts_with("openclaw")
                    && !name.starts_with("agent:") =>
            {
                format!("openclaw/{name}")
            }
            _ if name.is_empty() => self.model().to_string(),
            _ => name.to_string(),
        }
    }
}

impl std::fmt::Display for AgentPreset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for AgentPreset {
    type Err = ConfigError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "openclaw" => Ok(AgentPreset::Openclaw),
            "hermes" | "hermes-agent" => Ok(AgentPreset::Hermes),
            other => Err(ConfigError::Invalid(format!(
                "'{other}' is not a known agent; use openclaw or hermes"
            ))),
        }
    }
}

/// A personal agent as the `direct` brain's endpoint. `[brain.agent]` in
/// the configuration.
///
/// The agent runs its tools with the permissions the user gave it, outside
/// Symbiont, and may send what it gets to a cloud model or a web service.
/// So it counts as the cloud whatever address AlwaysBot talks to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentConfig {
    /// Whether the `direct` brain answers with the agent.
    pub on: bool,
    pub preset: AgentPreset,
    pub base_url: String,
    /// The agent to ask, as its endpoint names it.
    pub model: String,
    /// Environment variable holding the agent's key. Read from the
    /// environment or the Symbiont project's `.env`, never written here.
    pub api_key_env: String,
    /// Also send what AlwaysBot remembers (facts, journal, matching notes,
    /// location). Off: the agent gets the bot's character, the conversation
    /// so far and the question, and keeps its own memory.
    pub send_memory: bool,
    /// Where the agent may send what it is given. The cloud unless the user
    /// knows better, for example an agent with a local model and no web
    /// tools.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
}

impl Default for AgentConfig {
    fn default() -> Self {
        AgentConfig::preset(AgentPreset::default())
    }
}

impl AgentConfig {
    /// The usual settings for an agent, turned off.
    pub fn preset(preset: AgentPreset) -> Self {
        Self {
            on: false,
            preset,
            base_url: preset.base_url().to_string(),
            model: preset.model().to_string(),
            api_key_env: preset.key_env().to_string(),
            send_memory: false,
            reach: None,
        }
    }

    pub fn is_unset(&self) -> bool {
        *self == AgentConfig::default()
    }

    pub fn reach(&self) -> Reach {
        self.reach.unwrap_or(Reach::Cloud)
    }

    /// Switches to `preset`, with its usual address, model and key
    /// variable when it is another agent than before.
    pub fn choose(&mut self, preset: AgentPreset) {
        if self.preset != preset {
            let send_memory = self.send_memory;
            *self = AgentConfig::preset(preset);
            self.send_memory = send_memory;
        }
        self.on = true;
    }

    pub fn as_direct(&self, local: &DirectConfig) -> DirectConfig {
        DirectConfig {
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            api_key_env: self.api_key_env.clone(),
            temperature: local.temperature,
            reach: Some(self.reach()),
        }
    }
}

/// Where the `direct` brain sends a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectTarget {
    /// The model in `[brain.direct]`.
    Model,
    /// The user's own server, with the model in `[brain.direct]` standing in
    /// while it is away.
    MyServer,
    /// A personal agent.
    Agent(AgentPreset),
}

/// The address the `direct` brain should use for what the user typed: a
/// bare host gets `http://` and Ollama's port, and the path ends in `/v1`.
/// `192.168.1.20` becomes `http://192.168.1.20:11434/v1`;
/// `https://gpu.example.org/api` becomes `https://gpu.example.org/api/v1`.
pub fn server_base_url(address: &str) -> Result<String, ConfigError> {
    let address = address.trim().trim_end_matches('/');
    let bad = || {
        ConfigError::Invalid(format!(
            "'{address}' is not a server address; write it like 192.168.1.20, \
             gpu-box:11434 or http://gpu-box:8000/v1"
        ))
    };
    if address.is_empty() || address.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad());
    }
    let (scheme, rest) = match address.split_once("://") {
        Some((scheme @ ("http" | "https"), rest)) => (scheme, rest),
        Some(_) => return Err(bad()),
        None => ("http", address),
    };
    let (authority, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.contains('@') || path.contains(['?', '#']) {
        return Err(bad());
    }
    // A port is there when the part after the last colon is a number and
    // the colon is not inside an IPv6 address's brackets.
    let has_port = authority.rsplit_once(':').is_some_and(|(host, port)| {
        !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) && !host.ends_with(':')
    }) && (!authority.starts_with('[') || authority.contains("]:"));
    let bare_ipv6 = authority.matches(':').count() > 1 && !authority.starts_with('[');
    if bare_ipv6 {
        return Err(bad());
    }
    // Only an address with nothing but a host is taken for an Ollama with
    // its usual port; anything with a path is the user's own layout.
    let authority = if has_port || !path.is_empty() || scheme == "https" {
        authority.to_string()
    } else {
        format!("{authority}:{OLLAMA_PORT}")
    };
    let path = path.trim_end_matches('/');
    let path = if path.ends_with("/v1") {
        path.to_string()
    } else {
        format!("{path}/v1")
    };
    Ok(format!("{scheme}://{authority}{path}"))
}

/// The server's root, without `/v1`, where Ollama's own `/api/tags` is.
pub fn server_root(base_url: &str) -> &str {
    let trimmed = base_url.trim_end_matches('/');
    trimmed.strip_suffix("/v1").unwrap_or(trimmed)
}

/// A model a server has, with its size on disk when the server says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedModel {
    pub name: String,
    pub size: Option<u64>,
}

/// The model to remember for the user's server: the one asked for, else the
/// one in use when the server still has it, else the biggest the server
/// lists (a home GPU is there to run what this computer cannot), else the
/// first. `None` when the server has none.
pub fn pick_server_model(
    models: &[ListedModel],
    wanted: Option<&str>,
    current: &str,
) -> Result<Option<String>, ConfigError> {
    let has = |name: &str| models.iter().find(|m| same_model(&m.name, name));
    if let Some(wanted) = wanted.map(str::trim).filter(|w| !w.is_empty()) {
        validate_model(wanted)?;
        return match has(wanted) {
            Some(model) => Ok(Some(model.name.clone())),
            None => Err(ConfigError::Invalid(format!(
                "the server has no model {wanted}; it has: {}",
                names(models)
            ))),
        };
    }
    if let Some(model) = has(current).filter(|_| !current.trim().is_empty()) {
        return Ok(Some(model.name.clone()));
    }
    let biggest = models
        .iter()
        .filter(|m| m.size.is_some())
        .max_by_key(|m| m.size);
    Ok(biggest.or(models.first()).map(|m| m.name.clone()))
}

/// The model on this computer to stand in for the server: the configured
/// one when this computer has it, else the smallest one it has (it answers
/// quickly without a big graphics card), else none. A model Ollama only
/// passes on to its cloud does not stand in.
pub fn pick_standby_model(local: &[ListedModel], configured: &str) -> Option<String> {
    let local: Vec<&ListedModel> = local.iter().filter(|m| !is_passed_on(&m.name)).collect();
    if let Some(model) = local.iter().find(|m| same_model(&m.name, configured)) {
        return Some(model.name.clone());
    }
    let smallest = local
        .iter()
        .filter(|m| m.size.is_some())
        .min_by_key(|m| m.size);
    smallest.or(local.first()).map(|m| m.name.clone())
}

fn names(models: &[ListedModel]) -> String {
    if models.is_empty() {
        return "none".to_string();
    }
    models
        .iter()
        .map(|m| m.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether two model names mean the same model. Ollama treats a name
/// without a tag as `name:latest`.
pub fn same_model(listed: &str, wanted: &str) -> bool {
    let full = |name: &str| {
        if name.rsplit('/').next().unwrap_or(name).contains(':') {
            name.to_string()
        } else {
            format!("{name}:latest")
        }
    };
    listed == wanted || full(listed) == full(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(name: &str, size: Option<u64>) -> ListedModel {
        ListedModel {
            name: name.to_string(),
            size,
        }
    }

    #[test]
    fn addresses_become_base_urls() {
        for (typed, url) in [
            ("192.168.1.20", "http://192.168.1.20:11434/v1"),
            ("gpu-box", "http://gpu-box:11434/v1"),
            ("gpu-box:8000", "http://gpu-box:8000/v1"),
            ("http://gpu-box:11434/", "http://gpu-box:11434/v1"),
            ("http://gpu-box:8000/v1", "http://gpu-box:8000/v1"),
            (
                "https://rig.tail1234.ts.net",
                "https://rig.tail1234.ts.net/v1",
            ),
            ("http://nas.lan/llm", "http://nas.lan/llm/v1"),
            ("[fd00::12]", "http://[fd00::12]:11434/v1"),
            ("http://[fd00::12]:8080", "http://[fd00::12]:8080/v1"),
        ] {
            assert_eq!(server_base_url(typed).unwrap(), url, "{typed}");
        }
        for bad in [
            "",
            "ftp://gpu-box",
            "gpu box",
            "user:pw@gpu-box",
            "http://gpu-box/v1?x=1",
            "fd00::12",
        ] {
            assert!(server_base_url(bad).is_err(), "{bad}");
        }
        assert_eq!(
            server_root("http://gpu-box:11434/v1"),
            "http://gpu-box:11434"
        );
    }

    #[test]
    fn the_server_model_is_picked_sensibly() {
        let models = [
            listed("gemma4:e4b", Some(7)),
            listed("qwen3.8:27b", Some(20)),
            listed("llama3", None),
        ];
        let pick = |wanted, current| pick_server_model(&models, wanted, current).unwrap();
        assert_eq!(pick(Some("llama3:latest"), ""), Some("llama3".into()));
        assert_eq!(pick(None, "gemma4:e4b"), Some("gemma4:e4b".into()));
        assert_eq!(pick(None, "gone:1b"), Some("qwen3.8:27b".into()));
        assert_eq!(pick(None, ""), Some("qwen3.8:27b".into()));
        let error = pick_server_model(&models, Some("nope"), "").unwrap_err();
        assert!(error
            .to_string()
            .contains("gemma4:e4b, qwen3.8:27b, llama3"));
        assert!(pick_server_model(&models, Some("--evil"), "").is_err());
        // An OpenAI-style list has no sizes: the first.
        let plain = [listed("a", None), listed("b", None)];
        assert_eq!(
            pick_server_model(&plain, None, "").unwrap(),
            Some("a".into())
        );
        assert_eq!(pick_server_model(&[], None, "x").unwrap(), None);
    }

    #[test]
    fn the_standby_is_the_configured_or_the_smallest_local_model() {
        let local = [listed("gemma4:12b", Some(8)), listed("gemma4:e2b", Some(5))];
        assert_eq!(
            pick_standby_model(&local, "gemma4:12b"),
            Some("gemma4:12b".into())
        );
        assert_eq!(
            pick_standby_model(&local, "qwen3:32b"),
            Some("gemma4:e2b".into())
        );
        assert_eq!(pick_standby_model(&[], "gemma4:12b"), None);
        // Listed beside the others and tiny, but it runs in Ollama's cloud.
        let passed_on = listed("gpt-oss:120b-cloud", Some(384));
        let mut with_cloud = local.to_vec();
        with_cloud.push(passed_on.clone());
        assert_eq!(
            pick_standby_model(&with_cloud, "gpt-oss:120b-cloud"),
            Some("gemma4:e2b".into())
        );
        assert_eq!(pick_standby_model(&[passed_on], "gemma4:12b"), None);
    }

    #[test]
    fn presets_follow_the_agents_docs() {
        let claw = AgentConfig::preset(AgentPreset::Openclaw);
        assert_eq!(claw.base_url, "http://127.0.0.1:18789/v1");
        assert_eq!(claw.model, "openclaw/default");
        assert_eq!(claw.api_key_env, "OPENCLAW_GATEWAY_TOKEN");
        assert!(!claw.on && !claw.send_memory);
        let hermes = AgentConfig::preset(AgentPreset::Hermes);
        assert_eq!(hermes.base_url, "http://127.0.0.1:8642/v1");
        assert_eq!(hermes.model, "hermes-agent");
        assert_eq!(hermes.api_key_env, "API_SERVER_KEY");
        // On loopback, and still the cloud: the agent may send anywhere.
        assert_eq!(Reach::of_url(&hermes.base_url), Reach::ThisComputer);
        assert_eq!(hermes.reach(), Reach::Cloud);

        assert_eq!(AgentPreset::Openclaw.model_for("main"), "openclaw/main");
        assert_eq!(
            AgentPreset::Openclaw.model_for("openclaw:ops"),
            "openclaw:ops"
        );
        assert_eq!(AgentPreset::Openclaw.model_for(""), "openclaw/default");
        assert_eq!(AgentPreset::Hermes.model_for(""), "hermes-agent");
        assert_eq!(
            "Hermes-Agent".parse::<AgentPreset>().unwrap(),
            AgentPreset::Hermes
        );
        assert!("claude".parse::<AgentPreset>().is_err());
    }

    #[test]
    fn choosing_another_agent_resets_its_address_but_not_the_memory_choice() {
        let mut agent = AgentConfig {
            send_memory: true,
            ..AgentConfig::default()
        };
        agent.model = "openclaw/ops".to_string();
        agent.choose(AgentPreset::Openclaw);
        assert!(agent.on);
        assert_eq!(agent.model, "openclaw/ops", "same agent keeps its model");
        agent.choose(AgentPreset::Hermes);
        assert_eq!(agent.model, "hermes-agent");
        assert!(agent.on && agent.send_memory);
    }

    #[test]
    fn a_servers_reach_comes_from_its_address_unless_set() {
        let mut server = ServerConfig {
            base_url: "http://192.168.1.20:11434/v1".to_string(),
            ..Default::default()
        };
        assert_eq!(server.reach(), Reach::MyServer);
        server.base_url = "https://gpu.example.org/v1".to_string();
        assert_eq!(server.reach(), Reach::Cloud);
        server.reach = Some(Reach::MyServer);
        assert_eq!(
            server.as_direct(&DirectConfig::default()).reach,
            Some(Reach::MyServer)
        );
    }
}
