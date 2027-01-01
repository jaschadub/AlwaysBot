//! Finds model servers on this computer, for first-run setup.
//!
//! Only the loopback address is asked, on the ports the usual local model
//! servers listen on, so nothing leaves the machine. Each server is asked
//! for its models with one short GET; nothing is sent to a model.

use std::time::Duration;

use alwaysbot_core::config::DirectConfig;
use alwaysbot_core::reach::is_passed_on;
use alwaysbot_core::reply;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::mpsc::unbounded_channel;

use crate::{unsloth, Brain, BrainRequest, DirectBrain};

/// A local model server AlwaysBot knows how to find.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownServer {
    pub name: &'static str,
    pub port: u16,
    /// Speaks Ollama's own API too, which gives model sizes and downloads.
    pub ollama: bool,
}

/// The servers looked for, most common first. Port 8080 is shared by
/// llama.cpp's server and LocalAI. Unsloth is recognized on any of these
/// ports (its Docker image uses 8000), and 8888 is asked only for Unsloth,
/// since other programs such as Jupyter use it too.
pub const KNOWN_SERVERS: [KnownServer; 6] = [
    KnownServer {
        name: "Ollama",
        port: 11434,
        ollama: true,
    },
    KnownServer {
        name: "LM Studio",
        port: 1234,
        ollama: false,
    },
    KnownServer {
        name: "llama.cpp or LocalAI",
        port: 8080,
        ollama: false,
    },
    KnownServer {
        name: "vLLM",
        port: 8000,
        ollama: false,
    },
    KnownServer {
        name: "Jan",
        port: 1337,
        ollama: false,
    },
    KnownServer {
        name: unsloth::NAME,
        port: 8888,
        ollama: false,
    },
];

/// A model a server has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalModel {
    pub name: String,
    /// Bytes on disk, when the server says.
    pub size: Option<u64>,
}

/// A server that answered, with the chat models it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoundServer {
    pub name: String,
    /// The address the `direct` brain uses, ending in `/v1`.
    pub base_url: String,
    pub ollama: bool,
    pub models: Vec<LocalModel>,
    /// The variable holding the key the models were listed with; empty
    /// when the server wants none.
    pub key_env: String,
    /// What the user has to do before this server can answer.
    pub waiting: Option<Waiting>,
}

/// Why a server that was found cannot answer yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Waiting {
    /// It wants an access token, or refused the saved one.
    Token,
    /// It has no model loaded.
    Model,
}

/// A server and model to answer with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pick {
    pub base_url: String,
    pub model: String,
    /// As in [`FoundServer::key_env`].
    pub key_env: String,
}

/// A model worth downloading when none is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Download {
    pub model: &'static str,
    /// What it is good for, in a few words.
    pub label: &'static str,
    /// Rough download size, for the user to decide. Ollama reports the
    /// exact size once the download starts.
    pub about: &'static str,
}

/// The models setup offers to download, smallest first. Only these can be
/// downloaded from setup.
pub const DOWNLOADS: [Download; 3] = [
    Download {
        model: "gemma4:e2b",
        label: "small and quick, for any computer",
        about: "about 5 GB",
    },
    Download {
        model: alwaysbot_core::config::DEFAULT_LOCAL_MODEL,
        label: "a good everyday choice",
        about: "about 7 GB",
    },
    Download {
        model: "gemma4:12b",
        label: "smarter, best with a graphics card of 12 GB or more",
        about: "about 8 GB",
    },
];

const GIB: u64 = 1024 * 1024 * 1024;

/// The download to suggest for a computer with this much memory. The
/// quick small model when memory is short or unknown, else the everyday one,
/// which is also the model a new configuration names
/// ([`DEFAULT_LOCAL_MODEL`](alwaysbot_core::config::DEFAULT_LOCAL_MODEL)).
/// A bigger model is the user's choice, since only a graphics card makes it
/// quick enough to talk with.
pub fn recommended_download(memory: Option<u64>) -> Download {
    match memory {
        Some(bytes) if bytes >= 12 * GIB => DOWNLOADS[1],
        _ => DOWNLOADS[0],
    }
}

