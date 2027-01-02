//! Checks that the pieces AlwaysBot depends on are in place.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use alwaysbot_brain::ModelStatus;
use alwaysbot_core::agent_access::{self, web_access, WebAccess};
use alwaysbot_core::config::{BrainKind, CliAgentConfig, Config, DirectConfig, VoiceEngine};
use alwaysbot_core::endpoints::{self, AgentPreset, DirectTarget, SERVER_AWAY};
use alwaysbot_core::notes::{self, Access};
use alwaysbot_core::reach::Reach;
use alwaysbot_core::symbiont_env;

use crate::paths::Paths;
use crate::runtime;
use crate::scaffold;
use crate::tools;

/// What the checks found.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    /// Things that stop the bot from answering at all.
    pub problems: usize,
    /// Voice features that cannot be used yet. Text chat works without
    /// them, and each one that is there works without the others.
    pub voice_gaps: usize,
    /// Things that work but cause trouble. They do not stop the bot, but the
    /// closing line must not call them fine.
    pub warnings: usize,
    /// Whether the bot can hear, which push-to-talk needs and every other
    /// voice feature builds on.
    pub can_hear: bool,
    /// Nobody has picked who answers yet, and no model server was found to
    /// stand in: a fresh install, not a fault.
    pub needs_setup: bool,
    /// No finished configuration: the settings checked are only defaults.
    not_set_up: bool,
}

impl Report {
    fn ok(&mut self, what: &str) {
        println!("  ok       {what}");
    }

    /// Something that works but causes trouble; it does not stop the bot.
    fn warn(&mut self, what: &str) {
        self.warnings += 1;
        println!("  WARNING  {what}");
    }

    fn note(&mut self, what: &str) {
        println!("  note     {what}");
    }

    /// Something voice cannot work without.
    fn gap(&mut self, what: &str) {
        self.voice_gaps += 1;
        println!("  missing  {what}");
    }

    /// One line that says how things stand.
    pub fn summary(&self) -> String {
        if self.needs_setup && self.problems == 0 {
            return "Installed. Open AlwaysBot to pick who answers: a model on this computer, \
                    an API key or a coding agent. Voice can come later, in Settings."
                .to_string();
        }
        match (self.problems, self.voice_gaps, self.can_hear) {
            (0, 0, _) => match self.warnings {
                0 => "Everything looks good.".to_string(),
                1 => "Ready, with 1 warning above.".to_string(),
                warnings => format!("Ready, with {warnings} warnings above."),
            },
            (0, _, true) => "Text chat and push-to-talk are ready. The lines marked \
                             `missing` above unlock more of voice, each on its own."
                .to_string(),
            (0, _, false) => "Text chat is ready. Voice is not ready yet: a speech \
                              recognition model is the first step (see above)."
                .to_string(),
            (problems, 0, _) => format!("{problems} problem(s) found."),
            (problems, _, true) => format!(
                "{problems} problem(s) found. Push-to-talk is ready; some voice features \
                 are missing."
            ),
            (problems, _, false) => {
                format!("{problems} problem(s) found, and voice is not ready yet.")
            }
        }
    }

    fn problem(&mut self, what: &str) {
        self.problems += 1;
        println!("  PROBLEM  {what}");
    }
}

/// One line on what the search index holds for a vault.
pub fn describe_index(status: Option<&notes::index::VaultStatus>) -> String {
    match status {
        Some(status) if status.synced.is_some() => {
            let when = status
                .synced
                .map(|at| {
                    let at = chrono::DateTime::<chrono::Local>::from(at);
                    format!(
                        "{} {}",
                        at.format("%Y-%m-%d"),
                        alwaysbot_core::hours::time(&at)
                    )
                })
                .unwrap_or_default();
            let count = if status.notes == 1 {
                "1 note".to_string()
            } else {
                format!("{} notes", status.notes)
            };
            format!("search index: {count}, brought up to date {when}")
        }
        _ => "search index: not built yet; it is built on the next question, or run \
              `alwaysbot notes reindex`"
            .to_string(),
    }
}

/// One line on whether the bot can read a vault.
pub fn describe_access(access: &Access) -> String {
    match access {
        Access::Readable { notes: 0, .. } => {
            "readable, but it holds no notes (.md, .markdown or .txt files)".to_string()
        }
        Access::Readable { notes: 1, .. } => {
            "readable: 1 note, searched before every reply".to_string()
        }
        Access::Readable {
            notes,
            capped: false,
        } => format!("readable: {notes} notes, searched before every reply"),
        Access::Readable {
            notes,
            capped: true,
        } => format!(
            "readable: more than {notes} notes; the first {notes} are searched before every reply"
        ),
        Access::Missing => "not found: the folder is gone or was moved".to_string(),
        Access::Unreadable(why) => format!("cannot be read: {why}"),
    }
}

/// Whether the vaults can be read and where they are used.
fn check_notes(report: &mut Report, config: &Config, symbiont_dir: &Path, index: &Path) {
    let vaults = &config.memory.vaults;
    if vaults.is_empty() {
        report.note("no note folders connected; add one with `alwaysbot notes add <folder>`");
        return;
    }
    let uses_symbiont = config.brain.kind == BrainKind::Symbiont
        || config.brain.fallback == Some(BrainKind::Symbiont);
    let shared = uses_symbiont
        .then(|| tools::source_roots(symbiont_dir))
        .flatten();
    for vault in vaults {
        let place = vault.path.display();
        let access = notes::access(vault);
        let line = format!("{place}: {}", describe_access(&access));
        match access {
            Access::Readable { notes: 0, .. } => report.note(&line),
            Access::Readable { .. } => report.ok(&line),
            Access::Missing | Access::Unreadable(_) => report.problem(&line),
        }
        if !vault.path.is_dir() {
            continue;
        }
        let earlier = &vaults[..vaults.iter().position(|v| v == vault).unwrap_or(0)];
        if let Some(notes::Overlap::Inside(outer) | notes::Overlap::Contains(outer)) =
            notes::overlap(&vault.path, earlier)
        {
            report.note(&format!(
                "{place}: overlaps {}, also connected; each note is searched once. \
                 Remove one with `alwaysbot notes remove <folder>`",
                outer.display()
            ));
        }
        let status = notes::index::status(index, std::slice::from_ref(vault));
        let status = status.as_ref().and_then(|all| all.first());
        let line = format!("{place}: {}", describe_index(status));
        if status.is_some_and(|status| status.synced.is_some()) {
            report.ok(&line);
        } else {
            report.note(&line);
        }
        if vault.write {
            report.ok(&format!(
                "{place}: remembered facts and summaries are written to its {} folder",
                notes::BOT_FOLDER
            ));
        }
        if let Some(shared) = &shared {
            let prefix = format!("{place}:");
            if shared
                .iter()
                .any(|entry| notes::is_sandbox_root(entry) && entry.starts_with(&prefix))
            {
                report.ok(&format!(
                    "{place}: Symbiont's file tools may read it (restart `symbi up` after a change)"
                ));
            } else if notes::shareable(vault) {
                report.note(&format!(
                    "{place}: Symbiont's file tools cannot read it yet; run \
                     `alwaysbot symbiont init` and restart `symbi up`"
                ));
            } else {
                report.note(&format!(
                    "{place}: Symbiont's file tools cannot read a path with a colon in it"
                ));
            }
        }
    }
}

