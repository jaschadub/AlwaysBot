//! The bot's permissions presets, applied to its Symbiont project.
//!
//! A preset is two things. The policy file `policies/alwaysbot.cedar` says
//! what Symbiont may permit at all. The `human_approval` flag in each tool
//! manifest says which calls Symbiont holds until the user answers. Tools
//! that change something always carry the flag, whatever the preset; the
//! "ask" preset puts it on every tool. Tools that carry the model's words to
//! the web ([`sends_words_out`]) carry it too, so that AlwaysBot sees the
//! call first: it lets the call run by itself unless the reply has read
//! something of the user's (`alwaysbot_brain::lookups`).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use toml_edit::{value, DocumentMut, Item};

use crate::links;
use crate::symbiont_env;
use crate::web;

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
                "tools that only look things up run; tools that change something ask first, \
                 and so does going online after reading your files or notes"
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
    !asks_user(project, &manifest) && !changes_things(&manifest)
}

/// Whether calls of this tool are put to the user every time. A tool that
/// only sends words out carries the flag too, but under any preset other
/// than "ask" AlwaysBot answers most of those calls itself.
pub fn asks_user(project: &Path, manifest: &DocumentMut) -> bool {
    let held = manifest
        .get("tool")
        .and_then(|tool| tool.get("human_approval"))
        .and_then(Item::as_bool)
        .unwrap_or(false);
    held && (changes_things(manifest)
        || !sends_words_out(manifest)
        || current(project) == Some(Preset::Ask))
}

fn tool_name(manifest: &DocumentMut) -> Option<&str> {
    manifest.get("tool")?.get("name")?.as_str()
}

/// The address a web tool calls, and whether it is on the public web. An
/// address that cannot be read counts as public.
fn is_on_the_web(manifest: &DocumentMut) -> bool {
    manifest
        .get("http")
        .and_then(|http| http.get("url"))
        .and_then(Item::as_str)
        .is_some_and(|url| links::normalize(url) != Err(links::Refused::Private))
}

/// Whether a call of this tool carries words the model chose to the public
/// web, although the tool only looks something up. A tool that takes only
/// numbers (the weather) does not count, and neither does one that changes
/// things, which asks every time anyway.
pub fn sends_words_out(manifest: &DocumentMut) -> bool {
    if changes_things(manifest) {
        return false;
    }
    // These two may be served by a helper on this computer.
    if matches!(
        tool_name(manifest),
        Some(web::SEARCH_TOOL | web::READER_TOOL)
    ) {
        return true;
    }
    let takes_words = manifest
        .get("args")
        .and_then(Item::as_table_like)
        .is_some_and(|args| {
            args.iter().any(|(_, arg)| {
                !matches!(
                    arg.get("type").and_then(Item::as_str),
                    Some("number" | "integer" | "boolean")
                )
            })
        });
    takes_words && is_on_the_web(manifest)
}

/// Whether the installed `tool` is one that [`sends_words_out`].
pub fn looks_up_online(project: &Path, tool: &str) -> bool {
    manifest_of(project, tool).is_some_and(|manifest| sends_words_out(&manifest))
}

