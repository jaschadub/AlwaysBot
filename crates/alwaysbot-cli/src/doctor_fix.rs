//! `alwaysbot doctor --fix`: the repairs that are safe to make for the
//! user, each shown and asked about first, and a list of what is left for
//! them to do.
//!
//! Nothing here deletes the user's data. A configuration file is copied
//! aside before it is written again; file modes are only ever narrowed;
//! folders are only created. Big downloads (a model) are marked as such.

use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use alwaysbot_brain::ModelStatus;
use alwaysbot_core::activity::{self, AllowedBy, Entry, Kind};
use alwaysbot_core::config::{validate_model, BrainKind, Config};
use alwaysbot_core::{private, symbiont_env};
use anyhow::{Context, Result};
use chrono::Local;

use crate::doctor;
use crate::paths::Paths;

/// How `--fix` runs.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mode {
    /// Make every repair without asking.
    pub yes: bool,
    /// Only list them.
    pub dry_run: bool,
}

/// One repair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Create a folder (and its parents).
    CreateFolder(PathBuf),
    /// Copy the configuration aside, then write it again with only the
    /// settings this build knows.
    RewriteConfig,
    /// Narrow a file's or folder's mode to this.
    Restrict(PathBuf, u32),
    /// Run `alwaysbot symbiont init`.
    SymbiontInit,
    /// Add the missing tokens to the Symbiont project's `.env`, as
    /// `symbiont init` does.
    SymbiontTokens,
    /// `ollama pull <model>`.
    OllamaPull(String),
    /// Start the stopped container that holds the speech server:
    /// `<runtime> start <name>`.
    StartContainer { runtime: String, name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    /// What is wrong and what the fix does, in one line.
    pub what: String,
    pub action: Action,
    /// A large download; said plainly when asking.
    pub big: bool,
}

/// What `--fix` would do, and what it cannot.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub fixes: Vec<Fix>,
    /// Things only the user can do, with the command to do it.
    pub needs_you: Vec<String>,
}

/// What was found out about this computer, apart from AlwaysBot's files.
#[derive(Debug, Default, Clone)]
pub struct Facts {
    /// Symbiont does not run on this system.
    pub symbiont_unavailable: bool,
    pub symbi_installed: bool,
    pub ollama_installed: bool,
    /// The direct brain's Ollama has no such model.
    pub missing_ollama_model: Option<String>,
    /// Another `alwaysbot` that comes before this one on the PATH, with
    /// its version if it said.
    pub earlier_on_path: Option<(PathBuf, Option<String>)>,
    /// A Wayland session without the gtk-layer-shell library.
    pub layer_shell_missing: bool,
    pub piper_installed: bool,
    /// The system's own voice speaks when Piper cannot (`say` on a Mac,
    /// `espeak-ng` on Linux).
    pub system_voice: bool,
    /// The speech server does not answer and its Kokoro container is
    /// stopped: the program that runs containers and the container's name.
    pub stopped_speech_server: Option<(String, String)>,
}

fn add(plan: &mut Plan, what: String, action: Action) {
    plan.fixes.push(Fix {
        what,
        action,
        big: false,
    });
}

