//! The bot's tools: what it can reach on the web, and adding an API of your
//! own without rebuilding anything.
//!
//! A web tool is two things in the Symbiont project. A manifest in `tools/`
//! tells the model what the tool does and which arguments it takes. A
//! capability in `symbiont.toml` tells Symbiont the one address, method and
//! path the tool may use, and where its key comes from. The model only ever
//! sees the manifest; keys stay in the environment.

use std::fmt::Write as _;
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use alwaysbot_core::notes::{self, Vault};
use alwaysbot_core::permissions::{self, Preset};
use alwaysbot_core::source_page;
use alwaysbot_core::symbiont_setup::Readiness;
use anyhow::{bail, Context, Result};
use toml_edit::{value, Array, DocumentMut, Item, Table};
use url::{Host, Url};

/// The start of `[outbound]` in `symbiont.toml`, with the capabilities of the
/// tools that come with the bot.
pub const OUTBOUND: &str = include_str!("../../../symbiont/outbound.toml");

/// Values an argument may take unless it is declared as free text: enough
/// for ids, codes, names without spaces, dates and numbers.
const WORD_PATTERN: &str = "[A-Za-z0-9._~-]{1,128}";
/// Free text for an argument: letters of any script, digits, spaces and a
/// little punctuation.
const TEXT_PATTERN: &str = "[\\p{L}\\p{M}0-9 .,'-]{1,200}";

/// A web API to turn into a tool.
#[derive(Debug, Clone, Default)]
pub struct NewApi {
    pub name: String,
    /// The address with `{argument}` placeholders in its path and query.
    pub url: String,
    pub description: String,
    /// Environment variable that holds the API's key, if it needs one.
    pub key_env: Option<String>,
    /// The header the key is sent in, and what precedes it there.
    pub header: String,
    pub prefix: String,
    /// Arguments that are free text rather than a single word.
    pub text_args: Vec<String>,
    /// The address is on this computer or the home network.
    pub local: bool,
    /// The HTTP method. Anything but GET changes something, so the tool
    /// asks the user before every call, whatever the permissions preset.
    pub method: String,
    /// A JSON body with `{argument}` placeholders inside its strings, for
    /// POST, PUT and PATCH.
    pub body: Option<String>,
    /// Addresses the bot must never reach, such as the Symbiont runtime's
    /// own API, where tool calls are approved.
    pub reserved: Vec<String>,
}

/// Methods a tool may use. HEAD and OPTIONS are left out: nobody needs them
/// for a tool, and fewer choices are fewer surprises.
const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/// The `{names}` in a JSON body. Braces of the JSON itself are not
/// placeholders; only `{` + a name + `}` is, as Symbiont reads it.
fn body_placeholders(body: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut rest = body;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let length = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        if length > 0 && after[length..].starts_with('}') {
            let name = after[..length].to_string();
            if !names.contains(&name) {
                names.push(name);
            }
            rest = &after[length + 1..];
        } else {
            rest = after;
        }
    }
    names
}

/// What `add_api` worked out, ready to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub manifest: String,
    pub method: String,
    pub origin: String,
    pub path_prefix: String,
    pub query_keys: Vec<String>,
    pub args: Vec<String>,
}

fn is_identifier(text: &str, max: usize) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && text.len() <= max
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// The `{names}` in a piece of the address, in order.
fn placeholders(text: &str) -> Result<Vec<String>> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let close = after
            .find('}')
            .context("a `{` in the address has no closing `}`")?;
        let name = &after[..close];
        if !is_identifier(name, 32) {
            bail!(
                "`{{{name}}}` is not a usable argument name; use lowercase letters, digits and _"
            );
        }
        if !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
        rest = &after[close + 1..];
    }
    if rest.contains('}') {
        bail!("a `}}` in the address has no opening `{{`");
    }
    Ok(names)
}

fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                // Carrier-grade NAT, where cloud metadata services also live.
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64)
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// Checks the address and works out the narrowest capability that fits it.
pub fn plan(api: &NewApi) -> Result<Plan> {
    if !is_identifier(&api.name, 40) || api.name.len() < 2 {
        bail!("the tool's name must be lowercase letters, digits and _, starting with a letter");
    }
    let description = api.description.trim();
    if description.len() < 10 || description.len() > 600 || description.contains(['\n', '\r']) {
        bail!(
            "describe in one line (10 to 600 characters) what the tool is for; \
             the model decides from this when to use it"
        );
    }

    let method = api.method.trim().to_ascii_uppercase();
    let method = if method.is_empty() {
        "GET".to_string()
    } else {
        method
    };
    if !METHODS.contains(&method.as_str()) {
        bail!("--method must be one of GET, POST, PUT, PATCH or DELETE");
    }
    let changes = method != "GET";
    if api.body.is_some() && !matches!(method.as_str(), "POST" | "PUT" | "PATCH") {
        bail!("--body goes with --method POST, PUT or PATCH");
    }

    let (address, query) = match api.url.split_once('?') {
        Some((address, query)) => (address, Some(query)),
        None => (api.url.as_str(), None),
    };
    if api.url.contains('#') {
        bail!("leave the `#` part out of the address");
    }
    let (scheme, rest) = address
        .split_once("://")
        .context("the address must start with https://")?;
    let (authority, path) = match rest.find('/') {
        Some(slash) => rest.split_at(slash),
        None => (rest, "/"),
    };
    if authority.contains(['{', '}']) || scheme.contains(['{', '}']) {
        bail!("the host of the address must be fixed; arguments go in the path or the query");
    }
    if authority.contains('@') {
        bail!("leave user names and passwords out of the address; use --key-env for a key");
    }

    // The fixed part decides where requests can go, so it is parsed strictly.
    let parsed = Url::parse(&format!("{scheme}://{authority}/"))
        .with_context(|| format!("`{scheme}://{authority}` is not a web address"))?;
    let host = parsed.host().context("the address has no host")?;
    let ip = match &host {
        Host::Ipv4(ip) => Some(IpAddr::V4(*ip)),
        Host::Ipv6(ip) => Some(IpAddr::V6(*ip)),
        Host::Domain(_) => None,
    };
    let local_name = matches!(&host, Host::Domain(name)
        if *name == "localhost" || name.ends_with(".localhost") || name.ends_with(".local")
            || name.ends_with(".internal") || !name.contains('.'));
    match (api.local, ip) {
        (true, Some(ip)) if is_private(ip) => {
            if !matches!(parsed.scheme(), "http" | "https") {
                bail!("the address must start with http:// or https://");
            }
        }
        (true, _) => bail!(
            "--local is for a service on this computer or your home network, addressed by \
             its number, such as http://127.0.0.1:8123 or http://192.168.1.20:8123"
        ),
        (false, Some(ip)) if is_private(ip) => bail!(
            "{ip} is on this computer or your home network. The bot is kept away from those \
             unless you say so: add --local to allow exactly this address and port"
        ),
        (false, None) if local_name => bail!(
            "that name points at this computer or your home network. Use the service's \
             number with --local, such as http://127.0.0.1:8123"
        ),
        (false, _) => {
            if parsed.scheme() != "https" {
                bail!("the address must start with https://, so the request cannot be read or changed on the way");
            }
        }
    }
    let origin = parsed.origin().ascii_serialization();
    if api.reserved.iter().any(|reserved| {
        Url::parse(reserved).is_ok_and(|url| url.origin().ascii_serialization() == origin)
    }) {
        bail!(
            "{origin} is the Symbiont runtime the bot runs in; a tool there could answer its \
             own approval requests"
        );
    }

    // The path up to the first argument, cut back to a whole segment.
    let path_args = placeholders(path)?;
    if path.contains("..") || path.contains("//") || path.contains([';', '\\', ' ', '%']) {
        bail!("the path of the address must be plain: no `..`, `//`, `;`, `%` or spaces");
    }
    let fixed = path.split('{').next().unwrap_or(path);
    let path_prefix = if path_args.is_empty() {
        fixed.to_string()
    } else {
        let cut = fixed.rfind('/').unwrap_or(0);
        fixed[..=cut].to_string()
    };

    let mut query_keys = Vec::new();
    let mut query_args = Vec::new();
    for pair in query.into_iter().flat_map(|query| query.split('&')) {
        let (key, content) = pair.split_once('=').unwrap_or((pair, ""));
        let plain = |text: &str| {
            !text.is_empty()
                && text
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ','))
        };
        if !plain(key) {
            bail!("`{key}` is not a usable query key");
        }
        if query_keys.iter().any(|known| known == key) {
            bail!("the query key `{key}` appears twice");
        }
        query_keys.push(key.to_string());
        let names = placeholders(content)?;
        let fixed_content = content.is_empty() || plain(content);
        let one_argument = names.len() == 1 && content == format!("{{{}}}", names[0]);
        if !(fixed_content || one_argument) {
            bail!("the query value of `{key}` must be fixed text or exactly one {{argument}}");
        }
        query_args.extend(names);
    }

    let mut body_args = Vec::new();
    if let Some(body) = &api.body {
        if body.len() > 2048 {
            bail!("--body is too long; keep it under 2 KB");
        }
        body_args = body_placeholders(body);
        for name in &body_args {
            if !is_identifier(name, 32) {
                bail!("`{{{name}}}` in the body is not a usable argument name; use lowercase letters, digits and _");
            }
        }
        // Arguments must sit inside JSON strings, where Symbiont escapes
        // them: anywhere else a value could change the body's shape.
        let mut probe = body.clone();
        for name in &body_args {
            probe = probe.replace(&format!("{{{name}}}"), "x");
        }
        if serde_json::from_str::<serde_json::Value>(&probe).is_err() {
            bail!(
                "--body must be JSON with each {{argument}} inside quotes, such as \
                 '{{\"state\": \"{{state}}\"}}'"
            );
        }
    }

    let mut args = path_args;
    for name in query_args.into_iter().chain(body_args.iter().cloned()) {
        if !args.contains(&name) {
            args.push(name);
        }
    }
    for name in &api.text_args {
        if !args.contains(name) {
            bail!("--text {name}: the address has no {{{name}}}");
        }
        if path.contains(&format!("{{{name}}}")) {
            bail!("--text {name}: free text can only go in the query or the body, not in the path");
        }
    }

    if let Some(variable) = &api.key_env {
        let fine = variable
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase())
            && variable
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !fine {
            bail!("--key-env takes the NAME of an environment variable in capitals, such as MY_API_KEY, never the key itself");
        }
        let header_fine = !api.header.is_empty()
            && api
                .header
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !header_fine || api.prefix.contains(['\n', '\r']) {
            bail!("--header must be a plain header name such as authorization or x-api-key");
        }
    }

    let mut manifest = String::new();
    let _ = writeln!(
        manifest,
        "# Added with `alwaysbot tools add-api`. This tool can reach one address only:\n\
         # {origin}{path_prefix} with a {method} request (capability \"{name}\" in symbiont.toml).",
        name = api.name,
    );
    if changes {
        let _ = writeln!(
            manifest,
            "# It changes something, so Symbiont holds every call until you say yes\n\
             # (human_approval), whatever the permissions preset."
        );
    }
    let _ = writeln!(
        manifest,
        "\n[tool]\nname = \"{name}\"\nversion = \"1.0.0\"\ndescription = {description}\n\
         timeout_seconds = 20\nrisk_tier = \"{risk}\"",
        name = api.name,
        description = toml_edit::value(description).to_string().trim(),
        risk = if changes { "medium" } else { "low" },
    );
    if changes {
        let _ = writeln!(manifest, "human_approval = true");
    }
    for (position, name) in args.iter().enumerate() {
        let (kind, pattern) = if api.text_args.contains(name) {
            ("literal_text", TEXT_PATTERN)
        } else {
            ("string", WORD_PATTERN)
        };
        let _ = writeln!(
            manifest,
            "\n[args.{name}]\nposition = {}\nrequired = true\ntype = \"{kind}\"\npattern = {}",
            position + 1,
            toml_edit::value(pattern).to_string().trim(),
        );
    }
    let _ = writeln!(
        manifest,
        "\n[http]\ncapability = \"{}\"\nmethod = \"{method}\"\nurl = {}",
        api.name,
        toml_edit::value(api.url.as_str()).to_string().trim(),
    );
    if let Some(body) = &api.body {
        let _ = writeln!(
            manifest,
            "body_template = {}",
            toml_edit::value(body.as_str()).to_string().trim()
        );
    }
    let success = if changes {
        "[200, 201, 202, 204]"
    } else {
        "[200]"
    };
    let _ = writeln!(manifest, "success_status = {success}");
    if api.body.is_some() {
        let _ = writeln!(
            manifest,
            "\n[http.headers]\ncontent-type = \"application/json\""
        );
    }
    let _ = writeln!(manifest, "\n[output]\nformat = \"json\"\nmax_bytes = 65536");

    Ok(Plan {
        manifest,
        method,
        origin,
        path_prefix,
        query_keys,
        args,
    })
}