/// Whether all that `tool` can read is public: the web tools, and web
/// services that are asked without a key of the user's. Anything else (files,
/// local programs, accounts) and any doubt counts as private.
pub fn reads_only_public(project: &Path, tool: &str) -> bool {
    if matches!(
        tool,
        web::SEARCH_TOOL | web::READER_TOOL | web::BROWSER_TOOL
    ) {
        return true;
    }
    let Some(manifest) = manifest_of(project, tool) else {
        return false;
    };
    let Some(capability) = manifest
        .get("http")
        .and_then(|http| http.get("capability"))
        .and_then(Item::as_str)
    else {
        return false;
    };
    let without_key = fs::read_to_string(project.join("symbiont.toml"))
        .ok()
        .and_then(|text| text.parse::<DocumentMut>().ok())
        .is_some_and(|settings| {
            settings
                .get("outbound")
                .and_then(|outbound| outbound.get("capabilities")?.get(capability))
                .is_some_and(|found| found.get("credential").is_none())
        });
    without_key && is_on_the_web(&manifest)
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

/// Sets `human_approval` in one manifest's text: on when `ask_all` is set,
/// the tool changes things, or `hold_lookups` is set and the tool sends words
/// out; absent otherwise. Returns the new text when it differs.
pub fn flag_manifest(
    text: &str,
    ask_all: bool,
    hold_lookups: bool,
) -> Result<Option<String>, String> {
    let mut manifest = text
        .parse::<DocumentMut>()
        .map_err(|e| format!("not valid TOML: {e}"))?;
    let wanted =
        ask_all || changes_things(&manifest) || (hold_lookups && sends_words_out(&manifest));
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
/// because Symbiont would refuse to load the tool set anyway. Lookups on the
/// web are held only when AlwaysBot has the token to answer for them;
/// without it every search would wait until it ran out of time.
pub fn sync_manifests(project: &Path, ask_all: bool) -> Result<Vec<String>, PermissionsError> {
    let hold_lookups = symbiont_env::read(&symbiont_env::env_file(project))
        .get(symbiont_env::API_TOKEN)
        .is_some_and(|token| !token.is_empty());
    let mut changed = Vec::new();
    for path in manifests(project) {
        let text = fs::read_to_string(&path).map_err(|source| PermissionsError::Read {
            path: path.display().to_string(),
            source,
        })?;
        let updated = flag_manifest(&text, ask_all, hold_lookups)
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
            let updated = flag_manifest(&high, ask_all, false).unwrap().unwrap();
            assert!(updated.contains("human_approval = true"));
        }
        assert_eq!(flag_manifest(READ, false, true).unwrap(), None);
    }

    #[test]
    fn a_hand_cleared_flag_on_a_changing_tool_is_put_back() {
        let text = WRITE.replace("[tool]\n", "[tool]\nhuman_approval = false\n");
        let updated = flag_manifest(&text, false, false).unwrap().unwrap();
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

    const LOOKUP: &str = "[tool]\nname = \"places\"\n\n[args.name]\ntype = \"literal_text\"\n\n\
                          [http]\ncapability = \"places\"\nmethod = \"GET\"\n\
                          url = \"https://x.example/?q={name}\"\n";

    #[test]
    fn lookups_that_send_words_are_held_once_there_is_a_token() {
        let dir = project();
        fs::write(dir.path().join("tools/places.clad.toml"), LOOKUP).unwrap();
        apply(dir.path(), Preset::Open).unwrap();
        assert!(!flagged(dir.path(), "places"), "nobody could answer");
        fs::write(
            symbiont_env::env_file(dir.path()),
            format!("{}=t0ken\n", symbiont_env::API_TOKEN),
        )
        .unwrap();
        apply(dir.path(), Preset::Open).unwrap();
        assert!(flagged(dir.path(), "places"));
        assert!(!flagged(dir.path(), "weather"), "it takes no words");
        // AlwaysBot answers for it, so it can be tried again; under "ask"
        // the user does.
        assert!(repeatable(dir.path(), "places"));
        apply(dir.path(), Preset::Ask).unwrap();
        assert!(!repeatable(dir.path(), "places"));
    }

    #[test]
    fn tells_lookups_on_the_web_from_tools_at_home() {
        let sends = |text: &str| sends_words_out(&text.parse().unwrap());
        assert!(sends(LOOKUP));
        assert!(!sends(&LOOKUP.replace("literal_text", "integer")));
        assert!(!sends(&LOOKUP.replace("GET", "POST")), "asks every time");
        assert!(!sends(
            &LOOKUP.replace("https://x.example", "http://127.0.0.1:8123")
        ));
        assert!(!sends(
            &LOOKUP.replace("https://x.example", "http://192.168.1.5")
        ));
        let search = LOOKUP
            .replace("\"places\"", "\"search\"")
            .replace("https://x.example", "http://127.0.0.1:8123");
        assert!(sends(&search), "a helper here still asks the web");
    }

    #[test]
    fn only_services_without_a_key_read_nothing_private() {
        let dir = project();
        fs::write(dir.path().join("tools/places.clad.toml"), LOOKUP).unwrap();
        let settings = |more: &str| {
            let text = format!("[outbound.capabilities.places]\ntool = \"places\"\n{more}");
            fs::write(dir.path().join("symbiont.toml"), text).unwrap();
        };
        assert!(!reads_only_public(dir.path(), "places"), "not known");
        settings("");
        assert!(reads_only_public(dir.path(), "places"));
        settings("credential = \"places\"\n");
        assert!(!reads_only_public(dir.path(), "places"));
        assert!(reads_only_public(dir.path(), "search"));
        for tool in ["read_file", "light", "mcp_mail_list", "../x"] {
            assert!(!reads_only_public(dir.path(), tool), "{tool}");
        }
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
