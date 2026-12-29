//! Getting the Symbiont runtime ready and starting it.
//!
//! The runtime's tokens and model live in the project's `.env`, which
//! `symbi up` reads by itself and AlwaysBot reads when its own environment
//! does not set them, so nothing has to be exported or typed twice.

use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

use alwaysbot_core::config::{Config, SymbiontConfig};
use alwaysbot_core::reach::Reach;
use alwaysbot_core::symbiont_env::{self, RuntimeModel};
use alwaysbot_core::symbiont_setup::Readiness;
use anyhow::{bail, Context, Result};
use serde_json::Value;

/// The ports `symbi up` listens on unless told otherwise.
pub const DEFAULT_API_PORT: u16 = 8080;
pub const DEFAULT_HTTP_PORT: u16 = 8081;

/// The value `OPENAI_API_KEY` gets for a local server that wants none.
const NO_KEY: &str = "local";

/// The port in an address, or the scheme's default.
pub fn port_of(url: &str) -> Option<u16> {
    url::Url::parse(url).ok()?.port_or_known_default()
}

/// How `symbi up` is handed the token for its HTTP input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenArg {
    /// `env:NAME`: symbi reads the token from its environment (or the
    /// project's `.env`), so it never shows in the process list. Needs a
    /// symbi newer than 3.0.0.
    Env,
    /// The token itself. symbi 3.0.0 takes `--http.token` literally, so
    /// `env:NAME` would become the token and every message would be
    /// refused. The value shows in the process list while symbi runs.
    Value(String),
}

/// The first symbi release that reads `--http.token env:NAME`. 3.0.0 does
/// not, whatever its help text says.
const ENV_TOKEN_SINCE: (u64, u64, u64) = (3, 0, 1);

/// The version in `symbi --version` output, such as "symbi 3.0.0".
pub fn parse_symbi_version(output: &str) -> Option<(u64, u64, u64)> {
    output.split_whitespace().find_map(|word| {
        let word = word.trim_start_matches('v');
        let core = word.split(['-', '+']).next()?;
        let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
        let version = (
            parts.next()??,
            parts.next()??,
            parts.next().flatten().unwrap_or(0),
        );
        Some(version)
    })
}

/// The installed symbi's version, if it says.
pub fn symbi_version() -> Option<(u64, u64, u64)> {
    let output = std::process::Command::new("symbi")
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    parse_symbi_version(&String::from_utf8_lossy(&output.stdout))
}

/// Whether a symbi of this version reads `env:NAME` for its token. An
/// unknown version is handed the value, which every version accepts.
pub fn reads_env_token(version: Option<(u64, u64, u64)>) -> bool {
    version.is_some_and(|v| v >= ENV_TOKEN_SINCE)
}

/// How to hand the token to the installed symbi: by name where it can read
/// one, otherwise the value from the environment or the project's `.env`.
/// Falls back to the name when no value is found, so symbi's own error
/// shows rather than a made-up token.
pub fn token_arg(
    dir: &Path,
    config: &SymbiontConfig,
    version: Option<(u64, u64, u64)>,
) -> TokenArg {
    if reads_env_token(version) {
        return TokenArg::Env;
    }
    match symbiont_env::lookup_in(dir, &config.token_env, &config.token_env) {
        Some(value) => TokenArg::Value(value),
        None => TokenArg::Env,
    }
}

/// The first symbi release whose `symbi up` takes `--api-keys-file` and
/// that has `symbi api-key create`.
const KEY_FILE_SINCE: (u64, u64, u64) = (3, 0, 1);