pub(crate) fn manifest_path(project: &Path, name: &str) -> PathBuf {
    project.join("tools").join(format!("{name}.clad.toml"))
}

pub(crate) fn read_project(project: &Path) -> Result<DocumentMut> {
    let path = project.join("symbiont.toml");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        // The message says it all; the system's "No such file" adds nothing.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!(
            "{}",
            Readiness::here().no_project(&format!(
                "the bot's tools live in a Symbiont project (expected at {})",
                project.display()
            ))
        ),
        Err(e) => return Err(e).with_context(|| format!("could not read {}", path.display())),
    };
    text.parse::<DocumentMut>()
        .with_context(|| format!("{} is not valid TOML", path.display()))
}

pub(crate) fn write_project(project: &Path, document: &DocumentMut) -> Result<()> {
    let path = project.join("symbiont.toml");
    alwaysbot_core::private::replace(&path, document.to_string())
        .with_context(|| format!("could not write {}", path.display()))
}

/// Adds the `[outbound]` section with the built-in tools' capabilities to a
/// project that has none. Returns whether it was added.
pub fn ensure_outbound(project: &Path) -> Result<bool> {
    let document = read_project(project)?;
    if document.contains_key("outbound") {
        return Ok(false);
    }
    let mut text = document.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(OUTBOUND);
    let path = project.join("symbiont.toml");
    alwaysbot_core::private::replace(&path, text)
        .with_context(|| format!("could not write {}", path.display()))?;
    Ok(true)
}

