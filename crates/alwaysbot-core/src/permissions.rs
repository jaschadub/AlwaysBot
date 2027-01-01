//! The bot's permissions presets, applied to its Symbiont project.
//!
//! A preset is two things. The policy file `policies/alwaysbot.cedar` says
//! what Symbiont may permit at all. The `human_approval` flag in each tool
//! manifest says which calls Symbiont holds until the user answers. Tools
//! that change something always carry the flag, whatever the preset; the
//! "ask" preset puts it on every tool.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use toml_edit::{value, DocumentMut, Item};

/// The file a preset is written to. Symbiont loads every `.cedar` file in
/// `policies/`, so this one is ours to overwrite.
pub const POLICY_FILE: &str = "policies/alwaysbot.cedar";

#[derive(Debug, thiserror::Error)]
pub enum PermissionsError {
    #[error("could not write {path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
    #[error("could not read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Preset {
    /// Every installed tool may run. Tools that change something ask first.
    Open,
    /// Every tool asks first.
    Ask,
    /// The bot may only talk.
    Locked,
}

impl Preset {
    pub const ALL: [Preset; 3] = [Preset::Open, Preset::Ask, Preset::Locked];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Open => "open",
            Preset::Ask => "ask",
            Preset::Locked => "locked",
        }
    }

    /// One line for the user.
    pub fn describe(self) -> &'static str {
        match self {
            Preset::Open => {
                "tools that only look things up run; tools that change something ask first"
            }
            Preset::Ask => "every tool asks you first",
            Preset::Locked => "no tools; the bot only talks",
        }
    }

    pub fn policy(self) -> &'static str {
        match self {
            Preset::Open => include_str!("../../../symbiont/policies/open.cedar"),
            Preset::Ask => include_str!("../../../symbiont/policies/ask.cedar"),
            Preset::Locked => include_str!("../../../symbiont/policies/locked.cedar"),
        }
    }

    /// Whether held calls are put to the user. Under "locked" they are
    /// turned down without asking, since the policy would refuse them anyway.
    pub fn asks(self) -> bool {
        self != Preset::Locked
    }
}

impl fmt::Display for Preset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Preset {
    type Err = PermissionsError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        Preset::ALL
            .into_iter()
            .find(|preset| preset.name() == s || (s == "ask-first" && *preset == Preset::Ask))
            .ok_or_else(|| {
                PermissionsError::Invalid(format!(
                    "unknown permissions '{s}', expected open, ask or locked"
                ))
            })
    }
}

/// The rules of a policy text, without comments and blank lines, so a
/// preset is still recognized after its explanations were reworded.
fn rules(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .collect()
}

/// Which preset the policy file holds, if it holds one unchanged.
pub fn current(project: &Path) -> Option<Preset> {
    let text = fs::read_to_string(project.join(POLICY_FILE)).ok()?;
    let found = rules(&text);
    Preset::ALL
        .into_iter()
        .find(|preset| rules(preset.policy()) == found)
}

fn write(path: &Path, content: &str) -> Result<(), PermissionsError> {
    let failed = |source| PermissionsError::Write {
        path: path.display().to_string(),
        source,
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(failed)?;
    }
    crate::private::replace(path, content).map_err(failed)
}

/// Writes the preset's policy and sets the approval flag of every tool to
/// match. Returns the tools whose flag changed.
pub fn apply(project: &Path, preset: Preset) -> Result<Vec<String>, PermissionsError> {
    write(&project.join(POLICY_FILE), preset.policy())?;
    sync_manifests(project, preset == Preset::Ask)
}

/// Whether a manifest describes a tool that always asks first: a web call
/// with any method but GET or HEAD (except the searches that are sent with
/// POST but only read, `web::READ_ONLY_POSTS`), or a tool marked
/// `risk_tier = "high"` or `"critical"` (such as a local program's tool
/// that may send or delete), which Symbiont itself also holds for
/// approval.
pub fn changes_things(manifest: &DocumentMut) -> bool {
    let http = manifest.get("http");
    let url = http.and_then(|http| http.get("url")).and_then(Item::as_str);
    let read_only_post = url.is_some_and(|url| crate::web::READ_ONLY_POSTS.contains(&url));
    let writes = !read_only_post
        && http
            .and_then(|http| http.get("method"))
            .and_then(Item::as_str)
            .is_some_and(|method| !matches!(method.to_ascii_uppercase().as_str(), "GET" | "HEAD"));
    let risky = manifest
        .get("tool")
        .and_then(|tool| tool.get("risk_tier"))
        .and_then(Item::as_str)
        .is_some_and(|tier| matches!(tier, "high" | "critical"));
    writes || risky
}