/// Refuses a symbi older than 3.0.1: it shows the bot's token in the
/// process list, where any account on the computer can read it. A symbi
/// whose version cannot be told is let through; its own errors show.
pub fn supported_symbi(version: Option<(u64, u64, u64)>) -> Result<()> {
    match version {
        Some((major, minor, patch)) if !uses_key_file(version) => bail!(
            "symbi {major}.{minor}.{patch} is too old: AlwaysBot needs symbi 3.0.1 or newer, \
             which keeps the bot's token out of the process list and checks AlwaysBot's own \
             API key. Update it from https://github.com/ThirdKeyAI/symbiont/releases or \
             with `cargo install symbi`"
        ),
        _ => Ok(()),
    }
}

/// The runtime API's key store in the Symbiont project, owner-only.
pub const KEY_FILE: &str = ".symbiont/api-keys.json";

/// Whether a symbi of this version checks the runtime API's requests
/// against a key store instead of the old single token.
pub fn uses_key_file(version: Option<(u64, u64, u64)>) -> bool {
    version.is_some_and(|v| v >= KEY_FILE_SINCE)
}

/// The ids of the keys in a key store file; none when there is no file or
/// it cannot be read.
fn key_ids(path: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(Value::Array(records)) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    records
        .iter()
        .filter(|record| record["revoked"].as_bool() != Some(true))
        .filter_map(|record| record["key_id"].as_str().map(str::to_string))
        .collect()
}

/// The key id in a `keyid.secret` key, as `symbi api-key create` makes
/// them; `None` for an old plain token.
fn key_id_of(token: &str) -> Option<&str> {
    let (id, secret) = token.split_once('.')?;
    let id_ok = !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    (id_ok && !secret.is_empty()).then_some(id)
}

/// A key id for AlwaysBot that the store does not have yet.
fn free_key_id(taken: &[String]) -> String {
    std::iter::once("alwaysbot".to_string())
        .chain((2..).map(|n| format!("alwaysbot-{n}")))
        .find(|id| !taken.contains(id))
        .expect("an endless list has a free id")
}