/// Whether `model` is one setup may download.
pub fn downloadable(model: &str) -> bool {
    DOWNLOADS.iter().any(|d| d.model == model)
}

/// Total memory from the text of `/proc/meminfo`.
pub fn parse_meminfo(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

/// This computer's memory in bytes, when it can be read.
#[cfg(not(target_os = "macos"))]
pub fn total_memory() -> Option<u64> {
    parse_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// This computer's memory in bytes, as `sysctl hw.memsize` tells it.
#[cfg(target_os = "macos")]
pub fn total_memory() -> Option<u64> {
    let output = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()?;
    String::from_utf8(output.stdout).ok()?.trim().parse().ok()
}

/// Whether a program can be found on `PATH`.
pub fn on_path(program: &str) -> bool {
    alwaysbot_core::program::found(program)
}

/// Whether a model is for chatting. Servers also list models that only turn
/// text into numbers or rank search results; those cannot answer.
pub fn is_chat_model(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    const NOT_CHAT: [&str; 6] = ["embed", "bge-", "rerank", "minilm", "whisper", "clip"];
    !NOT_CHAT.iter().any(|word| name.contains(word))
}

/// The models of an Ollama `/api/tags` answer.
pub(crate) fn ollama_models(listing: &Value) -> Option<Vec<LocalModel>> {
    let models = listing["models"].as_array()?;
    Some(
        models
            .iter()
            .filter_map(|model| {
                let name = model["name"].as_str().or(model["model"].as_str())?;
                Some(LocalModel {
                    name: name.to_string(),
                    size: model["size"].as_u64(),
                })
            })
            .collect(),
    )
}

/// The models of an OpenAI-style `/v1/models` answer.
pub(crate) fn openai_models(listing: &Value) -> Option<Vec<LocalModel>> {
    let models = listing["data"].as_array()?;
    let from_unsloth = models.iter().any(unsloth::its_own);
    Some(
        models
            .iter()
            .filter(|model| !from_unsloth || unsloth::answers_now(model))
            .filter_map(|model| model["id"].as_str())
            .map(|name| LocalModel {
                name: name.to_string(),
                size: None,
            })
            .collect(),
    )
}

/// Models in the order setup prefers them, best first.
const PREFERRED: [&str; 4] = [
    alwaysbot_core::config::DEFAULT_LOCAL_MODEL,
    "gemma4:12b",
    "gemma4:e2b",
    "gemma4",
];

/// The server and model to start with: the configured model where a server
/// has it, else a preferred one, else the first chat model of the first
/// server that has one. A model Ollama passes on to its cloud is never
/// picked unless it is the configured one: this is setup for a model at home.
pub fn pick(found: &[FoundServer], configured: &str) -> Option<Pick> {
    let with = |wanted: &dyn Fn(&str) -> bool| {
        found.iter().find_map(|server| {
            server
                .models
                .iter()
                .find(|m| wanted(&m.name))
                .map(|m| Pick {
                    base_url: server.base_url.clone(),
                    model: m.name.clone(),
                    key_env: server.key_env.clone(),
                })
        })
    };
    let same = |listed: &str| crate::direct::same_model(listed, configured);
    if let Some(pick) = with(&same) {
        return Some(pick);
    }
    for preferred in PREFERRED {
        let starts = |listed: &str| listed.starts_with(preferred) && !is_passed_on(listed);
        if let Some(pick) = with(&starts) {
            return Some(pick);
        }
    }
    with(&|listed| !is_passed_on(listed))
}

/// What first-run setup should offer, from what it found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum NextStep {
    /// A model is ready: try it.
    Use(Pick),
    /// Ollama runs but has no chat model: offer this one.
    Download {
        base_url: String,
        download: Download,
    },
    /// Unsloth runs and can answer once it has what it is waiting for.
    Unsloth {
        base_url: String,
        waiting: Waiting,
        download: Download,
    },
    /// Ollama is installed but not running.
    StartOllama { download: Download },
    /// No model server at all: point to Ollama.
    InstallOllama { download: Download },
}

/// Decides [`NextStep`]. `memory` is the computer's memory in bytes.
pub fn next_step(
    found: &[FoundServer],
    configured: &str,
    ollama_installed: bool,
    memory: Option<u64>,
) -> NextStep {
    if let Some(pick) = pick(found, configured) {
        return NextStep::Use(pick);
    }
    let download = recommended_download(memory);
    if let Some(ollama) = found.iter().find(|server| server.ollama) {
        return NextStep::Download {
            base_url: ollama.base_url.clone(),
            download,
        };
    }
    let waiting = found.iter().find_map(|s| Some((s, s.waiting?)));
    if let Some((server, waiting)) = waiting {
        return NextStep::Unsloth {
            base_url: server.base_url.clone(),
            waiting,
            download,
        };
    }
    if ollama_installed {
        NextStep::StartOllama { download }
    } else {
        NextStep::InstallOllama { download }
    }
}

/// The command that installs Ollama, from its own site.
#[cfg(not(any(target_os = "macos", windows)))]
pub const OLLAMA_INSTALL: &str = "curl -fsSL https://ollama.com/install.sh | sh";
/// On a Mac Ollama comes from Homebrew, or as an app from ollama.com.
#[cfg(target_os = "macos")]
pub const OLLAMA_INSTALL: &str = "brew install ollama";
/// On Windows from winget, which Windows 10 and 11 have, or the installer
/// on ollama.com.
#[cfg(windows)]
pub const OLLAMA_INSTALL: &str = "winget install Ollama.Ollama";

/// The terminal command that installs Ollama here, if there is one: on a
/// Mac only when Homebrew is installed. Without one, Ollama comes from
/// [`OLLAMA_DOWNLOAD_PAGE`].
pub fn ollama_install_command() -> Option<&'static str> {
    #[cfg(target_os = "macos")]
    {
        // An app started from the Dock has a short PATH; Homebrew lives in
        // one of these.
        let brew = on_path("brew")
            || ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"]
                .iter()
                .any(|path| std::path::Path::new(path).is_file());
        brew.then_some(OLLAMA_INSTALL)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Some(OLLAMA_INSTALL)
    }
}