/// Works out the repairs. Reads only AlwaysBot's own files and `facts`.
pub fn plan(paths: &Paths, config: &Config, unknown: &[String], facts: &Facts) -> Plan {
    let mut plan = Plan::default();

    if !paths.home.is_dir() {
        add(
            &mut plan,
            format!(
                "AlwaysBot's folder {} is missing; create it",
                paths.home.display()
            ),
            Action::CreateFolder(paths.home.clone()),
        );
    }
    let models = paths.home.join("models");
    let uses_default_models =
        config.voice.stt_model.is_none() || config.voice.voice_model.is_none();
    if uses_default_models && !models.is_dir() {
        add(
            &mut plan,
            format!(
                "the folder for voice models {} is missing; create it",
                models.display()
            ),
            Action::CreateFolder(models),
        );
    }

    let config_text = std::fs::read_to_string(paths.config()).unwrap_or_default();
    let stale = config_text.contains("--append-system-prompt");
    if !unknown.is_empty() || stale {
        let mut why = Vec::new();
        if !unknown.is_empty() {
            why.push(format!(
                "settings this version does not know ({})",
                unknown.join(", ")
            ));
        }
        if stale {
            why.push("an old Claude Code command".to_string());
        }
        add(
            &mut plan,
            format!(
                "config.toml has {}; keep a copy beside it and write it again without them",
                why.join(" and ")
            ),
            Action::RewriteConfig,
        );
    }

    for loose in loose_permissions(paths) {
        add(
            &mut plan,
            format!("{}; make it yours only ({:o})", loose.what(), loose.wanted),
            Action::Restrict(loose.path, loose.wanted),
        );
    }

    let symbiont_dir = paths.symbiont();

    let uses_symbiont = config.brain.kind == BrainKind::Symbiont
        || config.brain.fallback == Some(BrainKind::Symbiont);
    if uses_symbiont && facts.symbiont_unavailable {
        plan.needs_you.push(format!(
            "{}, so the bot cannot answer with it. {}",
            alwaysbot_core::symbiont_setup::UNAVAILABLE,
            alwaysbot_core::symbiont_setup::INSTEAD
        ));
    } else if uses_symbiont {
        let symbiont = &config.brain.symbiont;
        if !symbiont_dir.join("symbiont.toml").exists() {
            if facts.symbi_installed {
                add(
                    &mut plan,
                    "there is no Symbiont project yet; run `alwaysbot symbiont init`".to_string(),
                    Action::SymbiontInit,
                );
            } else {
                plan.needs_you.push(format!(
                    "{}, then run `alwaysbot doctor --fix` again to set up its project",
                    alwaysbot_core::symbiont_setup::INSTALL
                ));
            }
        } else {
            let file = symbiont_env::read(&symbiont_env::env_file(&symbiont_dir));
            let has = |key: &str| file.get(key).is_some_and(|v| !v.is_empty());
            if !has(&symbiont.token_env) || !has(symbiont_env::API_TOKEN) {
                add(
                    &mut plan,
                    "the Symbiont project's .env has no tokens; create them as \
                     `alwaysbot symbiont init` does"
                        .to_string(),
                    Action::SymbiontTokens,
                );
            }
        }
    }

    if let Some(model) = &facts.missing_ollama_model {
        if facts.ollama_installed {
            plan.fixes.push(Fix {
                what: format!(
                    "Ollama does not have the model {model} yet; download it with \
                     `ollama pull {model}` (several gigabytes)"
                ),
                action: Action::OllamaPull(model.clone()),
                big: true,
            });
        } else {
            plan.needs_you
                .push(format!("download the model {model}: `ollama pull {model}`"));
        }
    }

    if let Some((path, version)) = &facts.earlier_on_path {
        let version = version
            .as_deref()
            .map(|v| format!(" ({v})"))
            .unwrap_or_default();
        plan.needs_you.push(format!(
            "another alwaysbot{version} at {} comes first on your PATH, so typing `alwaysbot` \
             runs that one; remove it (for one from `cargo install`: `cargo uninstall alwaysbot`) \
             or put {} first",
            path.display(),
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "this one's folder".to_string())
        ));
    }

    if facts.layer_shell_missing {
        plan.needs_you.push(
            "pet mode on Wayland needs gtk-layer-shell: `sudo apt install libgtk-layer-shell0`"
                .to_string(),
        );
    }
    if let Some((runtime, name)) = &facts.stopped_speech_server {
        if !config.voice.text_only {
            add(
                &mut plan,
                format!(
                    "the speech server that speaks replies (Kokoro) is stopped; start it with \
                     `{runtime} start {name}`"
                ),
                Action::StartContainer {
                    runtime: runtime.clone(),
                    name: name.clone(),
                },
            );
        }
    }
    if !config.voice.text_only {
        let stt = paths.stt_model(config);
        if !stt.exists() {
            plan.needs_you.push(format!(
                "voice needs a Whisper model at {}; see https://docs.alwaysbot.org/voice/ for which \
                 one and where to get it",
                stt.display()
            ));
        } else if !paths.wake_model(config).exists() {
            plan.needs_you
                .push("hands-free voice needs a wake word: `alwaysbot wake train`".to_string());
        }
        let voice_file = paths.voice_model(config).exists();
        if !facts.piper_installed && !facts.system_voice && facts.stopped_speech_server.is_none() {
            plan.needs_you.push(if voice_file {
                format!(
                    "spoken replies: the Piper voice is downloaded, but the `piper` program \
                     that speaks it is not installed: Settings, Voice in the app downloads it where \
                     it can, or `{}`",
                    alwaysbot_audio::piper_install()
                )
            } else {
                "spoken replies need a voice: Piper and a voice, or Kokoro on a speech server \
                 (see https://docs.alwaysbot.org/voice/)"
                    .to_string()
            });
        }
    }
    plan
}