/// With a symbi that has a key store (3.0.1 and newer), makes sure the
/// runtime API token in the project's `.env` is a key in that store,
/// creating one with `symbi api-key create` when it is not. The token's
/// name stays the same, so AlwaysBot finds it where it always did, and an
/// older symbi still accepts it as its plain token. Returns a line to show
/// when a key was made.
pub fn ensure_api_key(dir: &Path, version: Option<(u64, u64, u64)>) -> Result<Option<String>> {
    if !uses_key_file(version) {
        return Ok(None);
    }
    let path = dir.join(KEY_FILE);
    let ids = key_ids(&path);
    let current = symbiont_env::read(&symbiont_env::env_file(dir)).remove(symbiont_env::API_TOKEN);
    if current
        .as_deref()
        .and_then(key_id_of)
        .is_some_and(|id| ids.iter().any(|known| known == id))
    {
        return Ok(None);
    }
    let id = free_key_id(&ids);
    let output = std::process::Command::new("symbi")
        .args(["api-key", "create", &id, "--file"])
        .arg(&path)
        .args(["--description", "AlwaysBot"])
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .output()
        .context("could not run `symbi api-key create`")?;
    let key = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !output.status.success() || key_id_of(&key) != Some(id.as_str()) {
        bail!(
            "`symbi api-key create` did not make a key: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    symbiont_env::set(dir, symbiont_env::API_TOKEN, &key)
        .with_context(|| format!("could not write {}", symbiont_env::env_file(dir).display()))?;
    Ok(Some(format!(
        "created an API key for AlwaysBot in {KEY_FILE}; the runtime checks it instead of \
         the old shared token (kept in .env as {})",
        symbiont_env::API_TOKEN
    )))
}

/// The arguments for `symbi up`, with the ports AlwaysBot is set to use.
pub fn up_args(config: &SymbiontConfig, token: &TokenArg) -> Vec<String> {
    let token = match token {
        TokenArg::Env => format!("env:{}", config.token_env),
        TokenArg::Value(value) => value.clone(),
    };
    let mut args = vec!["up".to_string(), "--http.token".to_string(), token];
    if let Some(port) = port_of(&config.api_url).filter(|p| *p != DEFAULT_API_PORT) {
        args.extend(["--port".to_string(), port.to_string()]);
    }
    if let Some(port) = port_of(&config.url).filter(|p| *p != DEFAULT_HTTP_PORT) {
        args.extend(["--http-port".to_string(), port.to_string()]);
    }
    args
}

/// [`up_args`] as shown to the user: a token value is never printed.
pub fn shown_args(config: &SymbiontConfig, token: &TokenArg) -> String {
    let mut args = up_args(config, token);
    if matches!(token, TokenArg::Value(_)) {
        args[2] = format!("<{} from .env>", config.token_env);
    }
    args.join(" ")
}

/// What was done to get the project ready, one line each.
#[derive(Debug, Default)]
pub struct Prepared {
    pub lines: Vec<String>,
    /// The model the runtime will answer with, if it has one.
    pub model: Option<RuntimeModel>,
}

/// Makes the project in `dir` ready for `symbi up`: the folder Symbiont keeps
/// its private state in is made private, the two tokens are created once in
/// `.env`, and a runtime without a model is given the local model the
/// `direct` brain uses.
pub fn prepare(dir: &Path, config: &Config) -> Result<Prepared> {
    let mut prepared = Prepared::default();
    if make_private(&dir.join(".symbiont"))? {
        prepared
            .lines
            .push("made .symbiont/ private, as Symbiont's scheduler needs".to_string());
    }

    if crate::search::refresh_description(dir)? {
        prepared
            .lines
            .push("updated when the search tool is used (tools/search.clad.toml)".to_string());
    }

    let symbiont = &config.brain.symbiont;
    let mut entries = vec![
        (symbiont_env::API_TOKEN, secret()?),
        (symbiont.token_env.as_str(), secret()?),
    ];
    let model_entries = match symbiont_env::runtime_model(dir) {
        Some(_) => Vec::new(),
        None => local_model_entries(config),
    };
    entries.extend(model_entries.iter().map(|(k, v)| (*k, v.clone())));
    let model_base = symbiont_env::runtime_model(dir)
        .map(|model| model.base_url)
        .or_else(|| {
            model_entries
                .iter()
                .find(|(k, _)| *k == "OPENAI_BASE_URL")
                .map(|(_, v)| v.clone())
        });
    let embedding = embedding_entries(dir, model_base.as_deref());
    entries.extend(embedding.iter().map(|(k, v)| (*k, v.clone())));
    let added = symbiont_env::add_missing(dir, &entries)
        .with_context(|| format!("could not write {}", symbiont_env::env_file(dir).display()))?;
    let tokens: Vec<_> = added
        .iter()
        .filter(|key| *key == symbiont_env::API_TOKEN || **key == symbiont.token_env)
        .cloned()
        .collect();
    if !tokens.is_empty() {
        prepared.lines.push(format!(
            "created the runtime's tokens in .env ({})",
            tokens.join(", ")
        ));
    }
    if added.iter().any(|key| key == "EMBEDDING_API_BASE_URL") {
        prepared.lines.push(
            "kept Symbiont's embeddings on this computer too (it would otherwise send them \
             to OpenAI's service)"
                .to_string(),
        );
    }
    prepared.model = symbiont_env::runtime_model(dir);
    if added.iter().any(|key| key == "CHAT_MODEL") {
        if let Some(model) = &prepared.model {
            prepared.lines.push(format!(
                "gave the runtime your local model in .env: {} at {}",
                model.model, model.base_url
            ));
        }
    }
    Ok(prepared)
}

/// Settings that point `symbi up` at the `direct` brain's model, when that
/// model runs on this computer and needs no key.
fn local_model_entries(config: &Config) -> Vec<(&'static str, String)> {
    let direct = &config.brain.direct;
    if direct.model.trim().is_empty()
        || !direct.api_key_env.is_empty()
        || Reach::of_model(&direct.base_url, &direct.model) != Reach::ThisComputer
    {
        return Vec::new();
    }
    vec![
        ("OPENAI_API_KEY", NO_KEY.to_string()),
        (
            "OPENAI_BASE_URL",
            direct.base_url.trim_end_matches('/').to_string(),
        ),
        ("CHAT_MODEL", direct.model.clone()),
    ]
}

/// Settings that keep Symbiont's embeddings on the model's own server when
/// that server is on this computer and the embeddings would otherwise go to
/// a cloud service.
fn embedding_entries(dir: &Path, model_base: Option<&str>) -> Vec<(&'static str, String)> {
    let Some(base) = model_base.filter(|b| Reach::of_url(b) == Reach::ThisComputer) else {
        return Vec::new();
    };
    let has_key_without_place = symbiont_env::embedding_url(dir)
        .is_some_and(|url| Reach::of_url(&url) != Reach::ThisComputer);
    // With no model settings written yet the file has no key, but the ones
    // about to be written bring OPENAI_API_KEY with them.
    let model_written_now = symbiont_env::runtime_model(dir).is_none();
    if !has_key_without_place && !model_written_now {
        return Vec::new();
    }
    vec![
        ("EMBEDDING_PROVIDER", "ollama".to_string()),
        ("EMBEDDING_API_BASE_URL", symbiont_env::server_root(base)),
    ]
}

/// Sets a folder to owner-only. Returns whether it changed anything.
#[cfg(unix)]
fn make_private(path: &Path) -> Result<bool> {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = fs::metadata(path) else {
        return Ok(false);
    };
    if !meta.is_dir() || meta.permissions().mode() & 0o077 == 0 {
        return Ok(false);
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .with_context(|| format!("could not make {} private", path.display()))?;
    Ok(true)
}

#[cfg(not(unix))]
fn make_private(_path: &Path) -> Result<bool> {
    Ok(false)
}

/// Whether a folder can be read by others, which Symbiont refuses for its
/// private state.
#[cfg(unix)]
pub fn is_open_to_others(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_dir() && m.permissions().mode() & 0o077 != 0)
}

#[cfg(not(unix))]
pub fn is_open_to_others(_path: &Path) -> bool {
    false
}

/// 24 random bytes as hex, like `openssl rand -hex 24`.
pub(crate) fn secret() -> Result<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes)
        .map_err(|e| anyhow::anyhow!("could not read random bytes for a token: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// What holds a port on this computer, as far as can be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortUse {
    Free,
    /// A Symbiont runtime API answers there.
    Symbiont,
    /// Something else listens there.
    Other,
}

/// Looks at the port in `url`: free, a Symbiont runtime, or something else.
/// Asks only the loopback address, without a proxy.
pub async fn port_use(url: &str) -> PortUse {
    let Some(port) = port_of(url) else {
        return PortUse::Free;
    };
    if TcpListener::bind(("127.0.0.1", port)).is_ok() {
        return PortUse::Free;
    }
    if is_symbiont(port).await {
        PortUse::Symbiont
    } else {
        PortUse::Other
    }
}

/// Whether the HTTP input at `url` accepts `token`: one request with an
/// empty body, which symbi turns down as a bad request once the token
/// passed, and as unauthorized when it did not. Nothing runs for it.
/// `None` when nothing answered.
pub async fn token_accepted(url: &str, token: Option<&str>) -> Option<bool> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .ok()?;
    let mut request = client
        .post(url)
        .header("Content-Type", "application/json")
        .body("");
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let status = request.send().await.ok()?.status();
    Some(status != reqwest::StatusCode::UNAUTHORIZED && status != reqwest::StatusCode::FORBIDDEN)
}

/// Whether a Symbiont runtime API answers its health check on `port`.
async fn is_symbiont(port: u16) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
    else {
        return false;
    };
    let Ok(response) = client
        .get(format!("http://127.0.0.1:{port}/api/v1/health"))
        .send()
        .await
    else {
        return false;
    };
    response
        .json::<Value>()
        .await
        .is_ok_and(|body| body.get("uptime_seconds").is_some() && body.get("version").is_some())
}