/// How to start an Ollama that is installed but not running.
#[cfg(not(any(target_os = "macos", windows)))]
pub const OLLAMA_START: &str = "`systemctl start ollama` (or `ollama serve`)";
#[cfg(target_os = "macos")]
pub const OLLAMA_START: &str = "open the Ollama app, or run `ollama serve`";
#[cfg(windows)]
pub const OLLAMA_START: &str = "open Ollama from the Start menu, or run `ollama serve`";
/// The command alone, for the welcome window.
#[cfg(not(any(target_os = "macos", windows)))]
pub const OLLAMA_START_COMMAND: &str = "systemctl start ollama";
#[cfg(any(target_os = "macos", windows))]
pub const OLLAMA_START_COMMAND: &str = "ollama serve";

/// Ollama's download page, where the Mac app and the Windows installer are.
pub const OLLAMA_DOWNLOAD_PAGE: &str = "https://ollama.com/download";

/// Places Ollama is put by its installer, its app or Homebrew, for when
/// they are not on `PATH` (an app started from the Dock or the desktop
/// gets a short `PATH`).
fn ollama_programs() -> Vec<std::path::PathBuf> {
    let mut places: Vec<std::path::PathBuf> = [
        "/usr/local/bin/ollama",
        "/usr/bin/ollama",
        "/opt/homebrew/bin/ollama",
        "/Applications/Ollama.app/Contents/Resources/ollama",
    ]
    .iter()
    .map(std::path::PathBuf::from)
    .collect();
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        places.push(home.join(".local/bin/ollama"));
        places.push(home.join("Applications/Ollama.app/Contents/Resources/ollama"));
    }
    // Where Ollama's Windows installer puts it for one user.
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        places.push(std::path::PathBuf::from(local).join(r"Programs\Ollama\ollama.exe"));
    }
    places
}

/// The Ollama app on a Mac, when it is installed.
fn ollama_app() -> Option<std::path::PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let mut apps = vec![std::path::PathBuf::from("/Applications/Ollama.app")];
    if let Some(home) = std::env::var_os("HOME") {
        apps.push(std::path::PathBuf::from(home).join("Applications/Ollama.app"));
    }
    apps.into_iter().find(|app| app.is_dir())
}