pub(crate) fn installed(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

/// Whether something accepts connections at the host and port of `url`.
pub(crate) fn listening(url: &str) -> bool {
    let Some(rest) = url.split("://").nth(1) else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    let Ok(mut addrs) = std::net::ToSocketAddrs::to_socket_addrs(authority) else {
        return false;
    };
    addrs.any(|addr| std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok())
}

async fn check_brain(report: &mut Report, config: &Config, kind: BrainKind, symbiont_dir: &Path) {
    match kind {
        BrainKind::Symbiont if !alwaysbot_core::symbiont_setup::supported() => {
            report.problem(&format!(
                "{}, so the bot cannot answer with it. {}",
                alwaysbot_core::symbiont_setup::UNAVAILABLE,
                alwaysbot_core::symbiont_setup::INSTEAD
            ));
        }
        BrainKind::Symbiont => {
            if !installed("symbi") {
                report.problem(&format!(
                    "`symbi` is not installed: {}",
                    alwaysbot_core::symbiont_setup::INSTALL
                ));
            } else {
                report.ok("`symbi` is installed");
            }
            if !symbiont_dir.join("symbiont.toml").exists() {
                report.problem("no Symbiont project yet; run `alwaysbot symbiont init`");
            } else {
                match scaffold::current_preset(symbiont_dir) {
                    Some(preset) => report.ok(&format!(
                        "permissions: {} ({})",
                        preset.name(),
                        preset.describe()
                    )),
                    None => report.note("permissions: custom policy"),
                }
            }
            let symbiont = &config.brain.symbiont;
            check_runtime_model(report, symbiont_dir).await;
            if runtime::is_open_to_others(&symbiont_dir.join(".symbiont")) {
                report.note(
                    "Symbiont's .symbiont/ folder is readable by others, so its scheduler \
                     will not start; `alwaysbot symbiont init` fixes that",
                );
            }
            check_symbi_version(report, symbiont_dir, runtime::symbi_version());
            if listening(&symbiont.url) {
                report.ok(&format!("Symbiont is listening at {}", symbiont.url));
                let webhook = format!(
                    "{}/{}",
                    symbiont.url.trim_end_matches('/'),
                    symbiont.path.trim_start_matches('/')
                );
                let token =
                    symbiont_env::lookup_in(symbiont_dir, &symbiont.token_env, &symbiont.token_env);
                if runtime::token_accepted(&webhook, token.as_deref()).await == Some(false) {
                    report.problem(&format!(
                        "Symbiont refuses the token in {}, so every message fails; restart \
                         the runtime with `alwaysbot symbiont up`, which hands it the token \
                         the way the installed symbi reads it",
                        symbiont.token_env
                    ));
                }
            } else {
                report.problem(&format!(
                    "nothing is listening at {}; start the runtime with `alwaysbot symbiont up`",
                    symbiont.url
                ));
            }
            match runtime::port_use(&symbiont.api_url).await {
                runtime::PortUse::Symbiont => report.ok(&format!(
                    "Symbiont's runtime API answers at {}",
                    symbiont.api_url
                )),
                runtime::PortUse::Other => report.problem(&format!(
                    "another program holds {}, where Symbiont's runtime API belongs, so \
                     `symbi up` stops at once; {}",
                    symbiont.api_url,
                    runtime::move_hint(
                        "api_url",
                        runtime::port_of(&symbiont.api_url).unwrap_or_default()
                    )
                )),
                runtime::PortUse::Free => {}
            }
            if symbiont_env::lookup_in(symbiont_dir, &symbiont.token_env, &symbiont.token_env)
                .is_none()
            {
                report.note(&format!(
                    "no token in {} or the Symbiont project's .env; requests are sent \
                     without one (`alwaysbot symbiont init` creates it)",
                    symbiont.token_env
                ));
            }
            if symbiont_env::lookup_in(
                symbiont_dir,
                &symbiont.api_token_env,
                symbiont_env::API_TOKEN,
            )
            .is_none()
            {
                report.note(&format!(
                    "no runtime API token in {} or the Symbiont project's .env, so the bot \
                     cannot ask you before a tool runs and such calls are turned down \
                     (`alwaysbot symbiont init` creates it)",
                    symbiont.api_token_env
                ));
            }
        }
        BrainKind::Direct => match config.brain.direct_target() {
            DirectTarget::Model => check_direct(report, &config.brain.direct).await,
            DirectTarget::MyServer => check_my_server(report, config).await,
            DirectTarget::Agent(preset) => check_own_agent(report, config, preset).await,
        },
        BrainKind::ClaudeCode | BrainKind::Codex | BrainKind::Cursor | BrainKind::OpenCode => {
            let agent = config.brain.cli_agent(kind).expect("cli brain kind");
            let program = agent
                .command
                .first()
                .map(String::as_str)
                .unwrap_or_default();
            if installed(program) {
                report.ok(&format!("`{program}` is installed"));
            } else {
                report.problem(&format!("`{program}` is not installed"));
            }
            report.ok(&agent_model_line(config, kind));
            check_agent_access(report, agent, kind);
        }
    }
}

/// Where a coding agent starts and whether its own settings let it search
/// the web. It acts with the user's own permissions for that agent, so
/// this only reads them and says what to change.
fn check_agent_access(report: &mut Report, agent: &CliAgentConfig, kind: BrainKind) {
    let home = agent_access::home_folder();
    let (Some(folder), Some(home)) = (agent.working_folder(), home) else {
        report.warn("could not find the home folder the agent starts in");
        return;
    };
    if kind == BrainKind::ClaudeCode && agent.keep_session {
        report.note(&format!(
            "keeps one conversation; `claude --resume` in {} opens it",
            folder.display()
        ));
        if agent.folder.is_none() && !folder.is_dir() {
            report.note("its folder is made with the first message");
            return;
        }
    }
    if !folder.is_dir() {
        report.problem(&format!(
            "the agent's folder {} does not exist (set `folder` under [brain.{}])",
            folder.display(),
            kind.as_str().replace('-', "_")
        ));
        return;
    }
    report.note(&format!(
        "starts in {} and acts with your own {} permissions there, outside Symbiont",
        folder.display(),
        agent_name(kind)
    ));
    for line in web_access_lines(&web_access(kind, &folder, &home), kind) {
        match line {
            Line::Ok(text) => report.ok(&text),
            Line::Warn(text) => report.warn(&text),
            Line::Note(text) => report.note(&text),
        }
    }
}

fn agent_name(kind: BrainKind) -> &'static str {
    match kind {
        BrainKind::ClaudeCode => "Claude Code",
        BrainKind::Codex => "Codex",
        BrainKind::Cursor => "Cursor",
        BrainKind::OpenCode => "opencode",
        BrainKind::Symbiont | BrainKind::Direct => "agent",
    }
}