/// The entries of `[sandbox.roots] source_roots` in the project, or `None`
/// when there is no project.
pub fn source_roots(project: &Path) -> Option<Vec<String>> {
    let document = read_project(project).ok()?;
    let roots = document
        .get("sandbox")
        .and_then(|sandbox| sandbox.get("roots"))
        .and_then(|roots| roots.get("source_roots"))
        .and_then(Item::as_array);
    Some(
        roots
            .map(|roots| {
                roots
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    )
}

/// Lets Symbiont's read-only file tools see the note vaults: makes the
/// entries AlwaysBot manages in `[sandbox.roots] source_roots` match the
/// vaults that exist now, and keeps any entry the user added. Returns
/// whether the file changed; without a project nothing happens.
pub fn share_vaults(project: &Path, vaults: &[Vault]) -> Result<bool> {
    if !project.join("symbiont.toml").exists() {
        return Ok(false);
    }
    // Symbiont refuses to start with a root that does not exist.
    let present: Vec<Vault> = vaults
        .iter()
        .filter(|vault| vault.path.is_dir())
        .cloned()
        .collect();
    let before = source_roots(project).unwrap_or_default();
    let mut wanted: Vec<String> = before
        .iter()
        .filter(|entry| !notes::is_sandbox_root(entry))
        .cloned()
        .collect();
    wanted.extend(notes::sandbox_roots(&present));
    if wanted == before {
        return Ok(false);
    }
    let mut document = read_project(project)?;
    let sandbox = child(document.as_table_mut(), "sandbox");
    let roots = child(sandbox, "roots");
    roots.set_implicit(false);
    roots.insert("source_roots", value(wanted.iter().collect::<Array>()));
    write_project(project, &document)?;
    Ok(true)
}

pub(crate) fn child<'a>(table: &'a mut Table, key: &str) -> &'a mut Table {
    let item = table.entry(key).or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(true);
        Item::Table(table)
    });
    item.as_table_mut().expect("section is a table")
}

/// Writes the tool's manifest and its capability. Nothing is written when
/// the address is not acceptable or the name is taken.
pub fn add_api(project: &Path, api: &NewApi) -> Result<Plan> {
    let plan = plan(api)?;
    ensure_outbound(project)?;
    let mut document = read_project(project)?;
    let manifest = manifest_path(project, &api.name);
    let outbound = document["outbound"]
        .as_table_mut()
        .context("[outbound] in symbiont.toml is not a section")?;
    let taken = outbound
        .get("capabilities")
        .and_then(Item::as_table)
        .is_some_and(|capabilities| capabilities.contains_key(&api.name));
    if manifest.exists() || taken {
        bail!(
            "there is already a tool called {}; remove it first with `alwaysbot tools remove {}`",
            api.name,
            api.name
        );
    }

    let mut capability = Table::new();
    capability["tool"] = value(&api.name);
    capability["origin"] = value(&plan.origin);
    capability["method"] = value(&plan.method);
    capability["path_prefix"] = value(&plan.path_prefix);
    if api.local {
        capability["private_origin"] = value(true);
    }
    if let Some(variable) = &api.key_env {
        let mut credential = Table::new();
        credential["source"] = value("environment");
        credential["variable"] = value(variable);
        credential["version"] = value("v1");
        child(outbound, "credentials").insert(&api.name, Item::Table(credential));
        capability["credential"] = value(&api.name);
        capability["header"] = value(&api.header);
        capability["prefix"] = value(&api.prefix);
    }
    capability["allowed_query_keys"] = value(Array::from_iter(plan.query_keys.iter()));
    capability["max_requests"] = value(16);
    capability["max_request_bytes"] = value(4096);
    capability["max_response_bytes"] = value(65536);
    capability["timeout_seconds"] = value(20);
    child(outbound, "capabilities").insert(&api.name, Item::Table(capability));

    if let Some(folder) = manifest.parent() {
        fs::create_dir_all(folder)
            .with_context(|| format!("could not create {}", folder.display()))?;
    }
    alwaysbot_core::private::replace(&manifest, &plan.manifest)
        .with_context(|| format!("could not write {}", manifest.display()))?;
    write_project(project, &document)?;
    // Under "ask first" a new tool asks too, like every other.
    if permissions::current(project) == Some(Preset::Ask) {
        permissions::sync_manifests(project, true)?;
    }
    Ok(plan)
}

/// A tool served by AlwaysBot's own bridge on this computer (calendar,
/// mail, local MCP servers), with a manifest written by its module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTool {
    pub name: String,
    pub manifest: String,
    /// `http://127.0.0.1:PORT`.
    pub origin: String,
    pub path_prefix: String,
    pub query_keys: Vec<String>,
    /// The variable the bridge's token is read from.
    pub key_env: String,
}

