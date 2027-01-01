//! Whether an MCP tool only looks things up, judged by what its server says
//! about it.

use serde_json::Value;

use super::ToolInfo;

/// Words in a tool's name or description that suggest it sends, changes or
/// deletes something.
const RISKY_WORDS: &str = "\
    send sends delete deletes remove removes write writes modify modifies \
    update updates create creates move moves trash archive reply replies \
    forward post edit edits set add mark label draft upload rename insert \
    execute exec run runs publish share invite purge erase drop submit pay \
    transfer install kill save put patch append overwrite clear \
    unsubscribe block flag star schedule book cancel accept decline \
    approve merge push commit deploy restart shutdown format compose reset";

/// Splits `replyToThread`, `send_mail` and "Sends a mail." into words.
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut previous_lower = false;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if c.is_uppercase() && previous_lower && !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            previous_lower = c.is_lowercase() || c.is_ascii_digit();
            current.extend(c.to_lowercase());
        } else {
            previous_lower = false;
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Words that, leading a tool's name, say it only looks things up:
/// `list_folders`, `getThread`, `search_mail`.
const READ_VERBS: &str = "\
    list get search find count read view lookup look describe fetch";

/// Risky words that, after a leading read verb, name what is looked up
/// rather than an action: `list_scheduled_sends`, `get_drafts`,
/// `list_labels`, `search_archive`.
const LOOKED_UP_NOUNS: &str = "\
    sends drafts draft replies labels label flags flag stars star posts \
    schedule invites shares uploads transfers commits merges runs edits \
    archive trash";

/// Words that join two actions in a name (`get_or_create_label`), so the
/// leading read verb no longer speaks for the whole tool.
const JOINING_WORDS: &str = "and or then";

/// In the description of a tool whose name says it only looks things up,
/// these words still mean it does something: "Gets a message and marks it
/// read." Folder names (Trash, Archive, Drafts) and nouns ("send date",
/// "Send Later") are left out, since a lookup tool names them all the time.
const SIDE_EFFECT_WORDS: &str = "\
    sends deletes delete removes remove erases erase purges purge \
    overwrites overwrite modifies modify writes creates updates moves \
    marks archives trashes forwards publishes posts submits uploads \
    executes installs kills shares invites transfers pays \
    unsubscribes deploys pushes commits merges replies renames appends \
    inserts saves clears resets cancels execute evaluates evaluate \
    sql unlocks unlock toggles empties";

fn in_list(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

/// What a tool's name, description and hints say about it, from harmless up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rating {
    /// It only looks things up.
    Reads,
    /// Nothing says what it does. It asks first until the user says it only
    /// reads (`mcp enable --read-only`).
    Unclear,
    /// It sends, changes or deletes something, or its server says so.
    Acts,
}

/// Words in a tool's own name that say it does something in the world.
/// Home Assistant's are called `HassTurnOn`, `HassSetPosition` and so on,
/// and `HassTurnOn` unlocks doors.
const ACTING_NAMES: &str = "hass turn toggle unlock lock press";

/// Rates a tool. Asking first is the rule and only reading the exception,
/// so a tool nobody thought of asks:
///
/// - The server says it is destructive or not read-only: it acts.
/// - Its name starts with a read verb (`list_folders`): it reads, unless
///   the rest of its name has a risky word that is not a looked-up noun or
///   a joining word (`get_or_create_label`), or its description has a word
///   that clearly means an action (`deletes`, `marks`).
/// - Any other name: it acts when its name or description has a risky word
///   (`send_draft`, or `messages` described as "Deletes a message.") or its
///   name one for working a device (`HassTurnOff`), and is unclear
///   otherwise (`call_service`, `today`).
///
/// A server's hints can make a tool riskier, never safer.
pub fn rate(tool: &ToolInfo) -> Rating {
    let hint = |key: &str| tool.annotations.get(key).and_then(Value::as_bool);
    if hint("destructiveHint") == Some(true) || hint("readOnlyHint") == Some(false) {
        return Rating::Acts;
    }
    let name = words(&tool.name);
    let description = words(&tool.description);
    let reads = name.first().is_some_and(|w| in_list(READ_VERBS, w));
    if !reads {
        let acts = name
            .iter()
            .chain(description.iter())
            .any(|word| in_list(RISKY_WORDS, word) || in_list(SIDE_EFFECT_WORDS, word));
        let acts = acts || name.iter().any(|word| in_list(ACTING_NAMES, word));
        return if acts { Rating::Acts } else { Rating::Unclear };
    }
    let acts = name[1..].iter().any(|word| {
        in_list(JOINING_WORDS, word)
            || (in_list(RISKY_WORDS, word) && !in_list(LOOKED_UP_NOUNS, word))
    }) || description
        .iter()
        .any(|word| in_list(SIDE_EFFECT_WORDS, word));
    if acts {
        Rating::Acts
    } else {
        Rating::Reads
    }
}

/// Whether a tool asks before every call. `vouched` is the user's word that
/// it only reads, which counts only where nothing says otherwise.
pub fn looks_risky(tool: &ToolInfo, vouched: bool) -> bool {
    match rate(tool) {
        Rating::Reads => false,
        Rating::Unclear => !vouched,
        Rating::Acts => true,
    }
}