/// How to move the runtime off a busy port, for a message.
pub fn move_hint(setting: &str, port: u16) -> String {
    let example = port_after(port);
    format!(
        "see what holds it with `ss -ltnp 'sport = :{port}'`; to use another port, set \
         `{setting} = \"http://127.0.0.1:{example}\"` under [brain.symbiont] in \
         AlwaysBot's config.toml, and `alwaysbot symbiont up` passes it on"
    )
}

fn port_after(port: u16) -> u16 {
    match port {
        DEFAULT_API_PORT => 8090,
        DEFAULT_HTTP_PORT => 8091,
        other => other.saturating_add(10),
    }
}

/// Starts `symbi up` in the project, in place of this program, with the
/// ports and tokens AlwaysBot uses. Refuses to start when a port is taken.
pub async fn up(dir: &Path, config: &Config) -> Result<()> {
    if !dir.join("symbiont.toml").exists() {
        bail!(
            "{}",
            Readiness::here().no_project("`symbi up` runs in the Symbiont project")
        );
    }
    let version = symbi_version();
    supported_symbi(version)?;
    let prepared = prepare(dir, config)?;
    for line in &prepared.lines {
        println!("  {line}");
    }
    let symbiont = &config.brain.symbiont;
    for (which, url) in [("api_url", &symbiont.api_url), ("url", &symbiont.url)] {
        let port = port_of(url).unwrap_or_default();
        match port_use(url).await {
            PortUse::Free => {}
            PortUse::Symbiont => bail!(
                "a Symbiont runtime is already running on port {port}; stop it first \
                 (or keep using it if it is this one)"
            ),
            PortUse::Other => bail!(
                "another program uses port {port}, which `symbi up` needs; {}",
                move_hint(which, port)
            ),
        }
    }
    match &prepared.model {
        Some(model) => println!(
            "Symbiont will answer with {} at {}.",
            if model.model.is_empty() {
                "its default model"
            } else {
                &model.model
            },
            model.base_url
        ),
        None => println!(
            "Note: Symbiont has no model yet, so it cannot answer. Add one to {} \
             (see https://docs.alwaysbot.org/brains/#symbiont).",
            symbiont_env::env_file(dir).display()
        ),
    }

    if config.search.needs_helper() {
        start_lookup_helper(config.search.helper_port);
    }
    if let Some(line) = ensure_api_key(dir, version)? {
        println!("  {line}");
    }
    let key_file = uses_key_file(version) && dir.join(KEY_FILE).exists();
    let token = token_arg(dir, symbiont, version);
    if matches!(token, TokenArg::Value(_)) {
        println!(
            "  this symbi (3.0.0 or older) reads its token only as a value, so the token \
             shows in the process list while it runs; symbi 3.0.1 reads it from .env and \
             checks AlwaysBot's own API key: `cargo install symbi` updates it"
        );
    }
    let (args, shown) = start_args(symbiont, &token, key_file);
    if key_file && std::env::var(&symbiont.api_token_env).is_ok_and(|t| !t.is_empty()) {
        println!(
            "  {} is set in your environment; with the key store it must hold \
             AlwaysBot's key ({} in .env), or the bot cannot ask before tools run",
            symbiont.api_token_env,
            symbiont_env::API_TOKEN
        );
    }
    println!("Starting `symbi {shown}` in {}", dir.display());
    let mut command = std::process::Command::new("symbi");
    command.args(&args).current_dir(dir);
    let file_level = symbiont_env::read(&symbiont_env::env_file(dir)).remove("RUST_LOG");
    if let Some(filter) = quiet_log_filter(std::env::var("RUST_LOG").ok(), file_level) {
        command.env("RUST_LOG", filter);
    }
    // A token exported for AlwaysBot is the one symbi must use too.
    if let Some(token) = std::env::var(&symbiont.api_token_env)
        .ok()
        .filter(|t| !t.is_empty())
    {
        if std::env::var(symbiont_env::API_TOKEN).is_err() {
            command.env(symbiont_env::API_TOKEN, token);
        }
    }
    run_in_place(command)
}

