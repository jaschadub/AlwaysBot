//! Checks that the pieces AlwaysBot depends on are in place.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use alwaysbot_core::config::{BrainKind, Config};

use crate::paths::Paths;
use crate::scaffold;

struct Report {
    problems: usize,
}

impl Report {
    fn ok(&mut self, what: &str) {
        println!("  ok       {what}");
    }

    fn note(&mut self, what: &str) {
        println!("  note     {what}");
    }

    fn problem(&mut self, what: &str) {
        self.problems += 1;
        println!("  PROBLEM  {what}");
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

fn check_brain(report: &mut Report, config: &Config, kind: BrainKind, symbiont_dir: &Path) {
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
                    Some(preset) => report.ok(&format!("permissions preset: {}", preset.name())),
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
        }
        BrainKind::Direct => {
            let direct = &config.brain.direct;
            if listening(&direct.base_url) {
                report.ok(&format!(
                    "model endpoint is listening at {}",
                    direct.base_url
                ));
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
        }
    }
}

/// Prints a health report and returns how many problems it found.
pub fn run(paths: &Paths, config: &Config) -> usize {
    let mut report = Report { problems: 0 };

    println!("Files in {}", paths.home.display());
    if paths.config().exists() {
        report.ok(&format!("configuration for \"{}\"", config.bot.name));
    } else {
        report.note("no configuration yet; run `alwaysbot init` (defaults are in use)");
    }

    println!("Main brain: {}", config.brain.kind.as_str());
    check_brain(&mut report, config, config.brain.kind, &paths.symbiont());
    if let Some(fallback) = config.brain.fallback {
        println!("Fallback brain: {}", fallback.as_str());
        check_brain(&mut report, config, fallback, &paths.symbiont());
    }

    // Voice is optional: text chat works without it, so gaps are notes.
    println!("Voice (needed for `alwaysbot listen`)");
    let wake = paths.wake_model(config);
    if wake.exists() {
        report.ok(&format!("wake word for \"{}\"", config.bot.wake_phrase()));
    } else {
        report.note("no wake word yet; run `alwaysbot wake train`");
    }
    let stt = paths.stt_model(config);
    if stt.exists() {
        report.ok("speech recognition model");
    } else {
        report.note(&format!(
            "no speech recognition model at {} (see the README)",
            stt.display()
        ));
    }
    match alwaysbot_audio::speech_engine(paths, config) {
        Ok(alwaysbot_audio::SpeechEngine::Server) => {
            let server = &config.voice.server;
            if alwaysbot_audio::server::reachable(server) {
                report.ok(&format!(
                    "voice: speech server at {} ({}, {})",
                    server.url, server.model, server.voice
                ));
            } else {
                report.note(&format!("no speech server answers at {}", server.url));
            }
        }
        Ok(alwaysbot_audio::SpeechEngine::Piper) => {
            report.ok("voice: Piper");
            if installed(&config.voice.piper) {
                report.ok(&format!("`{}` is installed", config.voice.piper));
            } else {
                report.note(&format!("`{}` is not installed", config.voice.piper));
            }
        }
        Err(missing) => report.note(&missing),
    }
    if alwaysbot_audio::devices::input_names().is_empty() {
        report.note("no microphone found");
    } else {
        report.ok("microphone");
    }
    if alwaysbot_audio::devices::output_names().is_empty() {
        report.note("no speakers found");
    } else {
        report.ok("speakers");
    }

    report.problems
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
        assert!(!listening(&format!("http://127.0.0.1:{port}/v1")));
        assert!(!listening("not a url"));
    }
}