/// Writes (or replaces) a bridge tool's manifest and its capability: GET to
/// one loopback origin and path, the listed query keys, the bridge's token
/// in the authorization header.
pub fn install_local(project: &Path, tool: &LocalTool) -> Result<()> {
    if !is_identifier(&tool.name, 40) {
        bail!("`{}` is not a usable tool name", tool.name);
    }
    ensure_outbound(project)?;
    let mut document = read_project(project)?;
    let outbound = document["outbound"]
        .as_table_mut()
        .context("[outbound] in symbiont.toml is not a section")?;
    let mut credential = Table::new();
    credential["source"] = value("environment");
    credential["variable"] = value(&tool.key_env);
    credential["version"] = value("v1");
    child(outbound, "credentials").insert(&tool.name, Item::Table(credential));
    let mut capability = Table::new();
    capability["tool"] = value(&tool.name);
    capability["origin"] = value(&tool.origin);
    capability["method"] = value("GET");
    capability["path_prefix"] = value(&tool.path_prefix);
    capability["private_origin"] = value(true);
    capability["credential"] = value(&tool.name);
    capability["header"] = value("authorization");
    capability["prefix"] = value("Bearer ");
    capability["allowed_query_keys"] = value(Array::from_iter(tool.query_keys.iter()));
    capability["max_requests"] = value(16);
    capability["max_request_bytes"] = value(8192);
    capability["max_response_bytes"] = value(65536);
    capability["timeout_seconds"] = value(60);
    child(outbound, "capabilities").insert(&tool.name, Item::Table(capability));

    let manifest = manifest_path(project, &tool.name);
    if let Some(folder) = manifest.parent() {
        fs::create_dir_all(folder)
            .with_context(|| format!("could not create {}", folder.display()))?;
    }
    alwaysbot_core::private::replace(&manifest, &tool.manifest)
        .with_context(|| format!("could not write {}", manifest.display()))?;
    write_project(project, &document)?;
    permissions::sync_manifests(project, permissions::current(project) == Some(Preset::Ask))?;
    Ok(())
}

/// Removes a tool: its manifest, its page file, its capability and its key
/// reference.
/// Returns whether there was anything to remove.
pub fn remove(project: &Path, name: &str) -> Result<bool> {
    if !is_identifier(name, 40) {
        bail!("`{name}` is not a tool name");
    }
    let mut found = false;
    let manifest = manifest_path(project, name);
    if manifest.exists() {
        fs::remove_file(&manifest)
            .with_context(|| format!("could not remove {}", manifest.display()))?;
        found = true;
    }
    let page = source_page::page_file(&project.join("tools"), name);
    if page.exists() {
        fs::remove_file(&page).with_context(|| format!("could not remove {}", page.display()))?;
        found = true;
    }
    let mut document = read_project(project)?;
    let mut changed = false;
    if let Some(outbound) = document.get_mut("outbound").and_then(Item::as_table_mut) {
        for section in ["capabilities", "credentials"] {
            if let Some(table) = outbound.get_mut(section).and_then(Item::as_table_mut) {
                changed |= table.remove(name).is_some();
            }
        }
    }
    if changed {
        write_project(project, &document)?;
    }
    Ok(found || changed)
}

/// One tool, as `alwaysbot tools list` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub description: String,
    /// What it may reach, in words.
    pub reach: String,
    /// Every call waits for the user's yes.
    pub asks: bool,
}