#[derive(Debug, PartialEq)]
enum Line {
    Ok(String),
    Warn(String),
    Note(String),
}

/// What doctor says about web search, with the fix when it is off.
fn web_access_lines(access: &WebAccess, kind: BrainKind) -> Vec<Line> {
    let name = agent_name(kind);
    match access {
        WebAccess::Allowed { by, detail } => vec![Line::Ok(format!(
            "{name} may search the web ({detail}, in {})",
            by.display()
        ))],
        WebAccess::Denied { by, detail } => vec![Line::Warn(format!(
            "{name} may not search the web ({detail}, in {}), so the bot answers from memory",
            by.display()
        ))],
        WebAccess::NotAllowed => vec![
            Line::Warn(format!(
                "{name} is not allowed to search the web on its own, so the bot answers from memory"
            )),
            Line::Note(
                "to allow it, add \"WebSearch\" (and \"WebFetch\" to open pages) to \
                 permissions.allow in ~/.claude/settings.json"
                    .to_string(),
            ),
        ],
        WebAccess::Unknown if kind == BrainKind::OpenCode => vec![
            Line::Note(
                "opencode opens web pages it is given; it searches the web only when its \
                 websearch tool is on (OPENCODE_ENABLE_EXA=1, or opencode's own provider)"
                    .to_string(),
            ),
            Line::Note(
                "anything its settings set to \"ask\" is refused, since nobody can answer \
                 here; set those to \"allow\" under permission in ~/.config/opencode/opencode.json"
                    .to_string(),
            ),
        ],
        WebAccess::Unknown => vec![Line::Note(format!(
            "web search is whatever {name}'s own settings allow; AlwaysBot cannot check them"
        ))],
    }
}

/// Says what the installed symbi means for the bot's tokens: 3.0.1 and
/// newer keep them out of the process list and check AlwaysBot's own key.
fn check_symbi_version(report: &mut Report, symbiont_dir: &Path, version: Option<(u64, u64, u64)>) {
    let Some((major, minor, patch)) = version else {
        return;
    };
    if let Err(too_old) = runtime::supported_symbi(version) {
        report.problem(&too_old.to_string());
        return;
    }
    let has_key = symbiont_dir.join(runtime::KEY_FILE).exists()
        && symbiont_env::read(&symbiont_env::env_file(symbiont_dir))
            .get(symbiont_env::API_TOKEN)
            .is_some_and(|token| token.contains('.'));
    if has_key {
        report.ok(&format!(
            "symbi {major}.{minor}.{patch} checks AlwaysBot's own API key"
        ));
    } else {
        report.note(&format!(
            "symbi {major}.{minor}.{patch} can check an API key of AlwaysBot's own instead of \
             the old shared token; `alwaysbot symbiont init` creates it"
        ));
    }
}

/// Checks the model `symbi up` will answer with, as its environment sets it.
async fn check_runtime_model(report: &mut Report, symbiont_dir: &Path) {
    let Some(model) = symbiont_env::runtime_model(symbiont_dir) else {
        report.problem(&format!(
            "Symbiont has no model, so it cannot answer; run `alwaysbot symbiont init` to give \
             it your local one, or set OPENAI_API_KEY, OPENAI_BASE_URL and CHAT_MODEL in {}",
            symbiont_env::env_file(symbiont_dir).display()
        ));
        return;
    };
    if model.model.is_empty() {
        report.note(&format!(
            "Symbiont answers through {} with its default model; set {} in its .env",
            model.base_url, model.provider.model
        ));
        return;
    }
    // Said to be fine only once it is known to be there, so the report
    // never calls the same model both ok and a problem.
    let answers = format!(
        "Symbiont answers with {} at {}",
        model.model, model.base_url
    );
    if Reach::of_url(&model.base_url) != Reach::ThisComputer {
        report.ok(&answers);
        return;
    }
    if let Some(url) = symbiont_env::embedding_url(symbiont_dir)
        .filter(|url| Reach::of_url(url) != Reach::ThisComputer)
    {
        report.problem(&format!(
            "Symbiont's model is on this computer but its embeddings would go to {url}; \
             run `alwaysbot symbiont init` to keep them here too"
        ));
    }
    if !listening(&model.base_url) {
        report.problem(&format!(
            "nothing is listening at {}, where Symbiont's model {} should be",
            model.base_url, model.model
        ));
        return;
    }
    let direct = DirectConfig {
        base_url: model.base_url.clone(),
        model: model.model.clone(),
        api_key_env: String::new(),
        ..DirectConfig::default()
    };
    match alwaysbot_brain::model_status(&direct).await {
        ModelStatus::Missing { available } => {
            report.problem(&missing_model(
                &format!("Symbiont's model {}", model.model),
                &model.model,
                &model.base_url,
                &available,
                &format!("{} in its .env", model.provider.model),
            ));
        }
        ModelStatus::Available => report.ok(&answers),
        ModelStatus::Unknown(why) => report.note(&format!(
            "{answers}, but could not check that the model is there ({why})"
        )),
    }
}

