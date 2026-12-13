//! Starts the Symbiont runtime with the app when Symbiont is the brain, so
//! choosing it in the settings is enough and no terminal has to stay open.
//!
//! It runs `alwaysbot symbiont up` (which checks the ports, reads the
//! project's tokens and then becomes `symbi up`) as a child of the app,
//! with its output in `symbiont.log` in AlwaysBot's folder, and stops it
//! when the app quits or another brain is picked. A runtime the user
//! started themselves is left alone: nothing is started while the input
//! port is taken.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use alwaysbot_core::config::BrainKind;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;

/// What to do about the runtime for this configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Symbiont is not the brain: stop the runtime this app started.
    Stop,
    /// Ours runs, or the user's own does: nothing to do.
    Leave,
    /// Start it with this program.
    Start(PathBuf),
    /// It cannot be started; the text says why and what to do.
    Explain(String),
}

/// What the app knows when deciding, kept apart from the system so the
/// choice is tested without one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub brain_is_symbiont: bool,
    pub ours_running: bool,
    pub port_taken: bool,
    pub project_exists: bool,
    pub symbi_found: bool,
    /// The `alwaysbot` command line program, when it can be found.
    pub cli: Option<PathBuf>,
}

const SETUP_DOCS: &str = "https://docs.alwaysbot.org/brains/#symbiont";

pub fn plan(facts: &Facts) -> Plan {
    if !facts.brain_is_symbiont {
        return Plan::Stop;
    }
    if facts.ours_running || facts.port_taken {
        return Plan::Leave;
    }
    if !cfg!(target_os = "linux") {
        return Plan::Explain(
            "Symbiont runs only on Linux for now; pick another brain in the settings.".to_string(),
        );
    }
    if !facts.symbi_found {
        return Plan::Explain(format!(
            "Symbiont is the brain, but its `symbi` program is not installed. See {SETUP_DOCS}"
        ));
    }
    if !facts.project_exists {
        return Plan::Explain(format!(
            "Symbiont is the brain but not set up yet: run `alwaysbot symbiont init` once \
             (see {SETUP_DOCS}), then restart AlwaysBot."
        ));
    }
    match &facts.cli {
        Some(cli) => Plan::Start(cli.clone()),
        None => Plan::Explain(
            "Symbiont is not running, and the `alwaysbot` command line program that starts it \
             was not found next to this app. Run `alwaysbot symbiont up` yourself."
                .to_string(),
        ),
    }
}

/// The runtime this app started, if any. Dropping it stops the runtime.
#[derive(Default)]
pub struct Keeper {
    child: Option<Child>,
    /// The last note shown, so a reload does not repeat it.
    said: Option<String>,
}

impl Keeper {
    /// Starts or stops the runtime to match `config`. Returns a line for
    /// the chat when there is something new to say.
    pub fn follow(&mut self, paths: &Paths, config: &Config) -> Option<String> {
        if let Some(child) = self.child.as_mut() {
            if !matches!(child.try_wait(), Ok(None)) {
                self.child = None;
            }
        }
        let symbiont = &config.brain.symbiont;
        let facts = Facts {
            brain_is_symbiont: config.brain.kind == BrainKind::Symbiont,
            ours_running: self.child.is_some(),
            port_taken: port_taken(&symbiont.url) || port_taken(&symbiont.api_url),
            project_exists: paths.symbiont().join("symbiont.toml").exists(),
            symbi_found: alwaysbot_audio::program_found("symbi"),
            cli: cli_program(),
        };
        let note = match plan(&facts) {
            Plan::Stop => {
                self.stop();
                None
            }
            Plan::Leave => None,
            Plan::Explain(why) => Some(why),
            Plan::Start(cli) => Some(self.start(&cli, paths)),
        };
        if note.is_some() && note == self.said {
            return None;
        }
        self.said.clone_from(&note);
        note
    }

    fn start(&mut self, cli: &Path, paths: &Paths) -> String {
        let log_path = paths.home.join("symbiont.log");
        // The runtime's messages can quote what was said; owner-only.
        let _ = alwaysbot_core::private::write(&log_path, "");
        let log = match std::fs::File::create(&log_path) {
            Ok(log) => log,
            Err(e) => return format!("Symbiont could not start: {e}"),
        };
        let err = match log.try_clone() {
            Ok(err) => err,
            Err(e) => return format!("Symbiont could not start: {e}"),
        };
        let started = Command::new(cli)
            .args(["symbiont", "up"])
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(err)
            .spawn();
        match started {
            Ok(child) => {
                self.child = Some(child);
                format!(
                    "Starting Symbiont for the bot; it takes a few seconds. Its messages go to {}.",
                    log_path.display()
                )
            }
            Err(e) => format!("Symbiont could not start: {e}"),
        }
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Whether something already listens on the port of `url` on this computer.
fn port_taken(url: &str) -> bool {
    let Some(port) = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .and_then(|authority| authority.rsplit(':').next())
        .and_then(|port| port.parse::<u16>().ok())
    else {
        return false;
    };
    std::net::TcpListener::bind(("127.0.0.1", port)).is_err()
}

/// The `alwaysbot` program: next to this app (as the packages install
/// both), else on PATH.
fn cli_program() -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("alwaysbot")))
        .filter(|path| path.is_file());
    beside
        .or_else(|| alwaysbot_audio::program_found("alwaysbot").then(|| PathBuf::from("alwaysbot")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> Facts {
        Facts {
            brain_is_symbiont: true,
            ours_running: false,
            port_taken: false,
            project_exists: true,
            symbi_found: true,
            cli: Some(PathBuf::from("/usr/bin/alwaysbot")),
        }
    }

    #[test]
    fn it_starts_only_when_everything_is_there() {
        if cfg!(target_os = "linux") {
            assert_eq!(plan(&ready()), Plan::Start("/usr/bin/alwaysbot".into()));
        } else {
            assert!(matches!(plan(&ready()), Plan::Explain(_)));
        }
    }

    #[test]
    fn another_brain_stops_it_and_a_running_one_is_left_alone() {
        let other = Facts {
            brain_is_symbiont: false,
            ..ready()
        };
        assert_eq!(plan(&other), Plan::Stop);
        for running in [
            Facts {
                ours_running: true,
                ..ready()
            },
            Facts {
                port_taken: true,
                ..ready()
            },
        ] {
            assert_eq!(plan(&running), Plan::Leave);
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn what_is_missing_is_said() {
        let say = |facts: Facts| match plan(&facts) {
            Plan::Explain(why) => why,
            other => panic!("{other:?}"),
        };
        assert!(say(Facts {
            symbi_found: false,
            ..ready()
        })
        .contains("not installed"));
        assert!(say(Facts {
            project_exists: false,
            ..ready()
        })
        .contains("symbiont init"));
        assert!(say(Facts {
            cli: None,
            ..ready()
        })
        .contains("alwaysbot symbiont up"));
    }

    #[test]
    fn a_taken_port_is_seen() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(port_taken(&format!("http://127.0.0.1:{port}")));
        assert!(!port_taken("not an address"));
    }
}