/// A file or folder of AlwaysBot's that others can reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loose {
    pub path: PathBuf,
    /// Its mode now.
    pub mode: u32,
    /// The mode it should have.
    pub wanted: u32,
}

impl Loose {
    /// What is wrong, in a few words.
    pub fn what(&self) -> String {
        format!(
            "{} can be read by others (mode {:o})",
            self.path.display(),
            self.mode
        )
    }
}

/// AlwaysBot's folder and the files in it that hold the user's words,
/// settings or secrets, where they let anyone but the owner in. Plain
/// `doctor` lists these and `doctor --fix` narrows them.
pub fn loose_permissions(paths: &Paths) -> Vec<Loose> {
    let symbiont_dir = paths.symbiont();
    let mut wanted = vec![
        (paths.home.clone(), 0o700),
        (paths.config(), 0o600),
        (paths.dnd(), 0o600),
        (paths.activity(), 0o600),
        (paths.reminders(), 0o600),
        (paths.standing_answers(), 0o600),
        (alwaysbot_core::links::Links::path(paths), 0o600),
        (paths.home.join("watches.json"), 0o600),
        (paths.home.join("brief.json"), 0o600),
        (paths.home.join("bridge.json"), 0o600),
        (paths.mic(), 0o600),
        (paths.home.join("keys.env"), 0o600),
        (paths.home.join("symbiont.log"), 0o600),
        (paths.home.join("characters"), 0o700),
        (paths.home.join("backups"), 0o700),
        (symbiont_dir.clone(), 0o700),
    ];
    for database in [paths.memory(), paths.notes_index()] {
        for suffix in std::iter::once("").chain(private::SQLITE_SIDECARS) {
            wanted.push((private::sidecar(&database, suffix), 0o600));
        }
    }
    wanted.push((symbiont_env::env_file(&symbiont_dir), 0o600));
    wanted.push((symbiont_dir.join(".symbiont"), 0o700));
    wanted
        .into_iter()
        .filter_map(|(path, wanted)| {
            open_mode(&path, wanted).map(|mode| Loose { path, mode, wanted })
        })
        .collect()
}

/// The file's mode when it allows more than `wanted`; `None` when it does
/// not exist or is already as narrow.
#[cfg(unix)]
fn open_mode(path: &Path, wanted: u32) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path).ok()?.permissions().mode() & 0o777;
    (mode & !wanted != 0).then_some(mode)
}

#[cfg(not(unix))]
fn open_mode(_path: &Path, _wanted: u32) -> Option<u32> {
    None
}

/// Makes one repair. Returns what changed, in one line.
pub fn apply(fix: &Fix, paths: &Paths, config: &Config) -> Result<String> {
    match &fix.action {
        Action::CreateFolder(path) => {
            // AlwaysBot's own folders are created owner-only.
            private::create_folder(path)
                .with_context(|| format!("could not create {}", path.display()))?;
            Ok(format!("created {}", path.display()))
        }
        Action::RewriteConfig => {
            let path = paths.config();
            let backup = backup_name(&path);
            // The copy is made by renaming, so the new file starts empty and
            // nothing unknown is carried over into it.
            std::fs::rename(&path, &backup)
                .with_context(|| format!("could not move {} aside", path.display()))?;
            if let Err(e) = config.save(&path) {
                let _ = std::fs::rename(&backup, &path);
                return Err(e).context("could not write config.toml again; it is unchanged");
            }
            Ok(format!(
                "wrote {} again; the old one is {}",
                path.display(),
                backup.display()
            ))
        }
        Action::Restrict(path, mode) => {
            restrict(path, *mode)?;
            Ok(format!("{} is now mode {mode:o}", path.display()))
        }
        Action::SymbiontInit => {
            let exe = std::env::current_exe().context("could not find this program")?;
            let status = Command::new(exe)
                .args(["symbiont", "init"])
                .status()
                .context("could not run `alwaysbot symbiont init`")?;
            anyhow::ensure!(status.success(), "`alwaysbot symbiont init` did not finish");
            Ok("set up the Symbiont project".to_string())
        }
        Action::SymbiontTokens => {
            let prepared = crate::runtime::prepare(&paths.symbiont(), config)?;
            Ok(if prepared.lines.is_empty() {
                "the Symbiont project's .env was already complete".to_string()
            } else {
                prepared.lines.join("; ")
            })
        }
        Action::OllamaPull(model) => {
            validate_model(model)?;
            let status = Command::new("ollama")
                .args(["pull", model])
                .status()
                .context("could not run ollama")?;
            anyhow::ensure!(status.success(), "`ollama pull {model}` did not finish");
            Ok(format!("downloaded {model}"))
        }
        Action::StartContainer { runtime, name } => {
            anyhow::ensure!(
                matches!(runtime.as_str(), "docker" | "podman"),
                "only docker or podman start containers here"
            );
            let status = Command::new(runtime)
                .args(["start", "--", name])
                .stdout(Stdio::null())
                .status()
                .with_context(|| format!("could not run {runtime}"))?;
            anyhow::ensure!(status.success(), "`{runtime} start {name}` did not finish");
            Ok(format!(
                "started the speech server ({name}); a running AlwaysBot speaks again \
                 within a few seconds"
            ))
        }
    }
}