/// A model at an OpenAI-compatible address.
async fn check_direct(report: &mut Report, direct: &DirectConfig) {
    if listening(&direct.base_url) {
        report.ok(&format!(
            "model endpoint is listening at {}",
            direct.base_url
        ));
        check_model(report, alwaysbot_brain::model_status(direct).await, direct);
    } else if report.not_set_up {
        report.needs_setup = true;
        report.note(&format!(
            "no model server answers at {} yet; the welcome window helps you get one, or takes \
             an API key or a coding agent instead",
            direct.base_url
        ));
    } else {
        report.problem(&format!("nothing is listening at {}", direct.base_url));
    }
    if !direct.api_key_env.is_empty() && !key_found(&direct.api_key_env) {
        report.problem(&format!(
            "{} is not set (in the environment or the Symbiont project's .env)",
            direct.api_key_env
        ));
    }
}

fn key_found(name: &str) -> bool {
    symbiont_env::lookup(name, name).is_some()
        || std::env::var(name).is_ok_and(|key| !key.is_empty())
}

/// The user's own server, and the model on this computer that stands in.
async fn check_my_server(report: &mut Report, config: &Config) {
    let brain = &config.brain;
    let server = &brain.server;
    let mut away = None;
    match alwaysbot_brain::myserver::check(&server.base_url, &server.api_key_env).await {
        Ok(found) => {
            report.ok(&format!(
                "your server answers at {} ({}, labeled \"{}\")",
                server.base_url,
                found.api.label(),
                server.reach().label()
            ));
            if found
                .models
                .iter()
                .any(|m| endpoints::same_model(&m.name, &server.model))
            {
                report.ok(&format!("model {} is on your server", server.model));
            } else {
                let names: Vec<&str> = found
                    .models
                    .iter()
                    .take(6)
                    .map(|m| m.name.as_str())
                    .collect();
                report.problem(&format!(
                    "model {} is not on your server; pick one with `alwaysbot server use \
                     --model <name>`{}",
                    server.model,
                    if names.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", names.join(", "))
                    }
                ));
            }
        }
        Err(error) => away = Some(error.to_string()),
    }
    let local = &brain.direct;
    // Why nothing on this computer stands in, if nothing does.
    let no_standin = if brain.local_reach() != Reach::ThisComputer {
        Some(
            "the model in [brain.direct] is not on this computer, so nothing stands in while \
              your server is away"
                .to_string(),
        )
    } else if listening(&local.base_url) {
        match alwaysbot_brain::model_status(local).await {
            ModelStatus::Missing { .. } => Some(format!(
                "{} is not on this computer, so nothing stands in while your server is \
                 away; `alwaysbot server use` picks one that is",
                local.model
            )),
            _ => None,
        }
    } else {
        Some(format!(
            "nothing is listening at {}, so no model on this computer stands in while your \
             server is away",
            local.base_url
        ))
    };
    match (&away, &no_standin) {
        // Away with nothing in its place: the bot cannot answer at all.
        (Some(error), Some(why)) => {
            report.problem(&format!(
                "{SERVER_AWAY}: {error}; the bot cannot answer until your server is back"
            ));
            report.note(crate::server::WHAT_GOES);
            report.warn(why);
        }
        (Some(error), None) => {
            report.warn(&format!("{SERVER_AWAY}: {error}"));
            report.note(crate::server::WHAT_GOES);
        }
        (None, Some(why)) => {
            report.note(crate::server::WHAT_GOES);
            report.warn(why);
        }
        (None, None) => report.note(crate::server::WHAT_GOES),
    }
    if no_standin.is_none() {
        report.ok(&format!(
            "{} on this computer stands in while your server is away",
            local.model
        ));
    }
}

/// A personal agent: its endpoint, its key and what it may do.
async fn check_own_agent(report: &mut Report, config: &Config, preset: AgentPreset) {
    let agent = &config.brain.agent;
    report.note(&crate::server::agent_warning(preset, agent.send_memory));
    if !listening(&agent.base_url) {
        report.problem(&format!(
            "nothing is listening at {}; {}",
            agent.base_url,
            preset.how_to_enable()
        ));
    } else {
        report.ok(&format!(
            "{} is listening at {}",
            preset.title(),
            agent.base_url
        ));
    }
    if agent.api_key_env.trim().is_empty() {
        report.warn(&format!(
            "no key variable set; {} wants one (brain.agent.api_key_env)",
            preset.title()
        ));
    } else if key_found(&agent.api_key_env) {
        report.ok(&format!("the key is set in {}", agent.api_key_env));
    } else {
        report.problem(&format!(
            "no key in {} (the environment or the Symbiont project's .env); use the same \
             key {} was given",
            agent.api_key_env,
            preset.title()
        ));
    }
    if listening(&agent.base_url) {
        let direct = agent.as_direct(&config.brain.direct);
        match (preset, alwaysbot_brain::model_status(&direct).await) {
            (_, ModelStatus::Available) => {
                report.ok(&format!("{} answers as {}", preset.title(), agent.model))
            }
            (AgentPreset::Openclaw, ModelStatus::Missing { available }) => {
                report.problem(&format!(
                    "OpenClaw has no agent {}; it lists: {} (choose one with `alwaysbot brain \
                     set openclaw --agent <id>`)",
                    agent.model,
                    available.join(", ")
                ))
            }
            // Hermes Agent answers whatever the model field says.
            (AgentPreset::Hermes, ModelStatus::Missing { .. }) => {}
            (_, ModelStatus::Unknown(why)) => report.note(&format!(
                "could not ask {} for its agents ({why})",
                preset.title()
            )),
        }
    }
}

/// Which model a coding agent brain is asked for.
fn agent_model_line(config: &Config, kind: BrainKind) -> String {
    match config.brain.model(kind) {
        "" => format!(
            "model: the agent's own default (choose one with `alwaysbot brain model <name> --brain {}`)",
            kind.as_str()
        ),
        name => format!("model: {name}"),
    }
}