/// The `ollama` program, from `PATH` or the usual places.
fn ollama_program() -> Option<std::path::PathBuf> {
    if let Some(found) = alwaysbot_core::program::find("ollama") {
        return Some(found);
    }
    ollama_programs().into_iter().find(|p| p.is_file())
}

/// Whether Ollama is installed, on `PATH` or not.
pub fn ollama_installed() -> bool {
    ollama_app().is_some() || ollama_program().is_some()
}

/// Starts an installed Ollama in the background: the app on a Mac, else
/// `ollama serve`. It keeps running after AlwaysBot quits.
pub fn start_ollama() -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut command = if let Some(app) = ollama_app() {
        let mut open = Command::new("/usr/bin/open");
        open.arg("-g").arg(app);
        open
    } else {
        let program = ollama_program().ok_or("Ollama is not installed yet")?;
        let mut serve = Command::new(program);
        serve.arg("serve");
        // No console window for the server on Windows.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            serve.creation_flags(CREATE_NO_WINDOW);
        }
        serve
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| format!("could not start Ollama: {e}"))
}

fn client(timeout: Duration) -> reqwest::Client {
    // A proxy would send a question meant for this computer elsewhere.
    reqwest::Client::builder()
        .no_proxy()
        .timeout(timeout)
        .build()
        .unwrap_or_default()
}

async fn get_json(client: &reqwest::Client, url: &str) -> Option<Value> {
    let response = client.get(url).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json().await.ok()
}

/// Asks one server at `origin` (such as `http://127.0.0.1:11434`).
pub async fn probe(origin: &str, server: KnownServer) -> Option<FoundServer> {
    let client = client(Duration::from_millis(1500));
    if !server.ollama {
        // Unsloth takes up to a second to say what it is while it starts.
        let asked = unsloth::is_unsloth(&client, origin);
        let asked = tokio::time::timeout(Duration::from_millis(2500), asked).await;
        if matches!(asked, Ok(Ok(true))) {
            return unsloth::look(&client, origin, unsloth::saved_token().as_deref()).await;
        }
        if server.name == unsloth::NAME {
            return None;
        }
    }
    let models = if server.ollama {
        match get_json(&client, &format!("{origin}/api/tags")).await {
            Some(listing) => ollama_models(&listing),
            None => None,
        }
    } else {
        None
    };
    let models = match models {
        Some(models) => models,
        None => openai_models(&get_json(&client, &format!("{origin}/v1/models")).await?)?,
    };
    Some(FoundServer {
        name: server.name.to_string(),
        base_url: format!("{origin}/v1"),
        ollama: server.ollama,
        models: models
            .into_iter()
            .filter(|m| is_chat_model(&m.name))
            .collect(),
        key_env: String::new(),
        waiting: None,
    })
}

/// Looks for every known server on this computer at once. Takes a few
/// seconds at most.
pub async fn scan() -> Vec<FoundServer> {
    let probes = KNOWN_SERVERS.iter().map(|server| async move {
        probe(&format!("http://127.0.0.1:{}", server.port), *server).await
    });
    futures_util::future::join_all(probes)
        .await
        .into_iter()
        .flatten()
        .collect()
}

/// How a download is going.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub status: String,
    pub completed: Option<u64>,
    pub total: Option<u64>,
}

/// Reads one line of Ollama's download progress. An `error` line is the
/// download failing.
fn progress_line(line: &str) -> Option<Result<Progress, String>> {
    let event: Value = serde_json::from_str(line.trim()).ok()?;
    if let Some(error) = event["error"].as_str() {
        return Some(Err(error.to_string()));
    }
    Some(Ok(Progress {
        status: event["status"].as_str().unwrap_or_default().to_string(),
        completed: event["completed"].as_u64(),
        total: event["total"].as_u64(),
    }))
}