/// Whether calling `tool` again does no harm: its manifest in `project`
/// reads, it neither changes things nor asks first. Used to try a reply
/// once more after the model stopped without answering. Any doubt (a
/// missing or unreadable manifest, an odd name) counts as not repeatable.
pub fn repeatable(project: &Path, tool: &str) -> bool {
    let Some(manifest) = manifest_of(project, tool) else {
        return false;
    };
    let asks = manifest
        .get("tool")
        .and_then(|tool| tool.get("human_approval"))
        .and_then(Item::as_bool)
        .unwrap_or(false);
    !asks && !changes_things(&manifest)
}

/// Whether `tool` only looks things up, whether or not it asks first. Any
/// doubt counts as a tool that changes things.
pub fn only_reads(project: &Path, tool: &str) -> bool {
    manifest_of(project, tool).is_some_and(|manifest| !changes_things(&manifest))
}

fn manifest_of(project: &Path, tool: &str) -> Option<DocumentMut> {
    if tool.is_empty()
        || !tool
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return None;
    }
    fs::read_to_string(project.join("tools").join(format!("{tool}.clad.toml")))
        .ok()?
        .parse()
        .ok()
}

/// Sets `human_approval` in one manifest's text: on when `ask_all` is set or
/// the tool changes things, absent otherwise. Returns the new text when it
/// differs.
pub fn flag_manifest(text: &str, ask_all: bool) -> Result<Option<String>, String> {
    let mut manifest = text
        .parse::<DocumentMut>()
        .map_err(|e| format!("not valid TOML: {e}"))?;
    let wanted = ask_all || changes_things(&manifest);
    let Some(tool) = manifest.get_mut("tool").and_then(Item::as_table_mut) else {
        return Err("it has no [tool] section".to_string());
    };
    let has = tool.get("human_approval").and_then(Item::as_bool);
    match (wanted, has) {
        (true, Some(true)) | (false, None) => return Ok(None),
        (true, _) => {
            tool.insert("human_approval", value(true));
        }
        (false, Some(_)) => {
            tool.remove("human_approval");
        }
    }
    Ok(Some(manifest.to_string()))
}

fn manifests(project: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(project.join("tools"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".clad.toml"))
        })
        .collect();
    found.sort();
    found
}