fn check_model(report: &mut Report, status: ModelStatus, direct: &DirectConfig) {
    let model = &direct.model;
    match status {
        ModelStatus::Available => report.ok(&format!("model {model} is available")),
        ModelStatus::Missing { available } => report.problem(&missing_model(
            &format!("model {model}"),
            model,
            &direct.base_url,
            &available,
            "brain.direct.model",
        )),
        ModelStatus::Unknown(why) => report.note(&format!(
            "could not check that model {model} is available ({why})"
        )),
    }
}

/// Says that `model` is missing at `base_url`, how to get it, and, when the
/// server has other models, which `setting` picks one of those instead.
/// `what` names the model, such as "model gemma4:e4b".
fn missing_model(
    what: &str,
    model: &str,
    base_url: &str,
    available: &[String],
    setting: &str,
) -> String {
    let get = if is_ollama(base_url) {
        format!("download it with `ollama pull {model}`")
    } else {
        "add it to that server".to_string()
    };
    let mut line = format!("{what} is not available at {base_url}; {get}");
    if available.is_empty() {
        line.push_str(" (it has no models yet)");
    } else {
        let shown: Vec<&str> = available.iter().take(6).map(String::as_str).collect();
        line.push_str(&format!(
            ", or set {setting} to one it has: {}",
            shown.join(", ")
        ));
    }
    line
}

/// Ollama's usual port; only used to word the advice.
pub(crate) fn is_ollama(base_url: &str) -> bool {
    base_url.contains(":11434")
}

/// Checks whatever speaks, and says plainly when nothing can.
/// Says whether replies can be spoken. Returns whether they can.
fn check_speech(report: &mut Report, paths: &Paths, config: &Config) -> bool {
    check_speech_with(report, paths, config, alwaysbot_audio::SystemVoice::find)
}

/// [`check_speech`] with the search for the system's own voice given.
fn check_speech_with(
    report: &mut Report,
    paths: &Paths,
    config: &Config,
    system_voice: impl FnOnce() -> Option<alwaysbot_audio::SystemVoice>,
) -> bool {
    let voice = &config.voice;
    let server = &voice.server;
    let server_answers =
        voice.engine != VoiceEngine::Piper && alwaysbot_audio::server::reachable(server);
    if server_answers {
        report.ok(&format!(
            "spoken replies: speech server at {} ({}, {}; runs {})",
            server.url,
            server.model,
            server.voice,
            server.reach().place()
        ));
        if server.reach() == alwaysbot_core::reach::Reach::Cloud {
            report.note("the bot's replies are sent to that speech server to be spoken");
        }
        return true;
    }
    // A stopped Kokoro container is the usual reason; say how to start it.
    if let Some(command) = alwaysbot_audio::server::start_command(server) {
        report.note(&format!(
            "the speech server (Kokoro) is stopped; start it with `{command}`, or run \
             `alwaysbot doctor --fix`"
        ));
    }
    if voice.engine == VoiceEngine::Server {
        report.gap(&format!(
            "spoken replies: no speech server answers at {}; start it \
             (see https://docs.alwaysbot.org/voice/) or set voice.engine to auto or piper",
            server.url
        ));
        return false;
    }
    // Said once what speaks instead is known, so the two lines agree.
    let no_server = |instead: &str| {
        format!(
            "no speech server answers at {}; {instead} speaks instead",
            server.url
        )
    };
    let program = alwaysbot_audio::piper_app::program(paths, config);
    let program_ok = installed(&program);
    let model = paths.voice_model(config);
    let model_ok = model.exists();
    if program_ok && model_ok {
        if voice.engine == VoiceEngine::Auto {
            report.note(&no_server("Piper"));
        }
        report.ok(&format!("spoken replies: Piper (`{program}`)"));
        return true;
    }
    let install = alwaysbot_audio::piper_install();
    let lacking = match (program_ok, model_ok) {
        (false, true) => format!(
            "the Piper voice at {} is in place, but `{}` is not installed; install it with `{install}`",
            model.display(),
            voice.piper
        ),
        (false, false) => format!(
            "`{}` is not installed and there is no Piper voice at {}; install Piper with \
             `{install}`, then download a voice in Settings under Voice",
            voice.piper,
            model.display()
        ),
        _ => format!(
            "there is no Piper voice at {}; download one in Settings under Voice",
            model.display()
        ),
    };
    let system = (voice.engine == VoiceEngine::Auto && voice.system_voice)
        .then(system_voice)
        .flatten();
    if let Some(system) = system {
        report.note(&no_server(system.name()));
        report.ok(&format!(
            "spoken replies: {} (install Piper for a more natural voice)",
            system.name()
        ));
        report.note(&format!("for Piper: {lacking}"));
        return true;
    }
    let espeak = if voice.engine == VoiceEngine::Auto
        && voice.system_voice
        && !cfg!(target_os = "macos")
    {
        "; or, for a plain voice, install espeak-ng (Ubuntu and Debian: `sudo apt install espeak-ng`)"
    } else {
        ""
    };
    if voice.engine == VoiceEngine::Auto {
        report.note(&format!("no speech server answers at {}", server.url));
    }
    report.gap(&format!(
        "spoken replies: {lacking}{espeak} (see https://docs.alwaysbot.org/voice/); replies are shown as text"
    ));
    false
}

/// Whether the desktop app can notice music and video playing.
/// Which model tells talk meant for the bot from talk in the room.
async fn check_overheard(report: &mut Report, paths: &Paths, config: &Config) {
    if !(config.bot.follow_up || config.voice.talk_over) {
        return;
    }
    if !config.voice.check_follow_up {
        report.note(
            "talk heard without the wake word is answered unchecked (voice.check_follow_up is off)",
        );
        return;
    }
    if !config.voice.overheard_model.trim().is_empty() && !cfg!(feature = "laya") {
        report.warn(
            "voice.overheard_model is set, but this build cannot run it; build with --features laya",
        );
    }
    let checker = alwaysbot_brain::addressed::Checker::for_setup(config, &paths.symbiont());
    let Some(checker) = checker else {
        report.note(
            "talk heard without the wake word is checked by simple rules only: no model on              this computer or your server; set [brain.direct] to a local model for a better check",
        );
        return;
    };
    match checker.which().await {
        Ok((model, url)) => report.ok(&format!(
            "talk heard without the wake word is checked by {model} ({url}) before it is answered"
        )),
        Err(why) => report.warn(&format!(
            "talk heard without the wake word is checked by simple rules only, since no              checking model answers ({why}); pull one, such as `ollama pull {}`",
            alwaysbot_core::config::DEFAULT_LOCAL_MODEL
        )),
    }
}

