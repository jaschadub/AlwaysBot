//! `alwaysbot update check` and `alwaysbot update download`.

use alwaysbot_brain::update::{self as fetch, Signature};
use alwaysbot_core::update::{self, Install, UpdateState, Version};
use alwaysbot_core::Config;
use anyhow::{bail, Result};

use crate::paths::Paths;

/// Looks for a newer release now, whatever the daily look's setting.
pub async fn check(paths: &Paths, config: &Config) -> Result<()> {
    println!(
        "Asking api.github.com for releases ({} channel)…",
        config.updates.channel.as_str()
    );
    let looked = fetch::check_now(&paths.home, &config.updates)
        .await
        .map_err(anyhow::Error::msg)?;
    let rebuilt = looked.rebuilt();
    match looked.newer {
        Some(release) => {
            if rebuilt {
                println!(
                    "A newer build of AlwaysBot {} is out (you have {}).",
                    release.version,
                    alwaysbot_core::build_info::LONG_VERSION
                );
            } else {
                println!(
                    "Version {} is out (you have {}).",
                    release.version,
                    update::CURRENT
                );
            }
            println!("Release notes: {}", release.page);
            println!("`alwaysbot update download` gets it and checks it; nothing is installed by itself.");
        }
        None => println!("AlwaysBot {} is the newest.", update::CURRENT),
    }
    if !config.updates.check {
        println!("(The daily look is off: updates.check = false.)");
    }
    Ok(())
}

/// Downloads the newest release into ~/Downloads and checks it.
pub async fn download(paths: &Paths, config: &Config) -> Result<()> {
    let current = Version::current();
    let release = match UpdateState::load(&paths.home).waiting(&current) {
        Some(version) => fetch::release_of(&version)
            .await
            .map_err(anyhow::Error::msg)?,
        None => {
            let looked = fetch::check_now(&paths.home, &config.updates)
                .await
                .map_err(anyhow::Error::msg)?;
            match looked.newer {
                Some(release) => release,
                None => {
                    println!(
                        "AlwaysBot {} is the newest; nothing to download.",
                        update::CURRENT
                    );
                    return Ok(());
                }
            }
        }
    };
    let install = fetch::detect_install();
    println!(
        "Version {} is out. This AlwaysBot came from {}.",
        release.version,
        install.describe()
    );
    if install == Install::Other {
        println!(
            "Get the new version from its release page: {}\n\
             See https://docs.alwaysbot.org/install/#checking-a-download to check it before \
             installing.",
            release.page
        );
        return Ok(());
    }
    if let Some(command) = fetch::system_update(&install, &release) {
        println!(
            "AlwaysBot's package source is set up on this computer, so it comes with your \
             system's updates. To get it now, run:\n\n    {command}\n"
        );
        println!("Release notes: {}", release.page);
        return Ok(());
    }
    let Some(folder) = update::downloads_dir() else {
        bail!("could not find your Downloads folder");
    };
    let done = fetch::download_and_verify(
        &release,
        &install,
        &folder,
        config.updates.require_signature,
        |step| println!("{step}"),
    )
    .await
    .map_err(anyhow::Error::msg)?;
    println!("Saved {}", done.file.display());
    alwaysbot_core::activity::record(
        paths,
        update::download_entry(
            &release.version,
            &done.file,
            done.signature == Signature::Verified,
        ),
    );
    match done.signature {
        Signature::Verified => println!(
            "The checksum matches SHA256SUMS and the signature checks out: it was built by \
             AlwaysBot's release workflow for v{}.",
            release.version
        ),
        Signature::NotChecked => {
            println!(
                "The checksum matches SHA256SUMS, but the signature could not be checked \
                 because cosign is not installed."
            );
            println!("{}", fetch::COSIGN_HINT);
        }
    }
    if let Some(command) = done.install_command {
        println!("To install it, run:\n\n    {command}\n");
    }
    println!("Release notes: {}", release.page);
    Ok(())
}