/// Has the Ollama at `base_url` (ending in `/v1`) download `model`,
/// reporting each step. Only models in [`DOWNLOADS`] are accepted.
pub async fn pull(
    base_url: &str,
    model: &str,
    mut report: impl FnMut(Progress),
) -> Result<(), String> {
    use futures_util::StreamExt;

    if !downloadable(model) {
        return Err(format!("{model} is not one of the models setup offers"));
    }
    let origin = base_url.trim_end_matches('/').trim_end_matches("/v1");
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap_or_default()
        .post(format!("{origin}/api/pull"))
        .json(&serde_json::json!({ "model": model, "stream": true }))
        .send()
        .await
        .map_err(|e| format!("Ollama did not answer: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Ollama answered {}", response.status()));
    }
    let mut buffer: Vec<u8> = Vec::new();
    let mut bytes = response.bytes_stream();
    let mut finished = false;
    let mut handle = |line: &[u8], finished: &mut bool| -> Result<(), String> {
        if let Some(event) = progress_line(&String::from_utf8_lossy(line)) {
            let event = event?;
            *finished |= event.status == "success";
            report(event);
        }
        Ok(())
    };
    while let Some(chunk) = bytes.next().await {
        let chunk = chunk.map_err(|e| format!("the download stopped: {e}"))?;
        buffer.extend_from_slice(&chunk);
        while let Some(newline) = buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=newline).collect();
            handle(&line, &mut finished)?;
        }
    }
    handle(&buffer, &mut finished)?;
    if finished {
        Ok(())
    } else {
        Err("the download stopped before it was complete".to_string())
    }
}