/// Brings every manifest's approval flag in line. Returns the names of the
/// files that changed. A manifest that cannot be read stops everything,
/// because Symbiont would refuse to load the tool set anyway.
pub fn sync_manifests(project: &Path, ask_all: bool) -> Result<Vec<String>, PermissionsError> {
    let mut changed = Vec::new();
    for path in manifests(project) {
        let text = fs::read_to_string(&path).map_err(|source| PermissionsError::Read {
            path: path.display().to_string(),
            source,
        })?;
        let updated = flag_manifest(&text, ask_all)
            .map_err(|e| PermissionsError::Invalid(format!("{}: {e}", path.display())))?;
        if let Some(updated) = updated {
            write(&path, &updated)?;
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .trim_end_matches(".clad.toml")
                .to_string();
            changed.push(name);
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ: &str = "# A comment that must survive.\n[tool]\nname = \"weather\"\n\
                        risk_tier = \"low\"\n\n[http]\nmethod = \"GET\"\nurl = \"https://x.example/\"\n";
    const WRITE: &str =
        "[tool]\nname = \"light\"\n\n[http]\nmethod = \"POST\"\nurl = \"http://127.0.0.1:8123/\"\n";

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("tools")).unwrap();
        fs::write(dir.path().join("tools/weather.clad.toml"), READ).unwrap();
        fs::write(dir.path().join("tools/light.clad.toml"), WRITE).unwrap();
        dir
    }

    fn flagged(dir: &Path, name: &str) -> bool {
        let text = fs::read_to_string(dir.join(format!("tools/{name}.clad.toml"))).unwrap();
        text.parse::<DocumentMut>().unwrap()["tool"]
            .get("human_approval")
            .and_then(Item::as_bool)
            .unwrap_or(false)
    }

    #[test]
    fn only_tools_that_read_and_never_ask_are_repeatable() {
        let dir = tempfile::tempdir().unwrap();
        let tools = dir.path().join("tools");
        fs::create_dir_all(&tools).unwrap();
        let write = |name: &str, text: &str| {
            fs::write(tools.join(format!("{name}.clad.toml")), text).unwrap();
        };
        write(
            "look",
            "[tool]\nname = \"look\"\nrisk_tier = \"medium\"\n[http]\nmethod = \"GET\"\n",
        );
        write(
            "post",
            "[tool]\nname = \"post\"\n[http]\nmethod = \"POST\"\n",
        );
        write("send", "[tool]\nname = \"send\"\nrisk_tier = \"high\"\n");
        write("held", "[tool]\nname = \"held\"\nhuman_approval = true\n");
        write("broken", "not toml [");
        assert!(repeatable(dir.path(), "look"));
        for tool in ["post", "send", "held", "broken", "missing", "../look", ""] {
            assert!(!repeatable(dir.path(), tool), "{tool}");
        }
    }

    #[test]
    fn tools_that_change_things_always_ask() {
        for preset in Preset::ALL {
            let dir = project();
            apply(dir.path(), preset).unwrap();
            assert!(flagged(dir.path(), "light"), "{preset}");
            assert_eq!(flagged(dir.path(), "weather"), preset == Preset::Ask);
            assert_eq!(current(dir.path()), Some(preset));
        }
    }

    #[test]
    fn leaving_ask_takes_the_flag_off_read_only_tools_again() {
        let dir = project();
        assert_eq!(
            apply(dir.path(), Preset::Ask).unwrap(),
            ["light", "weather"]
        );
        let changed = apply(dir.path(), Preset::Open).unwrap();
        assert_eq!(changed, ["weather"]);
        let text = fs::read_to_string(dir.path().join("tools/weather.clad.toml")).unwrap();
        assert_eq!(
            text, READ,
            "the manifest is back to what it was, comments and all"
        );
        assert!(apply(dir.path(), Preset::Open).unwrap().is_empty());
    }

    #[test]
    fn high_risk_tools_ask_in_every_preset() {
        let high = READ
            .replace("name = \"weather\"", "name = \"send_mail\"")
            .replace("risk_tier = \"low\"", "risk_tier = \"high\"");
        for ask_all in [false, true] {
            let updated = flag_manifest(&high, ask_all).unwrap().unwrap();
            assert!(updated.contains("human_approval = true"));
        }
        assert_eq!(flag_manifest(READ, false).unwrap(), None);
    }

    #[test]
    fn a_hand_cleared_flag_on_a_changing_tool_is_put_back() {
        let text = WRITE.replace("[tool]\n", "[tool]\nhuman_approval = false\n");
        let updated = flag_manifest(&text, false).unwrap().unwrap();
        assert!(updated.contains("human_approval = true"));
    }

    #[test]
    fn presets_are_recognised_by_their_rules_not_their_comments() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(current(dir.path()), None);
        let older = format!(
            "// an older explanation\n{}",
            rules(Preset::Open.policy()).join("\n")
        );
        write(&dir.path().join(POLICY_FILE), &older).unwrap();
        assert_eq!(current(dir.path()), Some(Preset::Open));
        write(
            &dir.path().join(POLICY_FILE),
            "permit(principal, action == Action::\"respond\", resource);",
        )
        .unwrap();
        assert_eq!(current(dir.path()), None);
    }

    #[test]
    fn the_ask_policy_refuses_tool_calls_without_approval() {
        let ask = rules(Preset::Ask.policy()).join(" ");
        assert!(ask.contains("forbid(principal, action, resource)"));
        assert!(ask.contains(
            "unless { context has has_human_approval && context.has_human_approval == true }"
        ));
        let locked = rules(Preset::Locked.policy());
        assert_eq!(locked.len(), 2);
        assert!(locked.iter().all(|rule| !rule.contains("tool_call")));
    }

    #[test]
    fn searches_sent_with_post_only_read() {
        let manifest = |url: &str| {
            format!("[tool]\nname = \"search\"\n\n[http]\nmethod = \"POST\"\nurl = \"{url}\"\n")
                .parse::<DocumentMut>()
                .unwrap()
        };
        for url in crate::web::READ_ONLY_POSTS {
            assert!(!changes_things(&manifest(url)), "{url}");
        }
        assert!(changes_things(&manifest("https://api.tavily.com/search/x")));
        assert!(changes_things(&manifest("https://example.com/search")));
    }

    #[test]
    fn names_parse_back() {
        for preset in Preset::ALL {
            assert_eq!(preset.name().parse::<Preset>().unwrap(), preset);
        }
        assert_eq!("ask-first".parse::<Preset>().unwrap(), Preset::Ask);
        assert!("wide-open".parse::<Preset>().is_err());
    }
}
