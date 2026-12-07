//! Checks that the pieces AlwaysBot depends on are in place.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use alwaysbot_brain::ModelStatus;
use alwaysbot_core::config::{BrainKind, Config, DirectConfig, VoiceEngine};
use alwaysbot_core::notes::{self, Access};

use crate::paths::Paths;
use crate::scaffold;
use crate::tools;

/// What the checks found.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    /// Things that stop the bot from answering at all.
    pub problems: usize,
    /// Things that stop voice from working. Text chat works without them.
    pub voice_gaps: usize,
}

impl Report {
    fn ok(&mut self, what: &str) {
        println!("  ok       {what}");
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
        match (self.problems, self.voice_gaps) {
            (0, 0) => "Everything looks good.".to_string(),
            (0, _) => "Text chat is ready. Voice is not ready yet: see the lines marked \
                       `missing` above."
                .to_string(),
            (problems, 0) => format!("{problems} problem(s) found."),
            (problems, _) => {
                format!("{problems} problem(s) found, and voice is not ready yet.")
            }
        }
    }

    fn problem(&mut self, what: &str) {
        self.problems += 1;
        println!("  PROBLEM  {what}");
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
fn check_notes(report: &mut Report, config: &Config, symbiont_dir: &Path) {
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

fn installed(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

/// Whether something accepts connections at the host and port of `url`.
fn listening(url: &str) -> bool {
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
        BrainKind::Symbiont => {
            if !installed("symbi") {
                report.problem("`symbi` is not installed (try `cargo install symbi`)");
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
            if listening(&symbiont.url) {
                report.ok(&format!("Symbiont is listening at {}", symbiont.url));
            } else {
                report.problem(&format!(
                    "nothing is listening at {}; start it with `symbi up` in {}",
                    symbiont.url,
                    symbiont_dir.display()
                ));
            }
            if std::env::var(&symbiont.token_env).map_or(true, |t| t.is_empty()) {
                report.note(&format!(
                    "{} is not set; requests are sent without a token",
                    symbiont.token_env
                ));
            }
            if std::env::var(&symbiont.api_token_env).map_or(true, |t| t.is_empty()) {
                report.note(&format!(
                    "{} is not set, so the bot cannot ask you before a tool runs and such \
                     calls are turned down; set it to the SYMBIONT_API_TOKEN `symbi up` runs with",
                    symbiont.api_token_env
                ));
            }
        }
        BrainKind::Direct => {
            let direct = &config.brain.direct;
            if listening(&direct.base_url) {
                report.ok(&format!(
                    "model endpoint is listening at {}",
                    direct.base_url
                ));
                check_model(report, alwaysbot_brain::model_status(direct).await, direct);
            } else {
                report.problem(&format!("nothing is listening at {}", direct.base_url));
            }
            if !direct.api_key_env.is_empty()
                && std::env::var(&direct.api_key_env).map_or(true, |k| k.is_empty())
            {
                report.problem(&format!("{} is not set", direct.api_key_env));
            }
        }
        BrainKind::ClaudeCode | BrainKind::Codex | BrainKind::Cursor => {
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
        ModelStatus::Missing { available } => {
            let mut what = format!("model {model} is not available at {}", direct.base_url);
            if is_ollama(&direct.base_url) {
                what.push_str(&format!("; download it with `ollama pull {model}`"));
            }
            if available.is_empty() {
                what.push_str(" (the endpoint has no models yet)");
            } else {
                let shown: Vec<&str> = available.iter().take(6).map(String::as_str).collect();
                what.push_str(&format!(
                    ", or set brain.direct.model to one it has: {}",
                    shown.join(", ")
                ));
            }
            report.problem(&what);
        }
        ModelStatus::Unknown(why) => report.note(&format!(
            "could not check that model {model} is available ({why})"
        )),
    }
}

/// Ollama's usual port; only used to word the advice.
fn is_ollama(base_url: &str) -> bool {
    base_url.contains(":11434")
}

/// Checks whatever speaks, and says plainly when nothing can.
fn check_speech(report: &mut Report, paths: &Paths, config: &Config) {
    let voice = &config.voice;
    let server = &voice.server;
    let server_answers =
        voice.engine != VoiceEngine::Piper && alwaysbot_audio::server::reachable(server);
    if server_answers {
        report.ok(&format!(
            "voice: speech server at {} ({}, {}; runs {})",
            server.url,
            server.model,
            server.voice,
            server.reach().place()
        ));
        if server.reach() == alwaysbot_core::reach::Reach::Cloud {
            report.note("the bot's replies are sent to that speech server to be spoken");
        }
        return;
    }
    if voice.engine == VoiceEngine::Server {
        report.gap(&format!(
            "no speech server answers at {}, so the bot cannot speak; start it \
             (see docs/voice.md) or set voice.engine to auto or piper",
            server.url
        ));
        return;
    }
    if voice.engine == VoiceEngine::Auto {
        report.note(&format!(
            "no speech server answers at {}; Piper is the fallback",
            server.url
        ));
    }
    let program_ok = installed(&voice.piper);
    let model = paths.voice_model(config);
    let model_ok = model.exists();
    if program_ok && model_ok {
        report.ok(&format!("voice: Piper (`{}`)", voice.piper));
        return;
    }
    let mut lacking = Vec::new();
    if !program_ok {
        lacking.push(format!("`{}` is not installed", voice.piper));
    }
    if !model_ok {
        lacking.push(format!("there is no Piper voice at {}", model.display()));
    }
    report.gap(&format!(
        "the bot cannot speak: {} (see docs/voice.md)",
        lacking.join(" and ")
    ));
}

/// Prints a health report and returns what it found.
pub async fn run(paths: &Paths, config: &Config) -> Report {
    let mut report = Report::default();

    println!("Files in {}", paths.home.display());
    if paths.config().exists() {
        report.ok(&format!("configuration for \"{}\"", config.bot.name));
    } else {
        report.note("no configuration yet; run `alwaysbot init` (defaults are in use)");
    }

    let brain = &config.brain;
    println!(
        "Main brain: {} (runs {})",
        brain.kind.as_str(),
        brain.reach(brain.kind).place()
    );
    check_brain(&mut report, config, brain.kind, &paths.symbiont()).await;
    if let Some(fallback) = brain.fallback {
        println!(
            "Fallback brain: {} (runs {})",
            fallback.as_str(),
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
    check_notes(&mut report, config, &paths.symbiont());

    // Voice is optional: text chat works without it, so what is missing
    // is not a problem, but it is never reported as fine either.
    println!("Voice (needed to talk with the bot)");
    let wake = paths.wake_model(config);
    if wake.exists() {
        report.ok(&format!("wake word for \"{}\"", config.bot.wake_phrase()));
    } else {
        report.gap("no wake word yet; run `alwaysbot wake train`");
    }
    let stt = paths.stt_model(config);
    if stt.exists() {
        report.ok("speech recognition model");
    } else {
        report.gap(&format!(
            "no speech recognition model at {} (see docs/voice.md)",
            stt.display()
        ));
    }
    check_speech(&mut report, paths, config);
    let devices = alwaysbot_audio::devices::list();
    match devices.inputs.first() {
        Some(first) => report.ok(&format!("microphone ({})", first.label)),
        None => report.gap("no microphone found"),
    }
    if let (Some(server), true) = (
        devices.sound_server,
        config.voice.input_device.is_some() || config.voice.output_device.is_some(),
    ) {
        report.note(&format!(
            "the configuration names a sound device directly, which {server} usually keeps \
             busy; the default is used when it cannot be had (see `alwaysbot devices`)"
        ));
    }
    match devices.outputs.first() {
        Some(first) => report.ok(&format!("speakers ({})", first.label)),
        None => report.gap("no speakers found"),
    }
    let voice = &config.voice;
    let have_canceller = alwaysbot_audio::echo_canceller().is_some();
    match alwaysbot_audio::talk_over_allowed(voice, have_canceller) {
        (true, _) if voice.echo_cancel => report.ok(&format!(
            "talking over the bot stops it (echo cancelled in AlwaysBot, talk_over_level {}; \
                 `alwaysbot echo-test` measures your room)",
            voice.talk_over_level
        )),
        (true, _) => report.note(
            "talking over the bot stops it, without AlwaysBot's echo cancelling: use a \
             headset or the desktop's echo cancelling, or the bot will stop by itself",
        ),
        (false, Some(why)) => report.note(&why),
        (false, None) => report.note("talking over the bot is off (voice.talk_over)"),
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn the_summary_never_calls_a_silent_bot_fine() {
        let summary = |problems, voice_gaps| {
            Report {
                problems,
                voice_gaps,
            }
            .summary()
        };
        assert_eq!(summary(0, 0), "Everything looks good.");
        assert!(summary(0, 2).contains("Voice is not ready"));
        assert!(!summary(0, 2).contains("good"));
        assert!(summary(1, 0).contains("1 problem"));
        assert!(summary(2, 1).contains("voice is not ready"));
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
        check_speech(&mut report, &paths, &config);
        assert_eq!(report.voice_gaps, 1);

        config.voice.engine = VoiceEngine::Server;
        config.voice.server.url = "http://127.0.0.1:1/v1/audio/speech".to_string();
        let mut report = Report::default();
        check_speech(&mut report, &paths, &config);
        assert_eq!(report.voice_gaps, 1);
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