/// Asks the model for a short hello, to show that it answers. Returns the
/// reply without its tags. The first answer of a model can take a while,
/// since the server loads it first.
pub async fn say_hello(config: &DirectConfig, name: &str) -> Result<String, String> {
    let brain = DirectBrain::new(config, Duration::from_secs(180));
    let request = BrainRequest {
        system: format!(
            "You are {name}, a small, friendly desktop companion. Answer in one short \
             sentence, in plain words."
        ),
        history: Vec::new(),
        user: "Say hello and tell me your name.".to_string(),
        question_only: None,
        self_report: false,
        ..Default::default()
    };
    let (sink, _drain) = unbounded_channel();
    let text = brain
        .reply(&request, &sink)
        .await
        .map_err(|e| e.to_string())?;
    let spoken = reply::spoken_text(&reply::parse_all(&text));
    Ok(if spoken.is_empty() { text } else { spoken })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn server(base_url: &str, models: &[&str]) -> FoundServer {
        FoundServer {
            name: "test".to_string(),
            base_url: base_url.to_string(),
            ollama: false,
            models: models
                .iter()
                .map(|name| LocalModel {
                    name: name.to_string(),
                    size: None,
                })
                .collect(),
            key_env: String::new(),
            waiting: None,
        }
    }

    #[test]
    fn the_configured_model_wins() {
        let found = [
            server("http://a/v1", &["gemma4:e4b"]),
            server("http://b/v1", &["llama3.2"]),
        ];
        let pick = pick(&found, "llama3.2").unwrap();
        assert_eq!(pick.base_url, "http://b/v1");
        assert_eq!(pick.model, "llama3.2");
    }

    #[test]
    fn a_preferred_model_comes_next_then_any() {
        let found = [server(
            "http://a/v1",
            &["qwen3:8b", "gemma4:12b", "gemma4:e4b"],
        )];
        assert_eq!(pick(&found, "missing").unwrap().model, "gemma4:e4b");
        let found = [server("http://a/v1", &["qwen3:8b", "gemma4:12b"])];
        assert_eq!(pick(&found, "missing").unwrap().model, "gemma4:12b");
        let found = [
            server("http://a/v1", &[]),
            server("http://b/v1", &["qwen3:8b"]),
        ];
        let any = pick(&found, "missing").unwrap();
        assert_eq!(
            (any.base_url.as_str(), any.model.as_str()),
            ("http://b/v1", "qwen3:8b")
        );
        assert_eq!(pick(&[server("http://a/v1", &[])], "x"), None);
        assert_eq!(pick(&[], "x"), None);
        // A model Ollama runs in its cloud is not a model on this computer.
        let mixed = [server("http://a/v1", &["gemma4:31b-cloud", "llama3.2:3b"])];
        assert_eq!(pick(&mixed, "x").unwrap().model, "llama3.2:3b");
        assert_eq!(pick(&[server("http://a/v1", &["glm-5:cloud"])], "x"), None);
        assert_eq!(
            pick(&mixed, "gemma4:31b-cloud").unwrap().model,
            "gemma4:31b-cloud"
        );
    }

    #[test]
    fn a_name_without_a_tag_matches_latest() {
        let found = [server("http://a/v1", &["mistral:latest"])];
        assert_eq!(pick(&found, "mistral").unwrap().model, "mistral:latest");
    }

    #[test]
    fn models_that_cannot_chat_are_left_out() {
        assert!(is_chat_model("gemma4:e4b"));
        assert!(is_chat_model("llama3.2:3b"));
        assert!(!is_chat_model("nomic-embed-text:latest"));
        assert!(!is_chat_model("bge-m3"));
        assert!(!is_chat_model("BAAI/bge-reranker"));
    }

    #[test]
    fn memory_decides_the_suggested_download() {
        assert_eq!(recommended_download(None).model, "gemma4:e2b");
        assert_eq!(recommended_download(Some(8 * GIB)).model, "gemma4:e2b");
        assert_eq!(recommended_download(Some(16 * GIB)).model, "gemma4:e4b");
        assert_eq!(recommended_download(Some(64 * GIB)).model, "gemma4:e4b");
        // A new configuration names the model recommended for most computers.
        assert_eq!(
            recommended_download(Some(16 * GIB)).model,
            DirectConfig::default().model
        );
        assert_eq!(PREFERRED[0], DirectConfig::default().model);
        assert!(downloadable("gemma4:12b"));
        assert!(!downloadable("anything:else"));
    }

    #[test]
    fn the_next_step_follows_what_was_found() {
        let ready = [server("http://a/v1", &["gemma4:e4b"])];
        assert!(matches!(
            next_step(&ready, "x", true, None),
            NextStep::Use(_)
        ));

        let mut empty_ollama = server("http://127.0.0.1:11434/v1", &[]);
        empty_ollama.ollama = true;
        let empty = [server("http://b/v1", &[]), empty_ollama];
        assert_eq!(
            next_step(&empty, "x", true, Some(16 * GIB)),
            NextStep::Download {
                base_url: "http://127.0.0.1:11434/v1".to_string(),
                download: DOWNLOADS[1],
            }
        );
        assert_eq!(
            next_step(&[], "x", true, None),
            NextStep::StartOllama {
                download: DOWNLOADS[0]
            }
        );
        assert_eq!(
            next_step(&[server("http://b/v1", &[])], "x", false, None),
            NextStep::InstallOllama {
                download: DOWNLOADS[0]
            }
        );
    }

    #[test]
    fn meminfo_is_read() {
        let text = "MemTotal:       16303428 kB\nMemFree:  100 kB\n";
        assert_eq!(parse_meminfo(text), Some(16303428 * 1024));
        assert_eq!(parse_meminfo("nothing"), None);
    }

    #[test]
    fn progress_lines_are_read() {
        let line = r#"{"status":"pulling abc","digest":"sha256:abc","total":100,"completed":40}"#;
        assert_eq!(
            progress_line(line),
            Some(Ok(Progress {
                status: "pulling abc".to_string(),
                completed: Some(40),
                total: Some(100),
            }))
        );
        assert_eq!(
            progress_line(r#"{"error":"pull model manifest: file does not exist"}"#),
            Some(Err("pull model manifest: file does not exist".to_string()))
        );
        assert_eq!(progress_line(""), None);
    }

    #[tokio::test]
    async fn ollama_is_found_with_sizes() {
        let mock = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/tags"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "models": [
                    {"name": "gemma4:e4b", "size": 7_000_000_000u64},
                    {"name": "nomic-embed-text:latest", "size": 270_000_000u64}
                ]
            })))
            .mount(&mock)
            .await;
        let found = probe(&mock.uri(), KNOWN_SERVERS[0]).await.unwrap();
        assert_eq!(found.base_url, format!("{}/v1", mock.uri()));
        assert!(found.ollama);
        assert_eq!(
            found.models,
            vec![LocalModel {
                name: "gemma4:e4b".to_string(),
                size: Some(7_000_000_000),
            }]
        );
    }

    #[tokio::test]
    async fn other_servers_are_found_by_their_model_list() {
        let mock = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "object": "list",
                "data": [{"id": "qwen3-8b"}]
            })))
            .mount(&mock)
            .await;
        let found = probe(&mock.uri(), KNOWN_SERVERS[1]).await.unwrap();
        assert_eq!(found.name, "LM Studio");
        assert_eq!(found.models[0].name, "qwen3-8b");
    }

    #[tokio::test]
    async fn unsloth_is_told_apart_by_its_health_page() {
        let token = json!([]);
        let mock = unsloth::tests::stand_in("t", token).await;
        // On its own port and on vLLM's, which its Docker image uses.
        for server in [KNOWN_SERVERS[3], KNOWN_SERVERS[5]] {
            let found = probe(&mock.uri(), server).await.unwrap();
            assert_eq!(found.name, "Unsloth");
            assert_eq!(found.waiting, Some(Waiting::Token));
        }
        // Another program on Unsloth's port is left alone.
        let other = MockServer::start().await;
        Mock::given(path("/v1/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [{"id": "x"}]})))
            .mount(&other)
            .await;
        assert_eq!(probe(&other.uri(), KNOWN_SERVERS[5]).await, None);
    }

    #[test]
    fn a_waiting_unsloth_comes_before_installing_ollama() {
        let mut waiting = server("http://u/v1", &[]);
        waiting.waiting = Some(Waiting::Token);
        assert_eq!(
            next_step(&[waiting.clone()], "x", true, None),
            NextStep::Unsloth {
                base_url: "http://u/v1".to_string(),
                waiting: Waiting::Token,
                download: DOWNLOADS[0],
            }
        );
        let found = [waiting, server("http://a/v1", &["qwen3:8b"])];
        assert!(matches!(
            next_step(&found, "x", true, None),
            NextStep::Use(_)
        ));
    }

    #[tokio::test]
    async fn something_else_on_the_port_is_not_a_model_server() {
        let mock = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>hello</html>"))
            .mount(&mock)
            .await;
        assert_eq!(probe(&mock.uri(), KNOWN_SERVERS[2]).await, None);
        // Nothing listening at all.
        assert_eq!(probe("http://127.0.0.1:9", KNOWN_SERVERS[0]).await, None);
    }

    #[tokio::test]
    async fn a_download_reports_progress_until_success() {
        let mock = MockServer::start().await;
        let body = [
            r#"{"status":"pulling manifest"}"#,
            r#"{"status":"pulling abc","total":100,"completed":50}"#,
            r#"{"status":"pulling abc","total":100,"completed":100}"#,
            r#"{"status":"success"}"#,
        ]
        .join("\n");
        Mock::given(method("POST"))
            .and(path("/api/pull"))
            .and(body_partial_json(json!({"model": "gemma4:e4b"})))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&mock)
            .await;
        let mut seen = Vec::new();
        pull(&format!("{}/v1", mock.uri()), "gemma4:e4b", |p| {
            seen.push(p)
        })
        .await
        .unwrap();
        assert_eq!(seen.len(), 4);
        assert_eq!(seen[1].completed, Some(50));
    }

    #[tokio::test]
    async fn a_failed_or_unfinished_download_is_an_error() {
        let mock = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/pull"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "{\"status\":\"pulling manifest\"}\n{\"error\":\"no space left\"}\n",
            ))
            .mount(&mock)
            .await;
        let error = pull(&format!("{}/v1", mock.uri()), "gemma4:e2b", |_| {})
            .await
            .unwrap_err();
        assert_eq!(error, "no space left");
        // Only the offered models may be downloaded.
        let refused = pull(&format!("{}/v1", mock.uri()), "evil", |_| {}).await;
        assert!(refused.unwrap_err().contains("not one of"));
    }

    #[tokio::test]
    async fn hello_comes_back_without_tags() {
        let mock = MockServer::start().await;
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"[happy] Hi, I am Pixel!\"}}]}\n\ndata: [DONE]\n\n";
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&mock)
            .await;
        let config = DirectConfig {
            base_url: format!("{}/v1", mock.uri()),
            model: "m".to_string(),
            ..DirectConfig::default()
        };
        assert_eq!(
            say_hello(&config, "Pixel").await.unwrap(),
            "Hi, I am Pixel!"
        );
    }
}