/// The log filter for `symbi up`. With its key store, symbi 3.0.1 logs a
/// line for every request it lets in ("Authenticated via API key store"),
/// and AlwaysBot asks for waiting tool calls every two seconds, so that one
/// module logs warnings and errors only: refused keys and rate limits still
/// show. `None` when the user set `RUST_LOG` themselves: theirs is kept as
/// it is.
fn quiet_log_filter(env: Option<String>, file: Option<String>) -> Option<String> {
    if env.is_some_and(|v| !v.trim().is_empty()) {
        return None;
    }
    let base = file
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "info".to_string());
    Some(format!("{base},{QUIET_MODULE}=warn"))
}

/// Where symbi logs each request it lets in.
const QUIET_MODULE: &str = "symbi_runtime::api::middleware";

/// Starts `alwaysbot search serve` beside `symbi up`, for the page reader
/// and the agent search provider. It stops when `symbi up` does: Ctrl+C
/// reaches both, and the helper also watches for its parent to end.
fn start_lookup_helper(port: u16) {
    let program = std::env::current_exe().unwrap_or_else(|_| "alwaysbot".into());
    let started = std::process::Command::new(program)
        .args(["search", "serve", "--with-parent"])
        .stdin(std::process::Stdio::null())
        .spawn();
    match started {
        Ok(_) => println!("Starting the lookup helper on 127.0.0.1:{port}."),
        Err(e) => println!(
            "Note: the lookup helper did not start ({e}); run `alwaysbot search serve` yourself."
        ),
    }
}

