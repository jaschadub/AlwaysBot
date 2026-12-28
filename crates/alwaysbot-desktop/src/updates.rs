//! The daily look for a newer AlwaysBot, and the settings window's part:
//! what is out, a look on demand, and "Download and verify".
//!
//! With `updates.check` on, the app asks api.github.com at most once a day
//! (see `alwaysbot_brain::update`); a version not brought before comes as a
//! quiet envelope from the bot. Downloads happen only when the user asks,
//! go to ~/Downloads and are checked; nothing is installed by the app.

use std::time::Duration;

use alwaysbot_brain::update::{self as fetch, Signature};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::update::{self, Install, UpdateState, Version};
use alwaysbot_core::Config;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::engine::Command;
use crate::Link;

/// How long after the start the first look waits, and how often the app
/// asks itself whether a look is due. The look itself is daily.
const FIRST_LOOK_AFTER: Duration = Duration::from_secs(120);
const WAKE_EVERY: Duration = Duration::from_secs(3600);

/// Starts the daily look in the background.
pub fn watch(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_LOOK_AFTER).await;
        loop {
            look_if_due(&app).await;
            tokio::time::sleep(WAKE_EVERY).await;
        }
    });
}

async fn look_if_due(app: &AppHandle) {
    let Ok(paths) = Paths::discover() else {
        return;
    };
    // Read every time, so turning the look off takes effect at once.
    let Ok(config) = Config::load(&paths.config()) else {
        return;
    };
    match fetch::check_if_due(&paths.home, &config.updates).await {
        Some(Ok(looked)) => {
            let rebuilt = looked.rebuilt();
            if let (Some(release), true) = (looked.newer, looked.news) {
                app.state::<Link>().tell(Command::UpdateOut {
                    version: if rebuilt {
                        format!("{} (a newer build)", release.version)
                    } else {
                        release.version.to_string()
                    },
                    page: release.page,
                });
            }
        }
        Some(Err(e)) => eprintln!("Could not look for a newer AlwaysBot: {e}"),
        None => {}
    }
}

/// What the settings window shows about updates.
#[derive(Debug, Clone, Serialize)]
pub struct UpdateStatus {
    pub current: String,
    /// When the last look was, in local time, if ever.
    pub last_check: Option<String>,
    /// A newer version seen, with its release page.
    pub waiting: Option<String>,
    pub page: Option<String>,
    /// How this copy was installed, in words.
    pub install: String,
    /// Whether "Download and verify" can get a package for it.
    pub downloadable: bool,
}

fn status(paths: &Paths) -> UpdateStatus {
    let state = UpdateState::load(&paths.home);
    let waiting = state.waiting(&Version::current());
    let install = fetch::detect_install();
    UpdateStatus {
        current: update::CURRENT.to_string(),
        last_check: state.last_check.map(|at| {
            let at = at.with_timezone(&chrono::Local);
            format!(
                "{}, {}",
                at.format("%b %-d"),
                alwaysbot_core::hours::time(&at)
            )
        }),
        page: waiting.as_ref().map(update::release_page),
        waiting: waiting.map(|v| v.to_string()),
        downloadable: install != Install::Other,
        install: install.describe().to_string(),
    }
}

#[tauri::command]
pub async fn update_status() -> Result<UpdateStatus, String> {
    let paths = Paths::discover().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || status(&paths))
        .await
        .map_err(|e| e.to_string())
}

/// Looks now, whether or not the daily look is on: the user asked.
#[tauri::command]
pub async fn update_check_now() -> Result<UpdateStatus, String> {
    let (paths, config) = crate::load_config()?;
    fetch::check_now(&paths.home, &config.updates).await?;
    tauri::async_runtime::spawn_blocking(move || status(&paths))
        .await
        .map_err(|e| e.to_string())
}

/// What "Download and verify" did.
#[derive(Debug, Clone, Serialize)]
pub struct Downloaded {
    pub file: Option<String>,
    /// The signature was checked with cosign.
    pub verified: bool,
    /// One or two plain sentences on what happened.
    pub message: String,
    /// The command that installs it, for the user to run.
    pub command: Option<String>,
    pub page: String,
}

/// Downloads the waiting version into ~/Downloads and checks it. Each step
/// reaches the settings window as `update-step`.
#[tauri::command]
pub async fn update_download(app: AppHandle) -> Result<Downloaded, String> {
    let (paths, config) = crate::load_config()?;
    let current = Version::current();
    let release = match UpdateState::load(&paths.home).waiting(&current) {
        Some(version) => fetch::release_of(&version).await?,
        None => fetch::check_now(&paths.home, &config.updates)
            .await?
            .newer
            .ok_or_else(|| format!("AlwaysBot {} is the newest.", update::CURRENT))?,
    };
    let install = tauri::async_runtime::spawn_blocking(fetch::detect_install)
        .await
        .map_err(|e| e.to_string())?;
    if install == Install::Other {
        return Ok(Downloaded {
            file: None,
            verified: false,
            message: format!(
                "This copy did not come from a package, so get version {} from its release page.",
                release.version
            ),
            command: None,
            page: release.page,
        });
    }
    if let Some(command) = fetch::system_update(&install, &release) {
        return Ok(Downloaded {
            file: None,
            verified: false,
            message: format!(
                "AlwaysBot's package source is set up on this computer, so version {} comes \
                 with your system's updates. To get it now, run this in a terminal:",
                release.version
            ),
            command: Some(command.to_string()),
            page: release.page,
        });
    }
    let folder = update::downloads_dir().ok_or("Could not find your Downloads folder.")?;
    let done = fetch::download_and_verify(
        &release,
        &install,
        &folder,
        config.updates.require_signature,
        |step| {
            let _ = app.emit_to("settings", "update-step", step.to_string());
        },
    )
    .await?;
    alwaysbot_core::activity::record(
        &paths,
        update::download_entry(
            &release.version,
            &done.file,
            done.signature == Signature::Verified,
        ),
    );
    let message = match done.signature {
        Signature::Verified => format!(
            "Saved to {}. The checksum matches and the signature checks out: it was built by \
             AlwaysBot's release workflow for v{}.",
            done.file.display(),
            release.version
        ),
        Signature::NotChecked => format!(
            "Saved to {}. The checksum matches SHA256SUMS, but the signature could not be \
             checked because cosign is not installed. {}",
            done.file.display(),
            fetch::COSIGN_HINT
        ),
    };
    Ok(Downloaded {
        file: Some(done.file.display().to_string()),
        verified: done.signature == Signature::Verified,
        message,
        command: done.install_command,
        page: release.page,
    })
}
