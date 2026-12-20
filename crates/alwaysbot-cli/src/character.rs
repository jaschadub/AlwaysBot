//! `alwaysbot character`: list, check and choose the pet's character packs.

use std::io::Write as _;
use std::path::Path;

use alwaysbot_brain::store::StoreClient;
use alwaysbot_core::character::{self, Pack};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::store::{self, Entry};
use alwaysbot_core::Config;
use anyhow::{anyhow, bail, Result};

/// Prints the packs to choose from, marking the chosen one.
pub fn list(paths: &Paths, config: &Config) {
    let (packs, broken) = character::available(paths);
    let from_store = store::installed(paths);
    for pack in &packs {
        let chosen = if pack.id == config.bot.character {
            "* "
        } else {
            "  "
        };
        let mine = if pack.built_in {
            ""
        } else if from_store.contains_key(&pack.id) {
            ", from the store"
        } else {
            ", yours"
        };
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
/// Loads the pack in `folder` for `check` and `preview`. A folder that is
/// not there is said as such, or, when it names a character that comes
/// with AlwaysBot, that one is used.
fn load(folder: &Path) -> Result<Pack, character::Problems> {
    if folder.exists() {
        return Pack::load(folder);
    }
    let name = folder.to_string_lossy();
    if let Some(pack) = character::built_in()
        .into_iter()
        .find(|pack| pack.id == name)
    {
        println!("\"{name}\" is built into AlwaysBot; there is no folder by that name here.");
        return Ok(pack);
    }
    Err(character::Problems(vec![format!(
        "There is no folder {}. Give the folder that holds {}.",
        folder.display(),
        character::MANIFEST
    )]))
}

/// Why the pack in `folder` cannot be used. A folder that is not there
/// gets one plain line.
fn say_problems(folder: &Path, problems: character::Problems) {
    if !folder.exists() {
        for problem in problems.0 {
            println!("{problem}");
        }
        return;
    }
    println!("{} does not pass:", folder.display());
    for problem in problems.0 {
        println!("  - {problem}");
    }
}

pub fn check(folder: &Path) -> bool {
    match load(folder) {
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
            for scene in &pack.props.scenes {
                let when = match scene.when {
                    alwaysbot_core::props::When::Sleep => "as it goes to sleep",
                    alwaysbot_core::props::When::Idle => "now and then while you are away",
                };
                println!(
                    "Scene \"{}\" with {}, {when}.",
                    scene.name,
                    scene.props.join(", ")
                );
            }
            let looks: Vec<_> = pack.states.looks().map(|(name, _)| name).collect();
            if !looks.is_empty() {
                println!("Its own looks while {}.", looks.join(", "));
            }
            let missing = pack.states.missing();
            if !missing.is_empty() {
                println!(
                    "No look of its own while {}. AlwaysBot's own signs still show, but the character store needs all three in {}.",
                    missing.join(", "),
                    alwaysbot_core::states::STATES
                );
            }
            if pack.states.float.is_some() {
                println!("It floats.");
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
            say_problems(folder, problems);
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
    let pack = match load(folder) {
        Ok(pack) => pack,
        Err(problems) => {
            say_problems(folder, problems);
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
    choose_pack(paths, config, id)
}

fn choose_pack(paths: &Paths, config: &mut Config, id: &str) -> Result<()> {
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
    alwaysbot_core::private::create_folder(&folder)?;
    println!("{}", folder.display());
    Ok(())
}

/// Sizes for people: "12 KB".
fn size(bytes: u64) -> String {
    format!("{} KB", bytes.div_ceil(1024).max(1))
}

fn describe(entry: &Entry) {
    println!("{} ({})", entry.id, entry.name);
    if !entry.description.is_empty() {
        println!("    {}", entry.description);
    }
    println!(
        "    by {}, {}, {}",
        entry.author,
        entry.license,
        size(entry.bytes())
    );
    if let Some(source) = &entry.source {
        println!("    art from {source}");
    }
    match (entry.featured, entry.popularity) {
        (Some(_), 0) => println!("    featured"),
        (Some(_), votes) => println!("    featured, {}", votes_text(votes)),
        (None, 0) => {}
        (None, votes) => println!("    {}", votes_text(votes)),
    }
}

fn votes_text(votes: u64) -> String {
    if votes == 1 {
        "1 vote".into()
    } else {
        format!("{votes} votes")
    }
}

/// Lists what the store has in the order asked for (`newest`, `name` or
/// `popular`), marking what is already added.
pub async fn browse(paths: &Paths, order: &str) -> Result<()> {
    let order = store::Order::parse(order).ok_or_else(|| anyhow!("unknown order {order:?}"))?;
    let client = StoreClient::new().map_err(|error| anyhow!(error))?;
    println!("Asking the character store at {}", client.base());
    let mut index = client.index().await.map_err(|error| anyhow!(error))?;
    store::sort(&mut index.packs, order);
    let added = store::installed(paths);
    if index.packs.is_empty() && index.skipped.is_empty() {
        println!("The store has no characters yet.");
    }
    if !index.skipped.is_empty() {
        println!("Some of the store's characters need a newer AlwaysBot and are left out:");
        for problem in &index.skipped {
            println!("  - {problem}");
        }
    }
    for entry in &index.packs {
        let mark = match added.get(&entry.id) {
            Some(revision) if *revision == entry.revision => "  (added)",
            Some(_) => "  (added; a newer version is in the store)",
            None => "",
        };
        println!();
        describe(entry);
        if !mark.is_empty() {
            println!("   {mark}");
        }
    }
    println!(
        "\nSee them moving at {}. Add one with `alwaysbot character add <name>`.",
        store::STORE_PAGE
    );
    Ok(())
}

/// The day a pack's manifest first appeared in the store repository's
/// history, when `packs` is inside a git checkout with its history.
fn added_day(packs: &Path, id: &str) -> Option<String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(packs)
        .args(["log", "--diff-filter=A", "--format=%cs", "--"])
        .arg(format!("{id}/{}", character::MANIFEST))
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    // Oldest last; a pack removed and added again keeps its first day.
    let text = String::from_utf8(output.stdout).ok()?;
    let day = text.lines().last()?.trim();
    store::day_ok(day).then(|| day.to_owned())
}

/// Adds a pack from the store, after asking. Returns whether it was added.
pub async fn add(
    paths: &Paths,
    config: &mut Config,
    id: &str,
    yes: bool,
    choose: bool,
) -> Result<bool> {
    let client = StoreClient::new().map_err(|error| anyhow!(error))?;
    let index = client.index().await.map_err(|error| anyhow!(error))?;
    let Some(entry) = index.find(id) else {
        bail!(
            "the store has no character called \"{id}\"; `alwaysbot character browse` lists them"
        );
    };
    let update = store::installed(paths).get(id).cloned();
    if update.as_deref() == Some(entry.revision.as_str()) {
        println!("{} is already added and up to date.", entry.name);
        if choose {
            choose_pack(paths, config, id)?;
        }
        return Ok(true);
    }
    describe(entry);
    if !yes {
        let verb = if update.is_some() { "Update" } else { "Add" };
        print!(
            "{verb} it to {}? [y/N] ",
            character::user_folder(paths).display()
        );
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim(), "y" | "Y" | "yes" | "Yes") {
            println!("Nothing was added.");
            return Ok(false);
        }
    }
    let files = client
        .download(entry)
        .await
        .map_err(|error| anyhow!(error))?;
    match store::install(paths, entry, &files) {
        Ok(folder) => println!("Added {} in {}.", entry.name, folder.display()),
        Err(error) => {
            println!("Nothing was added: {error}");
            return Ok(false);
        }
    }
    if choose {
        choose_pack(paths, config, id)?;
    } else {
        println!("Choose it with `alwaysbot character use {id}` or in the settings window.");
    }
    Ok(true)
}

/// Removes a pack that came from the store. If it was the pet's character,
/// the default comes back.
pub fn remove(paths: &Paths, config: &mut Config, id: &str) -> Result<()> {
    store::remove(paths, id)?;
    println!("Removed {id}.");
    if config.bot.character == id {
        config.bot.character = character::DEFAULT.to_string();
        config.save(&paths.config())?;
        println!(
            "It was the pet's character, so the {} is back.",
            character::DEFAULT
        );
    }
    Ok(())
}

/// Builds the store's `index.json`, `extras.json` and one preview page per pack. Used by
/// the store's own checks; returns whether every pack passed.
pub fn index(packs: &Path, out: &Path) -> Result<bool> {
    let mut index = match store::build_index(packs) {
        Ok(index) => index,
        Err(problems) => {
            println!("Some packs do not pass:");
            for problem in problems {
                println!("  - {problem}");
            }
            return Ok(false);
        }
    };
    for entry in &mut index.packs {
        entry.added = added_day(packs, &entry.id);
    }
    let previews = out.join("previews");
    std::fs::create_dir_all(&previews)?;
    for entry in &index.packs {
        let pack = Pack::load(&packs.join(&entry.id)).map_err(|problems| anyhow!("{problems}"))?;
        std::fs::write(
            previews.join(format!("{}.html", entry.id)),
            preview_page(&pack)?,
        )?;
    }
    // The characters that ship with AlwaysBot, for the gallery's own
    // shelf, so its credits always match the program's.
    let mut packs = character::built_in();
    packs.sort_by(|a, b| {
        (a.id != character::DEFAULT, &a.manifest.name)
            .cmp(&(b.id != character::DEFAULT, &b.manifest.name))
    });
    let built_in: Vec<_> = packs
        .iter()
        .map(|pack| {
            std::fs::write(
                previews.join(format!("built-in-{}.html", pack.id)),
                preview_page(pack)?,
            )?;
            Ok(pack.summary())
        })
        .collect::<Result<_>>()?;
    std::fs::write(
        out.join("built-in.json"),
        serde_json::to_string_pretty(&built_in)? + "\n",
    )?;
    std::fs::write(out.join(store::INDEX), index.to_json())?;
    std::fs::write(out.join(store::EXTRAS), index.extras_json())?;
    println!(
        "{} packs pass; wrote {}, {} and {}.",
        index.packs.len(),
        out.join(store::INDEX).display(),
        out.join(store::EXTRAS).display(),
        previews.display()
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The body is turned to face left on `scale`, never on `transform`,
    /// which the acts (landing, the flag, the balloon) animate: a transform
    /// there replaced the turn, so a mirrored pack's body flipped through
    /// flat, as if spinning, while its head stayed still.
    #[test]
    fn facing_left_does_not_fight_the_acts_over_the_body() {
        let css = STYLES[1];
        let rule = ":is(#pet, #visitor).left:not(.no-mirror) .body {";
        let start = css.find(rule).expect("the mirror rule");
        let body = &css[start + rule.len()..];
        let body = &body[..body.find('}').unwrap()];
        assert!(body.contains("scale: -1 1;"), "{body}");
        assert!(!body.contains("transform"), "{body}");
    }

    #[test]
    fn a_missing_folder_is_said_and_a_built_in_name_is_used() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("nonexistent");
        let problems = load(&gone).expect_err("no folder, no pack").0;
        assert_eq!(problems.len(), 1);
        assert!(
            problems[0].starts_with("There is no folder"),
            "{problems:?}"
        );
        let robot = load(Path::new(character::DEFAULT)).expect("the built-in robot");
        assert!(robot.built_in);
    }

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
