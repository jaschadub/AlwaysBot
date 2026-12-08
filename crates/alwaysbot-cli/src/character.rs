//! `alwaysbot character`: list, check and choose the pet's character packs.

use std::path::Path;

use alwaysbot_core::character::{self, Pack};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;
use anyhow::{bail, Result};

/// Prints the packs to choose from, marking the chosen one.
pub fn list(paths: &Paths, config: &Config) {
    let (packs, broken) = character::available(paths);
    for pack in &packs {
        let chosen = if pack.id == config.bot.character {
            "* "
        } else {
            "  "
        };
        let mine = if pack.built_in { "" } else { ", yours" };
        let manifest = &pack.manifest;
        println!("{chosen}{} ({}{mine})", pack.id, manifest.name);
        if !manifest.description.is_empty() {
            println!("    {}", manifest.description);
        }
        println!("    by {}, {}", manifest.author, manifest.license);
    }
    if !packs.iter().any(|pack| pack.id == config.bot.character) {
        println!(
            "\n\"{}\" is chosen but missing, so the {} shows instead.",
            config.bot.character,
            character::DEFAULT
        );
    }
    for pack in broken {
        println!("\nLeft out, {}:", pack.folder.display());
        for problem in pack.problems.0 {
            println!("  - {problem}");
        }
    }
    println!(
        "\nYour own packs go in {}. Choose one with `alwaysbot character use <name>`.",
        character::user_folder(paths).display()
    );
}

/// Checks a pack folder the way AlwaysBot will when it loads it. Returns
/// whether it passed.
pub fn check(folder: &Path) -> bool {
    match Pack::load(folder) {
        Ok(pack) => {
            let manifest = &pack.manifest;
            println!(
                "{} passes: \"{}\", {}x{} pixels, {} parts.",
                folder.display(),
                manifest.name,
                manifest.width,
                manifest.height,
                manifest.parts.len()
            );
            if !pack.moves.moves.is_empty() {
                let names: Vec<_> = pack.moves.moves.iter().map(|m| m.name.as_str()).collect();
                println!("Its own moves: {}.", names.join(", "));
            }
            let unused = pack.unused(folder);
            if !unused.is_empty() {
                println!(
                    "Not used by {} and left out of the pack: {}",
                    character::MANIFEST,
                    unused.join(", ")
                );
            }
            true
        }
        Err(problems) => {
            println!("{} does not pass:", folder.display());
            for problem in problems.0 {
                println!("  - {problem}");
            }
            false
        }
    }
}

/// The page, style sheets and scripts the preview is made of.
const PAGE: &str = include_str!("preview/page.html");
const STYLES: [&str; 2] = [
    include_str!("../../alwaysbot-desktop/ui/style.css"),
    include_str!("../../alwaysbot-desktop/ui/pet.css"),
];
const BUILDER: &str = include_str!("../../alwaysbot-desktop/ui/character.js");

/// A page that shows a pack the way the pet window does, in one file, to
/// open in a browser.
pub fn preview_page(pack: &Pack) -> Result<String> {
    let spec = serde_json::to_string(&pack.spec())?;
    // The pack's text goes inside a script; it must not be able to end it.
    let spec = spec.replace("</", "<\\/").replace("<!--", "<\\!--");
    Ok(PAGE
        .replace("/*STYLE*/", &STYLES.join("\n"))
        .replace("/*SCRIPT*/", BUILDER)
        .replace("/*SPEC*/", &spec))
}

/// Writes the preview page for the pack in `folder`.
pub fn preview(folder: &Path, out: &Path) -> Result<bool> {
    let pack = match Pack::load(folder) {
        Ok(pack) => pack,
        Err(problems) => {
            println!("{} does not pass:", folder.display());
            for problem in problems.0 {
                println!("  - {problem}");
            }
            return Ok(false);
        }
    };
    std::fs::write(out, preview_page(&pack)?)?;
    println!(
        "Open {} in a browser to see \"{}\".",
        out.display(),
        pack.manifest.name
    );
    Ok(true)
}

/// Chooses the pack the pet wears.
pub fn choose(paths: &Paths, config: &mut Config, id: &str) -> Result<()> {
    let (packs, broken) = character::available(paths);
    let Some(pack) = packs.iter().find(|pack| pack.id == id) else {
        if let Some(pack) = broken.iter().find(|pack| pack.folder.ends_with(id)) {
            bail!(
                "\"{id}\" does not pass its checks:\n{}\nRun `alwaysbot character check {}` after fixing it",
                pack.problems,
                pack.folder.display()
            );
        }
        bail!("there is no character called \"{id}\"; `alwaysbot character list` shows them");
    };
    config.bot.character = pack.id.clone();
    config.save(&paths.config())?;
    println!(
        "The pet is now {}. Restart alwaysbot-desktop to see it, or choose it in the settings window.",
        pack.manifest.name
    );
    Ok(())
}

/// Prints the folder for the user's own packs, making it first.
pub fn folder(paths: &Paths) -> Result<()> {
    let folder = character::user_folder(paths);
    std::fs::create_dir_all(&folder)?;
    println!("{}", folder.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_page_holds_the_pack_and_cannot_be_broken_out_of() {
        let ferris = character::built_in()
            .into_iter()
            .find(|pack| pack.id == "ferris")
            .expect("ferris ships");
        let page = preview_page(&ferris).expect("page");
        assert!(page.contains("window.SPEC = {"));
        assert!(page.contains("AlwaysBotCharacter"));
        assert!(page.contains("@keyframes swing"));
        assert!(!page.contains("/*SPEC*/"));

        let mut sneaky = ferris.clone();
        sneaky.manifest.name = "</script><script>alert(1)</script>".to_string();
        let page = preview_page(&sneaky).expect("page");
        assert!(!page.contains("</script><script>alert(1)"));
    }
}