fn check_media(report: &mut Report, config: &Config) {
    use alwaysbot_audio::media::{probe, Ignore, Probe};
    let (bot, voice) = (&config.bot, &config.voice);
    if !(bot.pet_music
        || bot.pet_video
        || voice.quiet_during_video
        || voice.stricter_wake_during_media)
    {
        report.note("noticing music and video is off");
        return;
    }
    match probe(&Ignore::new(&voice.media_ignore)) {
        Probe::Seen(_) => report.ok("notices music and video playing (players and browsers); \
             `alwaysbot media --watch` shows what it sees"),
        Probe::Unavailable(why) => report.note(&format!("cannot notice music or video: {why}")),
    }
}

/// Whether the desktop app can watch desktop notifications, when that is on.
fn check_notifications(report: &mut Report, config: &Config) {
    if !config.notifications.enabled {
        return;
    }
    println!("Desktop notifications");
    if !alwaysbot_core::notices::WATCHABLE {
        report.note(
            "notifications.enabled is on, but this system does not let AlwaysBot watch \
             notifications yet, so nothing is noticed; turn it off in Settings under Privacy",
        );
    } else if !alwaysbot_audio::program_found(alwaysbot_core::notices::MONITOR_PROGRAM) {
        report.note(&format!(
            "notifications.enabled is on, but `{}` is missing; install it with: \
             sudo apt install dbus-bin",
            alwaysbot_core::notices::MONITOR_PROGRAM
        ));
    } else {
        report.ok("notices desktop notifications (kept in memory only)");
    }
}

/// Whether the desktop app can notice calls to mute itself for them.
fn check_calls(report: &mut Report, config: &Config) {
    use alwaysbot_audio::calls::{probe, Ignore, Probe};
    if !config.voice.mute_during_calls {
        report.note("muting during calls is off (voice.mute_during_calls)");
        return;
    }
    match probe(&Ignore::new(&config.voice.call_ignore)) {
        Probe::Seen(_) => report.ok(
            "mutes during calls (another program using the microphone or camera); \
             `alwaysbot calls --watch` shows what it sees",
        ),
        Probe::Unavailable(why) => report.note(&format!("cannot mute during calls: {why}")),
    }
}

/// Warnings for sound devices named directly while a sound server runs.
/// A card named directly (`plughw:...`) has room for one program, so the
/// bot takes it away from the sound server and every other program, and
/// its own microphone test cannot open it a second time.
fn card_warnings(server: &str, config: &Config) -> Vec<String> {
    let voice = &config.voice;
    [
        ("input_device", "microphone", voice.input_device.as_deref()),
        ("output_device", "speakers", voice.output_device.as_deref()),
    ]
    .into_iter()
    .filter_map(|(key, what, name)| {
        let name = name?.trim();
        if name.is_empty() {
            return None;
        }
        Some(if alwaysbot_audio::devices::addresses_card(name) {
            format!(
                "{key} = \"{name}\" takes the {what} away from {server}: other programs \
                 lose it while AlwaysBot runs, and a second use of it fails with \"device \
                 busy\" or an I/O error. Remove the line under [voice] (or pick \"System \
                 default\" in the settings) and choose the device in your desktop's sound \
                 settings."
            )
        } else {
            format!(
                "{key} = \"{name}\" names a device directly; {server} usually keeps such \
                 devices busy, and the default is used when it cannot be had (see \
                 `alwaysbot devices`)"
            )
        })
    })
    .collect()
}

/// Prints a health report and returns what it found.
/// The warning for a setting in config.toml that this build does not know.
pub fn unknown_setting(key: &str) -> String {
    format!(
        "`{key}` in config.toml is not a setting this alwaysbot knows, so it is ignored. \
         If you did not misspell it, a newer AlwaysBot wrote it and this command line \
         is older ({}); update it to use the setting",
        this_program()
    )
}

/// Which `alwaysbot` is running, for telling an old copy on the PATH apart.
fn this_program() -> String {
    let version = alwaysbot_core::build_info::LONG_VERSION;
    match std::env::current_exe() {
        Ok(path) => format!("version {version} at {}", path.display()),
        Err(_) => format!("version {version}"),
    }
}