#[cfg(unix)]
fn run_in_place(mut command: std::process::Command) -> Result<()> {
    use std::os::unix::process::CommandExt;
    let error = command.exec();
    if error.kind() == std::io::ErrorKind::NotFound {
        bail!("`symbi` is not installed; install Symbiont 3.0.1 or newer and try again");
    }
    Err(error).context("could not start `symbi up`")
}

#[cfg(not(unix))]
fn run_in_place(mut command: std::process::Command) -> Result<()> {
    let status = command.status().context("could not start `symbi up`")?;
    if !status.success() {
        bail!("`symbi up` exited with {status}");
    }
    Ok(())
}

/// The arguments for `symbi up` and how they are shown, with the key
/// store where the installed symbi checks one.
fn start_args(config: &SymbiontConfig, token: &TokenArg, key_file: bool) -> (Vec<String>, String) {
    let mut args = up_args(config, token);
    let mut shown = shown_args(config, token);
    if key_file {
        args.extend(["--api-keys-file".to_string(), KEY_FILE.to_string()]);
        shown.push_str(&format!(" --api-keys-file {KEY_FILE}"));
    }
    (args, shown)
}

/// The start command shown after `symbiont init`.
pub fn start_hint(dir: &Path, config: &SymbiontConfig) -> String {
    let version = symbi_version();
    let token = token_arg(dir, config, version);
    let key_file = uses_key_file(version) && dir.join(KEY_FILE).exists();
    format!(
        "Start the runtime with:\n  alwaysbot symbiont up\n\
         which runs `symbi {}` in {}.",
        start_args(config, &token, key_file).1,
        dir.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbi_3_0_0_gets_the_token_value_and_newer_gets_its_name() {
        assert_eq!(parse_symbi_version("symbi 3.0.0\n"), Some((3, 0, 0)));
        assert_eq!(parse_symbi_version("symbi 3.1.0-dev"), Some((3, 1, 0)));
        assert_eq!(parse_symbi_version("nonsense"), None);
        assert!(!reads_env_token(Some((3, 0, 0))));
        assert!(!reads_env_token(None));
        assert!(reads_env_token(Some((3, 0, 1))));

        let dir = tempfile::tempdir().unwrap();
        let config = SymbiontConfig {
            token_env: "ALWAYSBOT_TEST_TOKEN_NOT_SET".into(),
            ..SymbiontConfig::default()
        };
        fs::write(
            dir.path().join(".env"),
            "ALWAYSBOT_TEST_TOKEN_NOT_SET=s3cret\n",
        )
        .unwrap();
        let old = token_arg(dir.path(), &config, Some((3, 0, 0)));
        assert_eq!(old, TokenArg::Value("s3cret".into()));
        assert_eq!(up_args(&config, &old)[2], "s3cret");
        assert!(!shown_args(&config, &old).contains("s3cret"));
        assert_eq!(
            token_arg(dir.path(), &config, Some((3, 2, 0))),
            TokenArg::Env
        );
    }

    #[test]
    fn passes_ports_only_when_moved() {
        let config = SymbiontConfig::default();
        assert_eq!(
            up_args(&config, &TokenArg::Env),
            vec!["up", "--http.token", "env:ALWAYSBOT_SYMBIONT_TOKEN"]
        );
        let moved = SymbiontConfig {
            api_url: "http://127.0.0.1:8090".into(),
            url: "http://127.0.0.1:8091/".into(),
            ..SymbiontConfig::default()
        };
        assert_eq!(
            up_args(&moved, &TokenArg::Env)[3..],
            ["--port", "8090", "--http-port", "8091"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn prepares_tokens_model_and_private_state_once() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("symbiont.toml"), "").unwrap();
        fs::write(dir.path().join(".env"), "SYMBIONT_MASTER_KEY=k\n").unwrap();
        fs::create_dir_all(dir.path().join(".symbiont/audit")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                dir.path().join(".symbiont"),
                fs::Permissions::from_mode(0o755),
            )
            .unwrap();
        }
        let mut config = Config::default();
        config.brain.direct.base_url = "http://localhost:11434/v1".into();
        config.brain.direct.model = "qwen3:8b".into();
        config.brain.direct.api_key_env = String::new();

        let first = prepare(dir.path(), &config).unwrap();
        let env = symbiont_env::read(&dir.path().join(".env"));
        assert_eq!(env["SYMBIONT_MASTER_KEY"], "k");
        assert_eq!(env["SYMBIONT_API_TOKEN"].len(), 48);
        assert_eq!(env["ALWAYSBOT_SYMBIONT_TOKEN"].len(), 48);
        assert_ne!(env["SYMBIONT_API_TOKEN"], env["ALWAYSBOT_SYMBIONT_TOKEN"]);
        assert_eq!(env["OPENAI_BASE_URL"], "http://localhost:11434/v1");
        assert_eq!(env["CHAT_MODEL"], "qwen3:8b");
        assert_eq!(env["EMBEDDING_API_BASE_URL"], "http://localhost:11434");
        assert_eq!(
            symbiont_env::embedding_url(dir.path()).as_deref(),
            Some("http://localhost:11434")
        );
        assert_eq!(first.model.unwrap().model, "qwen3:8b");
        assert!(!is_open_to_others(&dir.path().join(".symbiont")));
        assert_eq!(first.lines.len(), 4);

        let second = prepare(dir.path(), &config).unwrap();
        assert!(second.lines.is_empty());
        assert_eq!(symbiont_env::read(&dir.path().join(".env")), env);
    }

    #[test]
    fn a_hand_written_local_model_gets_local_embeddings() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(".env"),
            "OPENAI_API_KEY=ollama\nOPENAI_BASE_URL=http://127.0.0.1:11434/v1\nCHAT_MODEL=m\n",
        )
        .unwrap();
        let prepared = prepare(dir.path(), &Config::default()).unwrap();
        assert!(prepared.lines.iter().any(|l| l.contains("embeddings")));
        assert_eq!(
            symbiont_env::embedding_url(dir.path()).as_deref(),
            Some("http://127.0.0.1:11434")
        );
    }

    #[test]
    fn a_cloud_model_is_never_written_for_the_user() {
        let mut config = Config::default();
        config.brain.direct.base_url = "https://api.example.com/v1".into();
        config.brain.direct.model = "big".into();
        assert!(local_model_entries(&config).is_empty());
        config.brain.direct.base_url = "http://127.0.0.1:11434/v1".into();
        config.brain.direct.model = "gpt-oss:120b-cloud".into();
        assert!(local_model_entries(&config).is_empty());
        config.brain.direct.model = "gemma4:e4b".into();
        config.brain.direct.api_key_env = "SOME_KEY".into();
        assert!(local_model_entries(&config).is_empty());
    }

    #[tokio::test]
    async fn tells_a_free_port_from_a_taken_one() {
        let held = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port();
        assert_eq!(
            port_use(&format!("http://127.0.0.1:{port}")).await,
            PortUse::Other
        );
        drop(held);
        assert_eq!(
            port_use(&format!("http://127.0.0.1:{port}")).await,
            PortUse::Free
        );
    }

    #[test]
    fn quiets_each_request_unless_the_user_chose_a_level() {
        assert_eq!(
            quiet_log_filter(None, None).as_deref(),
            Some("info,symbi_runtime::api::middleware=warn")
        );
        assert_eq!(
            quiet_log_filter(None, Some("debug".into())).as_deref(),
            Some("debug,symbi_runtime::api::middleware=warn")
        );
        assert_eq!(quiet_log_filter(Some("trace".into()), None), None);
    }

    #[test]
    fn the_key_store_comes_with_symbi_3_0_1() {
        assert!(!uses_key_file(None));
        assert!(!uses_key_file(Some((3, 0, 0))));
        assert!(uses_key_file(Some((3, 0, 1))));
        assert!(uses_key_file(Some((3, 1, 0))));
    }

    #[test]
    fn keys_are_told_from_old_tokens() {
        assert_eq!(key_id_of("alwaysbot.0123abcd"), Some("alwaysbot"));
        assert_eq!(key_id_of("alwaysbot-2.ff"), Some("alwaysbot-2"));
        assert_eq!(key_id_of("0123456789abcdef"), None);
        assert_eq!(key_id_of(".secret"), None);
        assert_eq!(free_key_id(&[]), "alwaysbot");
        assert_eq!(
            free_key_id(&["alwaysbot".to_string(), "alwaysbot-2".to_string()]),
            "alwaysbot-3"
        );
    }

    #[test]
    fn reads_the_ids_in_a_key_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keys.json");
        assert!(key_ids(&path).is_empty());
        std::fs::write(
            &path,
            r#"[{"key_id":"alwaysbot","key_hash":"h","revoked":false},
                {"key_id":"old","key_hash":"h","revoked":true}]"#,
        )
        .unwrap();
        assert_eq!(key_ids(&path), ["alwaysbot"]);
    }

    #[test]
    fn an_older_symbi_gets_no_key() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ensure_api_key(dir.path(), Some((3, 0, 0))).unwrap(), None);
        assert!(!dir.path().join(KEY_FILE).exists());
    }

    #[test]
    fn symbi_3_0_0_is_refused() {
        let refused = supported_symbi(Some((3, 0, 0))).unwrap_err().to_string();
        assert!(refused.contains("3.0.1"), "{refused}");
        assert!(refused.contains("cargo install symbi"));
        assert!(supported_symbi(Some((3, 0, 1))).is_ok());
        assert!(supported_symbi(None).is_ok());
    }
}