/// The activity log's entry for a repair that was made: what changed, as
/// [`apply`] says it, and whether the user said yes to it or to all of
/// them at once (`--yes`).
fn logged(changed: &str, all_at_once: bool) -> Entry {
    Entry::new(Kind::Setup, format!("doctor --fix: {changed}")).allowed_by(if all_at_once {
        AllowedBy::YouAsked
    } else {
        AllowedBy::YouOnce
    })
}

/// `config.toml.bak-20261210-153000`, or with a number when that exists.
fn backup_name(path: &Path) -> PathBuf {
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config.toml".to_string());
    let mut backup = path.with_file_name(format!("{name}.bak-{stamp}"));
    let mut n = 1;
    while backup.exists() {
        backup = path.with_file_name(format!("{name}.bak-{stamp}-{n}"));
        n += 1;
    }
    backup
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let now = std::fs::metadata(path)?.permissions().mode() & 0o777;
    // Only ever take permissions away.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(now & mode))
        .with_context(|| format!("could not change {}", path.display()))
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

/// Finds out what `plan` needs to know about this computer.
pub async fn gather(paths: &Paths, config: &Config) -> Facts {
    let direct = &config.brain.direct;
    let uses_direct =
        config.brain.kind == BrainKind::Direct || config.brain.fallback == Some(BrainKind::Direct);
    let missing_ollama_model = if uses_direct
        && doctor::is_ollama(&direct.base_url)
        && doctor::listening(&direct.base_url)
        && validate_model(&direct.model).is_ok()
    {
        match alwaysbot_brain::model_status(direct).await {
            ModelStatus::Missing { .. } => Some(direct.model.clone()),
            _ => None,
        }
    } else {
        None
    };
    Facts {
        symbiont_unavailable: !alwaysbot_core::symbiont_setup::supported(),
        symbi_installed: doctor::installed("symbi"),
        ollama_installed: doctor::installed("ollama"),
        missing_ollama_model,
        earlier_on_path: earlier_on_path(),
        layer_shell_missing: layer_shell_missing(),
        piper_installed: alwaysbot_audio::piper_app::installed(paths, config),
        system_voice: config.voice.system_voice
            && config.voice.engine == alwaysbot_core::config::VoiceEngine::Auto
            && alwaysbot_audio::SystemVoice::find().is_some(),
        stopped_speech_server: (config.voice.engine != alwaysbot_core::config::VoiceEngine::Piper
            && !alwaysbot_audio::server::reachable(&config.voice.server))
        .then(|| alwaysbot_audio::server::stopped_container(&config.voice.server))
        .flatten(),
    }
}

/// The first `alwaysbot` on the PATH, when it is not this program.
fn earlier_on_path() -> Option<(PathBuf, Option<String>)> {
    let this = std::env::current_exe().ok()?.canonicalize().ok()?;
    let first = first_on_path("alwaysbot", &std::env::var_os("PATH")?)?;
    if first.canonicalize().ok()? == this {
        return None;
    }
    let version = Command::new(&first)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    Some((first, version))
}

/// The first executable called `name` in a PATH value.
fn first_on_path(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    std::env::split_paths(path)
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// A Wayland session without the gtk-layer-shell library, which pet mode
/// needs there. Only Linux has either; the Mac port checks its own needs
/// (with Homebrew hints) beside this.
#[cfg(target_os = "linux")]
fn layer_shell_missing() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some() && !layer_shell_installed()
}

#[cfg(not(target_os = "linux"))]
fn layer_shell_missing() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn layer_shell_installed() -> bool {
    [
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
        "/usr/lib64",
        "/usr/lib",
        "/usr/local/lib",
    ]
    .iter()
    .any(|dir| Path::new(dir).join("libgtk-layer-shell.so.0").exists())
}

/// Asks a yes or no question on the terminal; no answer is no.
fn confirm(question: &str) -> bool {
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().lock().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// `alwaysbot doctor --fix`.
pub async fn run(paths: &Paths, config: &Config, unknown: &[String], mode: Mode) -> Result<()> {
    let facts = gather(paths, config).await;
    let plan = plan(paths, config, unknown, &facts);
    if plan.fixes.is_empty() {
        println!("Nothing to repair.");
    } else if mode.dry_run {
        println!("These repairs would be made (nothing is changed now):");
        for fix in &plan.fixes {
            println!("  - {}", fix.what);
        }
    } else {
        if !mode.yes && !std::io::stdin().is_terminal() {
            println!(
                "No terminal to ask on; use --yes to make every repair, or --dry-run to list them."
            );
        }
        let mut changed = Vec::new();
        let mut skipped = 0;
        for fix in &plan.fixes {
            println!("- {}", fix.what);
            let question = if fix.big {
                "This is a large download. Go ahead?"
            } else {
                "Fix it?"
            };
            if !mode.yes && !confirm(question) {
                skipped += 1;
                continue;
            }
            match apply(fix, paths, config) {
                Ok(line) => {
                    println!("  done: {line}");
                    activity::record(paths, logged(&line, mode.yes));
                    changed.push(line);
                }
                Err(e) => println!("  could not fix it: {e:#}"),
            }
        }
        println!();
        if changed.is_empty() {
            println!("Nothing was changed.");
        } else {
            println!("Changed:");
            for line in &changed {
                println!("  - {line}");
            }
        }
        if skipped > 0 {
            println!("{skipped} repair(s) skipped.");
        }
    }
    if !plan.needs_you.is_empty() {
        println!("\nStill up to you:");
        for line in &plan.needs_you {
            println!("  - {line}");
        }
    }
    println!("\n`alwaysbot doctor` shows how everything stands now.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().join("alwaysbot"),
        };
        (dir, paths)
    }

    fn actions(plan: &Plan) -> Vec<&Action> {
        plan.fixes.iter().map(|fix| &fix.action).collect()
    }

    fn direct() -> Config {
        let mut config = Config::default();
        config.brain.kind = BrainKind::Direct;
        config.voice.text_only = true;
        config
    }

    #[test]
    fn a_missing_home_and_models_folder_are_created() {
        let (_dir, paths) = home();
        let plan = plan(&paths, &direct(), &[], &Facts::default());
        assert_eq!(
            actions(&plan),
            [
                &Action::CreateFolder(paths.home.clone()),
                &Action::CreateFolder(paths.home.join("models"))
            ]
        );
        for fix in &plan.fixes {
            apply(fix, &paths, &direct()).unwrap();
        }
        assert!(paths.home.join("models").is_dir());
        let again = super::plan(&paths, &direct(), &[], &Facts::default());
        assert!(again.fixes.is_empty(), "{again:?}");
    }

    #[test]
    fn a_config_with_unknown_settings_is_kept_aside_and_written_again() {
        let (_dir, paths) = home();
        private::create_folder(&paths.home.join("models")).unwrap();
        let text = "[bot]\nname = \"Pixel\"\nfrom_the_future = 3\n\n[brain]\nkind = \"direct\"\n";
        private::write(&paths.config(), text).unwrap();
        let (config, unknown) = Config::load_reporting(&paths.config()).unwrap();
        assert_eq!(unknown, ["bot.from_the_future"]);
        let plan = plan(&paths, &config, &unknown, &Facts::default());
        assert_eq!(actions(&plan), [&Action::RewriteConfig]);
        let line = apply(&plan.fixes[0], &paths, &config).unwrap();
        assert!(line.contains(".bak-"), "{line}");
        let (again, unknown) = Config::load_reporting(&paths.config()).unwrap();
        assert!(unknown.is_empty());
        assert_eq!(again.bot.name, "Pixel");
        let kept: Vec<_> = std::fs::read_dir(&paths.home)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("config.toml.bak-")
            })
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read_to_string(kept[0].path()).unwrap(), text);
    }

    #[cfg(unix)]
    #[test]
    fn secret_files_open_to_others_are_narrowed_and_never_widened() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, paths) = home();
        private::create_folder(&paths.home.join("models")).unwrap();
        std::fs::write(paths.memory(), b"").unwrap();
        std::fs::set_permissions(paths.memory(), std::fs::Permissions::from_mode(0o644)).unwrap();
        let plan = plan(&paths, &direct(), &[], &Facts::default());
        assert_eq!(actions(&plan), [&Action::Restrict(paths.memory(), 0o600)]);
        apply(&plan.fixes[0], &paths, &direct()).unwrap();
        let mode = std::fs::metadata(paths.memory())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        std::fs::set_permissions(paths.memory(), std::fs::Permissions::from_mode(0o400)).unwrap();
        assert!(super::plan(&paths, &direct(), &[], &Facts::default())
            .fixes
            .is_empty());
        restrict(&paths.memory(), 0o600).unwrap();
        let mode = std::fs::metadata(paths.memory())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o400, "a narrower mode stays");
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_settings_and_both_databases_are_checked() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, paths) = home();
        let open = |path: &Path, mode: u32| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        std::fs::create_dir_all(paths.home.join("models")).unwrap();
        open(&paths.home, 0o755);
        let index_wal = private::sidecar(&paths.notes_index(), "-wal");
        for file in [
            paths.config(),
            paths.dnd(),
            paths.reminders(),
            paths.memory(),
            paths.notes_index(),
            index_wal.clone(),
        ] {
            std::fs::write(&file, b"").unwrap();
            open(&file, 0o644);
        }
        let found: Vec<_> = loose_permissions(&paths)
            .into_iter()
            .map(|l| (l.path, l.mode, l.wanted))
            .collect();
        assert_eq!(
            found,
            [
                (paths.home.clone(), 0o755, 0o700),
                (paths.config(), 0o644, 0o600),
                (paths.dnd(), 0o644, 0o600),
                (paths.reminders(), 0o644, 0o600),
                (paths.memory(), 0o644, 0o600),
                (paths.notes_index(), 0o644, 0o600),
                (index_wal, 0o644, 0o600),
            ]
        );
        let plan = plan(&paths, &direct(), &[], &Facts::default());
        assert_eq!(plan.fixes.len(), found.len());
        for fix in &plan.fixes {
            apply(fix, &paths, &direct()).unwrap();
        }
        assert!(loose_permissions(&paths).is_empty());
        assert!(super::plan(&paths, &direct(), &[], &Facts::default())
            .fixes
            .is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn what_alwaysbot_creates_is_not_reported() {
        let (_dir, paths) = home();
        let mut config = direct();
        config.bot.name = "Pixel".to_string();
        config.save(&paths.config()).unwrap();
        alwaysbot_core::dnd::DndSwitch::default()
            .save(&paths.dnd())
            .unwrap();
        drop(alwaysbot_core::Memory::open(&paths.memory()).unwrap());
        drop(alwaysbot_core::notes::index::NoteIndex::open(&paths.notes_index()).unwrap());
        alwaysbot_core::reminders::Reminders::default()
            .save(&paths.reminders())
            .unwrap();
        alwaysbot_core::mic::MicSwitch::default()
            .save(&paths.mic())
            .unwrap();
        assert_eq!(loose_permissions(&paths), []);
    }

    #[test]
    fn symbiont_gets_its_project_or_its_tokens() {
        let (_dir, paths) = home();
        private::create_folder(&paths.home.join("models")).unwrap();
        let mut config = direct();
        config.brain.kind = BrainKind::Symbiont;
        let installed = Facts {
            symbi_installed: true,
            ..Facts::default()
        };
        assert_eq!(
            actions(&plan(&paths, &config, &[], &installed)),
            [&Action::SymbiontInit]
        );
        let without = plan(&paths, &config, &[], &Facts::default());
        assert!(without.fixes.is_empty());
        assert!(without.needs_you[0].contains("cargo install symbi"));

        private::create_folder(&paths.symbiont()).unwrap();
        std::fs::write(paths.symbiont().join("symbiont.toml"), "").unwrap();
        let plan = plan(&paths, &config, &[], &installed);
        assert_eq!(actions(&plan), [&Action::SymbiontTokens]);
        apply(&plan.fixes[0], &paths, &config).unwrap();
        let env = symbiont_env::read(&symbiont_env::env_file(&paths.symbiont()));
        assert!(env.contains_key(symbiont_env::API_TOKEN));
        assert!(super::plan(&paths, &config, &[], &installed)
            .fixes
            .is_empty());

        // Where Symbiont does not run, nothing is set up and another brain
        // is suggested.
        let elsewhere = Facts {
            symbiont_unavailable: true,
            symbi_installed: true,
            ..Facts::default()
        };
        std::fs::remove_file(paths.symbiont().join("symbiont.toml")).unwrap();
        let plan = super::plan(&paths, &config, &[], &elsewhere);
        assert!(plan.fixes.is_empty());
        assert!(plan.needs_you[0].contains("not available on this system"));
        assert!(!plan.needs_you[0].contains("symbiont init"));
    }

    #[test]
    fn a_missing_model_is_a_big_download_asked_about_and_a_stale_program_is_pointed_out() {
        let (_dir, paths) = home();
        private::create_folder(&paths.home.join("models")).unwrap();
        let facts = Facts {
            ollama_installed: true,
            missing_ollama_model: Some("gemma4:12b".to_string()),
            earlier_on_path: Some((
                "/usr/local/bin/alwaysbot".into(),
                Some("alwaysbot 0.3.0".into()),
            )),
            layer_shell_missing: true,
            ..Facts::default()
        };
        let plan = plan(&paths, &direct(), &[], &facts);
        assert_eq!(
            actions(&plan),
            [&Action::OllamaPull("gemma4:12b".to_string())]
        );
        assert!(plan.fixes[0].big);
        assert!(plan
            .needs_you
            .iter()
            .any(|l| l.contains("/usr/local/bin/alwaysbot") && l.contains("0.3.0")));
        assert!(plan
            .needs_you
            .iter()
            .any(|l| l.contains("sudo apt install libgtk-layer-shell0")));
    }

    #[test]
    fn a_piper_voice_without_the_program_says_how_to_install_it() {
        let (_dir, paths) = home();
        private::create_folder(&paths.home.join("models")).unwrap();
        let mut config = direct();
        config.voice.text_only = false;
        std::fs::write(paths.stt_model(&config), b"x").unwrap();
        std::fs::write(paths.voice_model(&config), b"x").unwrap();
        let plan = plan(&paths, &config, &[], &Facts::default());
        assert!(
            plan.needs_you
                .iter()
                .any(|l| l.contains("downloaded") && l.contains("pipx install piper-tts")),
            "{:?}",
            plan.needs_you
        );
        // The system's own voice already speaks: nothing to do.
        let facts = Facts {
            system_voice: true,
            ..Facts::default()
        };
        let plan = super::plan(&paths, &config, &[], &facts);
        assert!(!plan.needs_you.iter().any(|l| l.contains("spoken replies")));
    }

    #[test]
    fn a_repair_is_logged_with_what_changed_and_who_allowed_it() {
        let (_dir, paths) = home();
        let fix = Fix {
            what: "make the folder".to_string(),
            action: Action::CreateFolder(paths.home.clone()),
            big: false,
        };
        let line = apply(&fix, &paths, &direct()).unwrap();
        activity::record(&paths, logged(&line, false));
        activity::record(&paths, logged(&line, true));
        let log = activity::read_in(&paths.home);
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].entry.kind, Kind::Setup);
        assert!(log[0].entry.what.starts_with("doctor --fix: created "));
        assert_eq!(log[0].entry.allowed_by, AllowedBy::YouOnce);
        assert_eq!(log[1].entry.allowed_by, AllowedBy::YouAsked);
    }

    #[cfg(unix)]
    #[test]
    fn the_first_program_on_the_path_is_found() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("alwaysbot"), "").unwrap();
        std::fs::write(b.join("alwaysbot"), "").unwrap();
        std::fs::set_permissions(b.join("alwaysbot"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        let path = std::env::join_paths([&a, &b]).unwrap();
        assert_eq!(first_on_path("alwaysbot", &path), Some(b.join("alwaysbot")));
    }
}