pub async fn run(paths: &Paths, config: &Config, unknown: &[String]) -> Report {
    let mut report = Report::default();

    println!("AlwaysBot {}", alwaysbot_core::build_info::LONG_VERSION);
    println!("Files in {}", paths.home.display());
    if !paths.config().exists() {
        report.not_set_up = true;
        report.note("no configuration yet (defaults are in use); start AlwaysBot to get the welcome window, \
             or run `alwaysbot init`");
    } else if Config::is_first_run(&paths.config()) {
        report.not_set_up = true;
        report.note(
            "not set up yet (a few settings are saved, defaults for the rest); start AlwaysBot \
             to get the welcome window, or run `alwaysbot init`",
        );
    } else {
        report.ok(&format!("configuration for \"{}\"", config.bot.name));
    }
    for key in unknown {
        report.warn(&unknown_setting(key));
    }
    for loose in crate::doctor_fix::loose_permissions(paths) {
        report.note(&format!(
            "{}; `alwaysbot doctor --fix` makes it yours only ({:o})",
            loose.what(),
            loose.wanted
        ));
    }

    let brain = &config.brain;
    println!(
        "Main brain: {} (runs {})",
        brain.display_name(brain.kind),
        brain.reach(brain.kind).place()
    );
    check_brain(&mut report, config, brain.kind, &paths.symbiont()).await;
    if let Some(fallback) = brain.fallback {
        println!(
            "Fallback brain: {} (runs {})",
            brain.display_name(fallback),
            brain.reach(fallback).place()
        );
        check_brain(&mut report, config, fallback, &paths.symbiont()).await;
        if brain.fallback_leaves_home() {
            report.note(&format!(
                "the fallback runs in the cloud; when the main brain is down, {} \
                 (brain.cloud_fallback = \"{}\")",
                brain.cloud_fallback.describe(),
                brain.cloud_fallback.as_str()
            ));
        }
    }

    println!("Notes");
    check_notes(&mut report, config, &paths.symbiont(), &paths.notes_index());

    check_notifications(&mut report, config);

    println!("Web lookups");
    for (level, line) in crate::search::findings(paths, config).await {
        match level {
            crate::search::Level::Ok => report.ok(&line),
            crate::search::Level::Note => report.note(&line),
            crate::search::Level::Warn => report.warn(&line),
        }
    }

    let skills = crate::skills::findings(paths, config).await;
    if !skills.is_empty() {
        println!("Skills");
        for (good, line) in skills {
            if good {
                report.ok(&line);
            } else {
                report.warn(&line);
            }
        }
    }

    if config.drive.on {
        println!("Proton Drive");
        for (good, line) in crate::drive::findings(paths, config) {
            if good {
                report.ok(&line);
            } else {
                report.warn(&line);
            }
        }
    }

    // Voice is optional: text chat works without it, so what is missing
    // is not a problem, but it is never reported as fine either. Each
    // feature works as soon as its own part is in place.
    println!("Voice (each part works on its own)");
    if config.voice.text_only {
        report.note(
            "text-only chat is on: the microphone stays closed and replies are not spoken \
             (`alwaysbot text-only off` turns voice back on)",
        );
    }
    let readiness = alwaysbot_audio::VoiceReadiness::from_parts(paths, config, Err(String::new()));
    let stt = paths.stt_model(config);
    report.can_hear = readiness.can_hear();
    if report.can_hear {
        report.ok("push-to-talk: speech recognition model (talk key, button, Enter)");
    } else {
        report.gap(&format!(
            "push-to-talk: no speech recognition model at {} (see https://docs.alwaysbot.org/voice/); \
             this comes first, the rest builds on it",
            stt.display()
        ));
    }
    let speaks = check_speech(&mut report, paths, config);
    if readiness.wake.is_ok() {
        let model = paths.wake_model(config);
        let renamed = alwaysbot_audio::wake::taught_phrase(&model)
            .filter(|old| !alwaysbot_audio::wake::fits_phrase(old, &config.bot.wake_phrase()));
        report.ok(&format!(
            "hands-free: wake word for \"{}\"",
            renamed.clone().unwrap_or_else(|| config.bot.wake_phrase())
        ));
        if let Some(old) = renamed {
            report.note(&format!(
                "the wake word was taught as \"{old}\", before the bot was renamed, so \"{old}\" \
                 still wakes it; teach \"{}\" in Settings, Voice, or run `alwaysbot wake train`",
                config.bot.wake_phrase()
            ));
        }
        if alwaysbot_audio::wake::is_older(&model)
            && !alwaysbot_audio::wake::takes_dir(&model).exists()
        {
            report.note(
                "the wake word was taught before AlwaysBot kept its recordings, so it uses the \
                 older sound features; teaching it again (Settings, Voice, or `alwaysbot wake \
                 train`) makes it wake more reliably",
            );
        }
    } else {
        report.gap(&format!(
            "hands-free: no wake word yet, so saying \"{}\" does nothing; teach it in \
             Settings, Voice, or run `alwaysbot wake train`",
            config.bot.wake_phrase()
        ));
    }
    if report.can_hear {
        report.note("`alwaysbot mic-test` shows the microphone level and what the bot hears");
    }
    let devices = alwaysbot_audio::devices::list();
    match devices.inputs.first() {
        Some(first) => report.ok(&format!("microphone ({})", first.label)),
        None => report.gap("no microphone found"),
    }
    if let Some(server) = devices.sound_server {
        for line in card_warnings(server, config) {
            report.warn(&line);
        }
    }
    match devices.outputs.first() {
        Some(first) => report.ok(&format!("speakers ({})", first.label)),
        None => report.gap("no speakers found"),
    }
    if let Some(why) = alwaysbot_audio::silence::output_silenced() {
        report.note(&alwaysbot_audio::silence::silenced_note(why));
    }
    if report.can_hear {
        check_calls(&mut report, config);
        check_media(&mut report, config);
        check_overheard(&mut report, paths, config).await;
    }
    let voice = &config.voice;
    let have_canceller = alwaysbot_audio::echo_canceller().is_some();
    if !speaks {
        report.note("talking over the bot: needs spoken replies first");
        return report;
    }
    match alwaysbot_audio::talk_over_allowed(voice, have_canceller) {
        (true, _) if voice.echo_cancel => report.ok(&format!(
            "talking over the bot stops it (echo canceled in AlwaysBot, talk_over_level {}; \
                 `alwaysbot echo-test` measures your room)",
            voice.talk_over_level
        )),
        (true, _) => report.note(
            "talking over the bot stops it, without AlwaysBot's echo canceling: use a \
             headset or the desktop's echo canceling, or the bot will stop by itself",
        ),
        (false, Some(why)) => report.note(&why),
        (false, None) => report.note("talking over the bot is off (voice.talk_over)"),
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_missing_model_server_is_a_problem_only_after_setup() {
        // A port that was free a moment ago: nothing listens there.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .unwrap()
            .port();
        let direct = DirectConfig {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            ..DirectConfig::default()
        };

        let mut fresh = Report {
            not_set_up: true,
            voice_gaps: 3,
            ..Report::default()
        };
        check_direct(&mut fresh, &direct).await;
        assert_eq!(fresh.problems, 0);
        assert!(fresh.summary().starts_with("Installed. Open AlwaysBot"));

        let mut set_up = Report::default();
        check_direct(&mut set_up, &direct).await;
        assert_eq!(set_up.problems, 1);
        assert!(set_up.summary().contains("1 problem"));
    }

    #[test]
    fn listening_detects_open_and_closed_ports() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(listening(&format!("http://127.0.0.1:{port}/v1")));
        drop(listener);
        // Not the port just freed: another test may be handed it at once.
        assert!(!listening("http://127.0.0.1:1/v1"));
        assert!(!listening("not a url"));
    }

    #[test]
    fn the_coding_agent_model_is_shown() {
        let mut config = Config::default();
        assert_eq!(
            agent_model_line(&config, BrainKind::ClaudeCode),
            "model: haiku"
        );
        assert!(agent_model_line(&config, BrainKind::Codex).contains("own default"));
        config
            .brain
            .set_model(BrainKind::Codex, "gpt-6.1-terra")
            .unwrap();
        assert_eq!(
            agent_model_line(&config, BrainKind::Codex),
            "model: gpt-6.1-terra"
        );
    }

    #[test]
    fn says_how_to_allow_web_search() {
        let lines = web_access_lines(&WebAccess::NotAllowed, BrainKind::ClaudeCode);
        assert!(matches!(&lines[0], Line::Warn(text) if text.contains("answers from memory")));
        assert!(matches!(&lines[1], Line::Note(text) if text.contains("\"WebSearch\"")));
        let lines = web_access_lines(
            &WebAccess::Allowed {
                by: "/home/sam/.codex/config.toml".into(),
                detail: "web_search = \"live\"".to_string(),
            },
            BrainKind::Codex,
        );
        assert!(
            matches!(&lines[0], Line::Ok(text) if text.starts_with("Codex may search the web"))
        );
    }

    #[test]
    fn a_missing_model_is_a_problem() {
        let direct = DirectConfig::default();
        let mut report = Report::default();
        check_model(&mut report, ModelStatus::Available, &direct);
        check_model(&mut report, ModelStatus::Unknown("no list".into()), &direct);
        assert_eq!(report.problems, 0);
        let missing = ModelStatus::Missing {
            available: vec!["llama3:latest".to_string()],
        };
        check_model(&mut report, missing, &direct);
        assert_eq!(report.problems, 1);
    }

    #[test]
    fn a_missing_model_says_how_to_get_it() {
        let has = vec!["gemma4:e4b".to_string()];
        let ollama = "http://127.0.0.1:11434/v1";
        assert_eq!(
            missing_model(
                "model gemma4:12b",
                "gemma4:12b",
                ollama,
                &has,
                "brain.direct.model"
            ),
            "model gemma4:12b is not available at http://127.0.0.1:11434/v1; download it \
             with `ollama pull gemma4:12b`, or set brain.direct.model to one it has: gemma4:e4b"
        );
        assert_eq!(
            missing_model("model m", "m", ollama, &[], "brain.direct.model"),
            "model m is not available at http://127.0.0.1:11434/v1; download it with \
             `ollama pull m` (it has no models yet)"
        );
        // Not Ollama: no `ollama pull`, and still a whole sentence.
        let other = missing_model(
            "model m",
            "m",
            "http://127.0.0.1:1234/v1",
            &has,
            "brain.direct.model",
        );
        assert_eq!(
            other,
            "model m is not available at http://127.0.0.1:1234/v1; add it to that server, \
             or set brain.direct.model to one it has: gemma4:e4b"
        );
    }

    #[test]
    fn the_summary_never_calls_a_silent_bot_fine() {
        let summary = |problems, voice_gaps, can_hear| {
            Report {
                problems,
                voice_gaps,
                can_hear,
                ..Report::default()
            }
            .summary()
        };
        assert_eq!(summary(0, 0, true), "Everything looks good.");
        let warned = |warnings| {
            Report {
                warnings,
                can_hear: true,
                ..Report::default()
            }
            .summary()
        };
        assert_eq!(warned(1), "Ready, with 1 warning above.");
        assert_eq!(warned(2), "Ready, with 2 warnings above.");
        assert!(summary(0, 2, false).contains("Voice is not ready"));
        assert!(!summary(0, 2, false).contains("good"));
        assert!(summary(1, 0, true).contains("1 problem"));
        assert!(summary(2, 1, false).contains("voice is not ready"));
        // A speech recognition model alone already gives push-to-talk.
        assert!(summary(0, 2, true).contains("push-to-talk are ready"));
        assert!(summary(1, 2, true).contains("Push-to-talk is ready"));
    }

    #[test]
    fn a_voice_that_cannot_speak_is_reported_as_missing() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mut config = Config::default();
        config.voice.engine = VoiceEngine::Piper;
        config.voice.piper = "alwaysbot-no-such-piper".to_string();
        let mut report = Report::default();
        assert!(!check_speech(&mut report, &paths, &config));
        assert_eq!(report.voice_gaps, 1);

        config.voice.engine = VoiceEngine::Server;
        config.voice.server.url = "http://127.0.0.1:1/v1/audio/speech".to_string();
        let mut report = Report::default();
        assert!(!check_speech(&mut report, &paths, &config));
        assert_eq!(report.voice_gaps, 1);
    }

    #[test]
    fn the_system_voice_speaks_when_piper_is_missing() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mut config = Config::default();
        config.voice.server.url = "http://127.0.0.1:1/v1/audio/speech".to_string();
        config.voice.piper = "alwaysbot-no-such-piper".to_string();
        std::fs::create_dir_all(home.path().join("models")).unwrap();
        std::fs::write(paths.voice_model(&config), b"x").unwrap();

        let mac = || Some(alwaysbot_audio::SystemVoice::MacSay);
        let mut report = Report::default();
        assert!(check_speech_with(&mut report, &paths, &config, mac));
        assert_eq!(report.voice_gaps, 0);

        // Without one, the gap says the voice file is there and how to get
        // the program.
        let mut report = Report::default();
        assert!(!check_speech_with(&mut report, &paths, &config, || None));
        assert_eq!(report.voice_gaps, 1);
    }

    #[test]
    fn a_card_named_directly_is_a_warning_under_a_sound_server() {
        let mut config = Config::default();
        assert!(card_warnings("PipeWire", &config).is_empty());
        config.voice.input_device = Some("plughw:CARD=B101,DEV=0".to_string());
        let lines = card_warnings("PipeWire", &config);
        assert_eq!(lines.len(), 1);
        assert!(
            lines[0].contains("takes the microphone away from PipeWire"),
            "{}",
            lines[0]
        );
        config.voice.input_device = None;
        config.voice.output_device = Some("pulse".to_string());
        let lines = card_warnings("PipeWire", &config);
        assert!(lines[0].contains("names a device directly"), "{}", lines[0]);
    }

    #[test]
    fn says_plainly_whether_a_vault_is_read() {
        let line = |access| describe_access(&access);
        assert_eq!(
            line(Access::Readable {
                notes: 12,
                capped: false
            }),
            "readable: 12 notes, searched before every reply"
        );
        assert!(line(Access::Readable {
            notes: 0,
            capped: false
        })
        .contains("holds no notes"));
        assert!(line(Access::Missing).starts_with("not found"));
        assert_eq!(
            line(Access::Unreadable("Permission denied".to_string())),
            "cannot be read: Permission denied"
        );
    }
}