/// The tools in the project, by name.
pub fn list(project: &Path) -> Result<Vec<Listed>> {
    let document = read_project(project)?;
    let capabilities = document
        .get("outbound")
        .and_then(|outbound| outbound.get("capabilities"))
        .and_then(Item::as_table);
    let credentials = document
        .get("outbound")
        .and_then(|outbound| outbound.get("credentials"))
        .and_then(Item::as_table);

    let mut tools = Vec::new();
    let entries = match fs::read_dir(project.join("tools")) {
        Ok(entries) => entries,
        Err(_) => return Ok(tools),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_manifest = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".clad.toml"));
        if !is_manifest {
            continue;
        }
        let Ok(manifest) = fs::read_to_string(&path)
            .unwrap_or_default()
            .parse::<DocumentMut>()
        else {
            continue;
        };
        let text =
            |item: Option<&Item>| item.and_then(Item::as_str).unwrap_or_default().to_string();
        let tool = manifest.get("tool");
        let name = text(tool.and_then(|tool| tool.get("name")));
        if name.is_empty() {
            continue;
        }
        let http = manifest.get("http");
        let reach = if let Some(http) = http {
            let capability_name = text(http.get("capability"));
            match capabilities.and_then(|all| all.get(&capability_name)) {
                Some(capability) => {
                    let mut reach = format!(
                        "{} {}{}",
                        text(capability.get("method")),
                        text(capability.get("origin")),
                        text(capability.get("path_prefix"))
                    );
                    let variable = capability
                        .get("credential")
                        .and_then(Item::as_str)
                        .and_then(|credential| credentials?.get(credential)?.get("variable"))
                        .and_then(Item::as_str);
                    if let Some(variable) = variable {
                        // `symbi up` also reads the project's `.env`.
                        let set =
                            alwaysbot_core::symbiont_env::lookup_in(project, variable, variable)
                                .is_some();
                        let state = if set { "set" } else { "NOT set here" };
                        let _ = write!(reach, ", key from ${variable} ({state})");
                    }
                    if capability
                        .get("private_origin")
                        .and_then(Item::as_bool)
                        .unwrap_or(false)
                    {
                        reach.push_str(", on your own network");
                    }
                    reach
                }
                None => "the web, but it has no capability in symbiont.toml, so it will not run"
                    .to_string(),
            }
        } else if manifest.get("source").is_some() {
            "the folders you shared with the bot, read only".to_string()
        } else {
            "a program on this computer (see its manifest)".to_string()
        };
        let mut reach = reach;
        match source_page::PageRule::load(&project.join("tools"), &name) {
            Some(Ok(rule)) => {
                let _ = write!(
                    reach,
                    "; the Info Sheet offers \"Open in {}\"",
                    rule.label()
                );
            }
            Some(Err(why)) => {
                let _ = write!(reach, "; its page file is ignored: {why}");
            }
            None => {}
        }
        let asks = tool
            .and_then(|tool| tool.get("human_approval"))
            .and_then(Item::as_bool)
            .unwrap_or(false);
        tools.push(Listed {
            name,
            description: text(tool.and_then(|tool| tool.get("description"))),
            reach,
            asks,
        });
    }
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(tools)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(name: &str, url: &str) -> NewApi {
        NewApi {
            name: name.to_string(),
            url: url.to_string(),
            description: "Look something up in a test service.".to_string(),
            header: "authorization".to_string(),
            prefix: "Bearer ".to_string(),
            ..NewApi::default()
        }
    }

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("symbiont.toml"),
            "[runtime]\nname = \"x\"\n",
        )
        .unwrap();
        dir
    }

    #[test]
    fn works_out_the_narrowest_capability() {
        let plan = plan(&api(
            "stock",
            "https://API.example.com/v2/quotes/{symbol}/daily?range={range}&format=json",
        ))
        .unwrap();
        assert_eq!(plan.origin, "https://api.example.com");
        assert_eq!(plan.path_prefix, "/v2/quotes/");
        assert_eq!(plan.query_keys, ["range", "format"]);
        assert_eq!(plan.args, ["symbol", "range"]);
        assert!(plan.manifest.contains("capability = \"stock\""));
        assert!(plan.manifest.contains("[args.symbol]"));
        assert!(plan.manifest.contains("method = \"GET\""));

        let fixed = super::plan(&api("joke", "https://jokes.example.org/random")).unwrap();
        assert_eq!(fixed.path_prefix, "/random");
        assert!(fixed.args.is_empty());
        assert!(fixed.query_keys.is_empty());
        let ported = super::plan(&api("svc", "https://example.com:8443/v1/x")).unwrap();
        assert_eq!(ported.origin, "https://example.com:8443");
    }

    #[test]
    fn refuses_addresses_that_could_reach_too_much() {
        let refused = |url: &str, expected: &str| {
            let error = plan(&api("thing", url)).unwrap_err().to_string();
            assert!(error.contains(expected), "{url}: {error}");
        };
        refused("http://api.example.com/x", "https://");
        refused("https://{host}/x", "host of the address must be fixed");
        refused("https://api.example.com.{tld}/x", "must be fixed");
        refused(
            "https://user:pw@api.example.com/x",
            "user names and passwords",
        );
        refused("https://127.0.0.1/x", "--local");
        refused("https://192.168.1.20/x", "--local");
        refused("https://169.254.169.254/latest", "--local");
        refused("https://100.100.100.200/x", "--local");
        refused("https://[::1]/x", "--local");
        refused("https://localhost/x", "--local");
        refused("https://nas.local/x", "--local");
        refused("https://intranet/x", "--local");
        refused("https://api.example.com/a/../b", "plain");
        refused("https://api.example.com/x?q={a}{b}", "exactly one");
        refused("https://api.example.com/x?q=1&q=2", "twice");
        refused("https://api.example.com/x/{Bad}", "argument name");
        refused("https://api.example.com/x#frag", "#");
        refused("ftp://api.example.com/x", "https://");
    }

    #[test]
    fn local_services_need_saying_so_and_an_exact_number() {
        let mut home = api("lights", "http://192.168.1.20:8123/api/states/{entity}");
        assert!(plan(&home).is_err());
        home.local = true;
        let plan = super::plan(&home).unwrap();
        assert_eq!(plan.origin, "http://192.168.1.20:8123");
        assert_eq!(plan.path_prefix, "/api/states/");

        let mut named = api("lights", "http://homeassistant.local:8123/api/states");
        named.local = true;
        assert!(super::plan(&named)
            .unwrap_err()
            .to_string()
            .contains("number"));
        let mut public = api("lights", "https://api.example.com/x");
        public.local = true;
        assert!(super::plan(&public).is_err());
    }

    #[test]
    fn keys_are_named_never_given() {
        let mut keyed = api("news", "https://api.example.com/v1/top?country={country}");
        keyed.key_env = Some("sk-live-1234".to_string());
        assert!(plan(&keyed).unwrap_err().to_string().contains("NAME"));
        keyed.key_env = Some("NEWS_API_KEY".to_string());
        keyed.header = "x-api-key".to_string();
        keyed.prefix = String::new();

        let dir = project();
        let plan = add_api(dir.path(), &keyed).unwrap();
        assert!(!plan.manifest.contains("NEWS_API_KEY"));
        let config = fs::read_to_string(dir.path().join("symbiont.toml")).unwrap();
        assert!(config.contains("[outbound.credentials.news]"), "{config}");
        assert!(config.contains("variable = \"NEWS_API_KEY\""));
        assert!(config.contains("header = \"x-api-key\""));
        assert!(config.contains("allowed_query_keys = [\"country\"]"));
        // The rest of the file and the built-in tools' capabilities stay.
        assert!(config.contains("[runtime]"));
        assert!(config.contains("[outbound.capabilities.weather]"));
    }

    #[test]
    fn free_text_only_goes_in_the_query() {
        let mut search = api("search", "https://api.example.com/find?q={query}");
        search.text_args = vec!["query".to_string()];
        let plan = plan(&search).unwrap();
        assert!(plan.manifest.contains("type = \"literal_text\""));

        let mut in_path = api("search", "https://api.example.com/find/{query}");
        in_path.text_args = vec!["query".to_string()];
        assert!(super::plan(&in_path).is_err());
    }

    #[test]
    fn adds_lists_and_removes_a_tool() {
        let dir = project();
        fs::create_dir_all(dir.path().join("tools")).unwrap();
        for (name, content) in crate::scaffold::TOOLS {
            fs::write(dir.path().join("tools").join(name), content).unwrap();
        }
        assert!(ensure_outbound(dir.path()).unwrap());
        assert!(!ensure_outbound(dir.path()).unwrap());

        let joke = api("joke", "https://jokes.example.org/random?lang={lang}");
        add_api(dir.path(), &joke).unwrap();
        let again = add_api(dir.path(), &joke).unwrap_err().to_string();
        assert!(again.contains("already"), "{again}");

        let tools = list(dir.path()).unwrap();
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "find_place",
                "grep_files",
                "joke",
                "list_files",
                "read_file",
                "weather"
            ]
        );
        let reach = |name: &str| &tools.iter().find(|tool| tool.name == name).unwrap().reach;
        assert_eq!(reach("joke"), "GET https://jokes.example.org/random");
        assert_eq!(
            reach("weather"),
            "GET https://api.open-meteo.com/v1/forecast"
        );
        assert!(reach("read_file").contains("read only"));

        assert!(remove(dir.path(), "joke").unwrap());
        assert!(!remove(dir.path(), "joke").unwrap());
        let config = fs::read_to_string(dir.path().join("symbiont.toml")).unwrap();
        assert!(!config.contains("joke"));
        assert!(config.contains("[outbound.capabilities.weather]"));
    }

    #[test]
    fn the_built_in_profile_is_valid_and_covers_its_tools() {
        let profile: toml::Value = toml::from_str(OUTBOUND).unwrap();
        let capabilities = profile["outbound"]["capabilities"].as_table().unwrap();
        for (name, content) in crate::scaffold::TOOLS {
            let manifest: toml::Value = toml::from_str(content).unwrap();
            let Some(http) = manifest.get("http") else {
                continue;
            };
            let capability = &capabilities[http["capability"].as_str().unwrap()];
            assert_eq!(capability["method"].as_str(), Some("GET"), "{name}");
            let url = http["url"].as_str().unwrap();
            let origin = capability["origin"].as_str().unwrap();
            let prefix = capability["path_prefix"].as_str().unwrap();
            assert!(url.starts_with(&format!("{origin}{prefix}?")), "{name}");
            assert!(origin.starts_with("https://"), "{name}");
            // Every query key the manifest sends is allowed, and no other.
            let sent: Vec<&str> = url
                .split_once('?')
                .unwrap()
                .1
                .split('&')
                .map(|pair| pair.split('=').next().unwrap())
                .collect();
            let allowed: Vec<&str> = capability["allowed_query_keys"]
                .as_array()
                .unwrap()
                .iter()
                .map(|key| key.as_str().unwrap())
                .collect();
            let mut sorted = (sent.clone(), allowed.clone());
            sorted.0.sort_unstable();
            sorted.1.sort_unstable();
            assert_eq!(sorted.0, sorted.1, "{name}");
        }
    }

    #[test]
    fn a_tool_that_changes_things_always_asks_first() {
        let mut light = api(
            "set_light",
            "http://127.0.0.1:8123/api/services/light/{action}",
        );
        light.local = true;
        light.method = "post".to_string();
        light.body = Some(r#"{"entity_id": "light.{room}"}"#.to_string());
        let plan = plan(&light).unwrap();
        assert_eq!(plan.method, "POST");
        assert_eq!(plan.args, ["action", "room"]);
        assert!(plan.manifest.contains("human_approval = true"));
        assert!(plan.manifest.contains("risk_tier = \"medium\""));
        assert!(plan.manifest.contains("method = \"POST\""));
        assert!(plan
            .manifest
            .contains(r#"body_template = '{"entity_id": "light.{room}"}'"#));
        assert!(plan
            .manifest
            .contains("content-type = \"application/json\""));
        let manifest = plan.manifest.parse::<DocumentMut>().unwrap();
        assert!(permissions::changes_things(&manifest));

        let dir = project();
        add_api(dir.path(), &light).unwrap();
        let document = read_project(dir.path()).unwrap();
        assert_eq!(
            document["outbound"]["capabilities"]["set_light"]["method"].as_str(),
            Some("POST")
        );
        let listed = list(dir.path()).unwrap();
        assert!(listed
            .iter()
            .any(|tool| tool.name == "set_light" && tool.asks));

        // Leaving "ask first" does not take the flag off it.
        permissions::apply(dir.path(), Preset::Ask).unwrap();
        permissions::apply(dir.path(), Preset::Open).unwrap();
        let text = fs::read_to_string(manifest_path(dir.path(), "set_light")).unwrap();
        assert!(text.contains("human_approval = true"));
    }

    #[test]
    fn bodies_keep_arguments_inside_strings() {
        let mut call = api("notify", "https://ntfy.example.com/alerts");
        call.method = "POST".to_string();
        for bad in [
            r#"{"level": {level}}"#,
            r#"{"a": "{x}""#,
            r#"{"a": "{Bad}"}"#,
        ] {
            call.body = Some(bad.to_string());
            assert!(plan(&call).is_err(), "{bad}");
        }
        call.body = Some(r#"{"message": "{message}", "tags": ["bot"]}"#.to_string());
        call.text_args = vec!["message".to_string()];
        let plan = plan(&call).unwrap();
        assert!(plan.manifest.contains("[args.message]"));
        assert!(plan.manifest.contains("type = \"literal_text\""));

        let mut get = api("lookup", "https://api.example.com/v1/lookup");
        get.body = Some("{}".to_string());
        assert!(super::plan(&get).is_err(), "a GET has no body");
        get.body = None;
        get.method = "TRACE".to_string();
        assert!(super::plan(&get).is_err());
    }

    #[test]
    fn the_runtime_itself_is_off_limits() {
        let mut approve = api(
            "approve",
            "http://127.0.0.1:8080/api/v1/approvals/{id}/approve",
        );
        approve.local = true;
        approve.method = "POST".to_string();
        approve.reserved = vec!["http://127.0.0.1:8080".to_string()];
        let error = plan(&approve).unwrap_err().to_string();
        assert!(error.contains("approval"), "{error}");
    }

    #[test]
    fn under_ask_first_a_new_tool_asks_too() {
        let dir = project();
        permissions::apply(dir.path(), Preset::Ask).unwrap();
        add_api(
            dir.path(),
            &api("quote", "https://api.example.com/v1/quote/{symbol}"),
        )
        .unwrap();
        let text = fs::read_to_string(manifest_path(dir.path(), "quote")).unwrap();
        assert!(text.contains("human_approval = true"));
    }

    // Symbiont runs on Linux only; its source roots are Unix paths.
    #[cfg(unix)]
    #[test]
    fn shares_vaults_with_the_file_tools_and_keeps_other_roots() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("symbiont");
        let vault_dir = dir.path().join("jnotes");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&vault_dir).unwrap();
        let vault = Vault {
            path: vault_dir.clone(),
            write: true,
        };
        // No project: nothing to do.
        assert!(!share_vaults(&dir.path().join("none"), std::slice::from_ref(&vault)).unwrap());

        fs::write(
            project.join("symbiont.toml"),
            "[sandbox]\n# keep me\ntier = \"landlock\"\n\n[sandbox.roots]\nsource_roots = [\"/srv/code:/workspace/code:ro\"]\n",
        )
        .unwrap();
        let missing = Vault {
            path: dir.path().join("gone"),
            write: false,
        };
        assert!(share_vaults(&project, &[vault.clone(), missing]).unwrap());
        let roots = source_roots(&project).unwrap();
        assert_eq!(
            roots,
            [
                "/srv/code:/workspace/code:ro".to_string(),
                format!("{}:/workspace/notes/jnotes:ro", vault_dir.display()),
            ]
        );
        let text = fs::read_to_string(project.join("symbiont.toml")).unwrap();
        assert!(text.contains("# keep me"));
        // The file parses for Symbiont's own config shape.
        let parsed: toml::Value = toml::from_str(&text).unwrap();
        assert_eq!(parsed["sandbox"]["tier"].as_str(), Some("landlock"));

        // Unchanged vaults change nothing; removing them removes their roots.
        assert!(!share_vaults(&project, std::slice::from_ref(&vault)).unwrap());
        assert!(share_vaults(&project, &[]).unwrap());
        assert_eq!(
            source_roots(&project).unwrap(),
            ["/srv/code:/workspace/code:ro"]
        );
    }

    // Symbiont runs on Linux only; its source roots are Unix paths.
    #[cfg(unix)]
    #[test]
    fn adds_a_roots_section_to_a_fresh_project() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("symbiont.toml"),
            "[sandbox]\ntier = \"landlock\"\n\n[storage]\ntype = \"sqlite\"\n",
        )
        .unwrap();
        let vault = Vault {
            path: dir.path().to_path_buf(),
            write: false,
        };
        assert!(share_vaults(dir.path(), &[vault]).unwrap());
        let text = fs::read_to_string(dir.path().join("symbiont.toml")).unwrap();
        assert!(text.contains("[sandbox.roots]"), "{text}");
        let parsed: toml::Value = toml::from_str(&text).unwrap();
        assert_eq!(
            parsed["sandbox"]["roots"]["source_roots"][0]
                .as_str()
                .unwrap(),
            notes::sandbox_roots(&[Vault {
                path: dir.path().to_path_buf(),
                write: false
            }])[0]
        );
    }
}
