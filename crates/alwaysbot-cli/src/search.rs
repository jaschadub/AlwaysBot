//! `alwaysbot search`: choosing who answers the `search` tool, turning the
//! page reader and the browser on and off, and saying how it all stands.
//!
//! What goes into the Symbiont project is worked out in
//! `alwaysbot_core::web`; this writes it (a manifest in `tools/` and a
//! capability under `[outbound]`) and keeps `[search]` in the
//! configuration in step.

use std::path::Path;
use std::time::Duration;

use alwaysbot_core::config::BrainKind;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::permissions::{self, Preset};
use alwaysbot_core::symbiont_env;
use alwaysbot_core::symbiont_setup::{self, Readiness};
use alwaysbot_core::web::{
    self, Provider, ToolPlan, BROWSER_TOOL, HELPER_TOKEN_ENV, READER_TOOL, SEARCH_TOOL,
};
use alwaysbot_core::Config;
use anyhow::{bail, Context, Result};
use toml_edit::{value, Array, Item, Table};

use crate::tools;

/// Writes a tool's manifest and its capability, replacing any earlier
/// version of the same tool.
pub fn write_tool(project: &Path, plan: &ToolPlan) -> Result<()> {
    tools::remove(project, plan.name)?;
    tools::ensure_outbound(project)?;
    let mut document = tools::read_project(project)?;
    let outbound = document["outbound"]
        .as_table_mut()
        .context("[outbound] in symbiont.toml is not a section")?;
    let cap = &plan.capability;
    let mut capability = Table::new();
    capability["tool"] = value(plan.name);
    capability["origin"] = value(&cap.origin);
    capability["method"] = value(cap.method);
    capability["path_prefix"] = value(&cap.path_prefix);
    if cap.private_origin {
        capability["private_origin"] = value(true);
    }
    if let Some(key) = &cap.credential {
        let mut credential = Table::new();
        credential["source"] = value("environment");
        credential["variable"] = value(&key.variable);
        credential["version"] = value("v1");
        tools::child(outbound, "credentials").insert(plan.name, Item::Table(credential));
        capability["credential"] = value(plan.name);
        capability["header"] = value(key.header);
        capability["prefix"] = value(key.prefix);
    }
    capability["allowed_query_keys"] = value(cap.query_keys.iter().copied().collect::<Array>());
    capability["max_requests"] = value(i64::from(cap.max_requests));
    capability["max_request_bytes"] = value(i64::from(cap.max_request_bytes));
    capability["max_response_bytes"] = value(i64::from(cap.max_response_bytes));
    capability["timeout_seconds"] = value(i64::from(cap.timeout_seconds));
    tools::child(outbound, "capabilities").insert(plan.name, Item::Table(capability));

    let manifest = tools::manifest_path(project, plan.name);
    if let Some(folder) = manifest.parent() {
        std::fs::create_dir_all(folder)
            .with_context(|| format!("could not create {}", folder.display()))?;
    }
    alwaysbot_core::private::replace(&manifest, &plan.manifest)
        .with_context(|| format!("could not write {}", manifest.display()))?;
    tools::write_project(project, &document)?;
    if permissions::current(project) == Some(Preset::Ask) {
        permissions::sync_manifests(project, true)?;
    }
    Ok(())
}

/// Brings an older search manifest's description up to the current one,
/// which tells the model when to search; everything else in it stays as
/// it is. Returns whether it changed.
pub fn refresh_description(project: &Path) -> Result<bool> {
    let manifest = tools::manifest_path(project, SEARCH_TOOL);
    let Ok(text) = std::fs::read_to_string(&manifest) else {
        return Ok(false);
    };
    let mut document = text
        .parse::<toml_edit::DocumentMut>()
        .with_context(|| format!("{} is not valid TOML", manifest.display()))?;
    let Some(tool) = document.get_mut("tool").and_then(Item::as_table_mut) else {
        return Ok(false);
    };
    if tool.get("description").and_then(Item::as_str) == Some(web::SEARCH_DESCRIPTION) {
        return Ok(false);
    }
    tool["description"] = value(web::SEARCH_DESCRIPTION);
    alwaysbot_core::private::replace(&manifest, document.to_string())
        .with_context(|| format!("could not write {}", manifest.display()))?;
    Ok(true)
}

/// Makes sure the helper's token is in the project's `.env`.
fn ensure_token(project: &Path) -> Result<()> {
    let token = crate::runtime::secret()?;
    symbiont_env::add_missing(project, &[(HELPER_TOKEN_ENV, token)]).with_context(|| {
        format!(
            "could not write {}",
            symbiont_env::env_file(project).display()
        )
    })?;
    Ok(())
}

fn need_project(project: &Path) -> Result<()> {
    if !project.join("symbiont.toml").exists() {
        bail!(
            "{}",
            Readiness::here().no_project("web lookups run as Symbiont tools")
        );
    }
    Ok(())
}

/// The helper may not share a port with the Symbiont runtime: a tool there
/// could answer its own approvals.
fn check_helper_port(config: &Config) -> Result<()> {
    let port = config.search.helper_port;
    let symbiont = &config.brain.symbiont;
    let taken = [&symbiont.url, &symbiont.api_url]
        .into_iter()
        .filter_map(|url| crate::runtime::port_of(url))
        .any(|p| p == port);
    if port < 1024 || taken {
        bail!(
            "search.helper_port {port} cannot be used: pick a free port above 1023 that \
             Symbiont does not use"
        );
    }
    Ok(())
}

fn command_program(config: &Config) -> String {
    config
        .brain
        .claude_code
        .command
        .first()
        .cloned()
        .unwrap_or_else(|| "claude".to_string())
}

/// `alwaysbot search use <provider>`.
pub fn use_provider(
    paths: &Paths,
    mut config: Config,
    provider: Provider,
    url: Option<String>,
    key_env: Option<String>,
) -> Result<()> {
    let project = paths.symbiont();
    if provider != Provider::Off {
        need_project(&project)?;
    }
    config.search.provider = provider;
    if let Some(url) = url {
        config.search.searxng_url = url;
    }
    if let Some(key_env) = key_env {
        config.search.key_env = key_env;
    }
    if provider == Provider::Agent {
        check_helper_port(&config)?;
        let program = command_program(&config);
        if !crate::doctor::installed(&program) {
            bail!(
                "`{program}` is not installed. The agent provider uses Claude Code; install \
                 it and sign in, or pick another provider. Codex, Cursor and opencode are left \
                 out: they cannot be started with only their web tools"
            );
        }
    }
    // Checked before anything is written.
    let plan = web::search_tool(&config.search).map_err(anyhow::Error::msg)?;
    match &plan {
        Some(plan) => {
            write_tool(&project, plan)?;
            if provider == Provider::Agent {
                ensure_token(&project)?;
            }
        }
        None => {
            if project.join("symbiont.toml").exists() {
                tools::remove(&project, SEARCH_TOOL)?;
            }
        }
    }
    config
        .save(&paths.config())
        .with_context(|| format!("could not save {}", paths.config().display()))?;

    let Some(plan) = plan else {
        println!("Web search is off. Restart `symbi up` for it to take effect.");
        return Ok(());
    };
    let cap = &plan.capability;
    println!(
        "Search: {}. The tool may send {} requests to {}{} and nowhere else.",
        provider.title(),
        cap.method,
        cap.origin,
        cap.path_prefix
    );
    println!("Search words go {}.", provider.where_queries_go());
    if let Some(variable) = config.search.key_variable() {
        if symbiont_env::lookup_in(&project, &variable, &variable).is_some() {
            println!("Its key comes from ${variable}, which is set.");
        } else {
            println!(
                "Its key comes from ${variable}, which is not set yet: add \
                 {variable}=<your key> to {} (or to `symbi up`'s environment).",
                symbiont_env::env_file(&project).display()
            );
        }
    }
    if provider == Provider::Agent {
        println!(
            "Claude Code gets only the question, never your memory or notes, and only its \
             web search and web fetch tools. `alwaysbot symbiont up` starts the helper that \
             runs it; if you start `symbi up` yourself, run `alwaysbot search serve` too."
        );
    }
    print_brain_note(&config);
    println!("Restart `symbi up` for it to take effect. `alwaysbot search status` checks it.");
    Ok(())
}

/// `alwaysbot search reader on|off`.
pub fn reader(paths: &Paths, mut config: Config, on: bool) -> Result<()> {
    let project = paths.symbiont();
    if on {
        need_project(&project)?;
        check_helper_port(&config)?;
        write_tool(&project, &web::reader_tool(&config.search))?;
        ensure_token(&project)?;
    } else if project.join("symbiont.toml").exists() {
        tools::remove(&project, READER_TOOL)?;
        if !config.search.browser {
            alwaysbot_core::links::forget_user_links(paths);
        }
    }
    config.search.reader = on;
    config
        .save(&paths.config())
        .with_context(|| format!("could not save {}", paths.config().display()))?;
    if on {
        println!(
            "The page reader is on. It opens only links you sent in this conversation or \
             that a search returned, never addresses on this computer or your home \
             network, and reads text only."
        );
        println!(
            "`alwaysbot symbiont up` starts its helper; if you start `symbi up` yourself, run \
             `alwaysbot search serve` too."
        );
        print_brain_note(&config);
    } else {
        println!("The page reader is off.");
    }
    println!("Restart `symbi up` for it to take effect.");
    Ok(())
}

/// Whether the sandboxed browser can work here, as one line.
#[cfg(target_os = "linux")]
fn browser_found(config: &Config) -> Result<String, String> {
    alwaysbot_core::browser::find(&config.search.browser_program)
        .map(|program| program.display().to_string())
        .map_err(|why| why.to_string())
}

#[cfg(not(target_os = "linux"))]
fn browser_found(_config: &Config) -> Result<String, String> {
    Err("the browser works only on Linux so far: its sandbox is Landlock".to_string())
}

/// `alwaysbot search browser on|off`.
pub fn browser(paths: &Paths, mut config: Config, on: bool, program: Option<String>) -> Result<()> {
    let project = paths.symbiont();
    if let Some(program) = program {
        config.search.browser_program = program;
    }
    let mut found = String::new();
    if on {
        found = browser_found(&config).map_err(anyhow::Error::msg)?;
        need_project(&project)?;
        check_helper_port(&config)?;
        write_tool(&project, &web::browser_tool(&config.search))?;
        ensure_token(&project)?;
    } else {
        if project.join("symbiont.toml").exists() {
            tools::remove(&project, BROWSER_TOOL)?;
        }
        if !config.search.reader {
            alwaysbot_core::links::forget_user_links(paths);
        }
    }
    config.search.browser = on;
    config
        .save(&paths.config())
        .with_context(|| format!("could not save {}", paths.config().display()))?;
    if on {
        println!("The browser is on, using {found} with an empty profile of its own.");
        println!(
            "It never uses your own browser profile or sign-ins, only reads, and asks you before \
             every page. `alwaysbot search browse <address>` shows what the bot would read."
        );
        println!(
            "`alwaysbot symbiont up` starts its helper; if you start `symbi up` yourself, run \
             `alwaysbot search serve` too."
        );
        print_brain_note(&config);
    } else {
        println!("The browser is off.");
    }
    println!("Restart `symbi up` for it to take effect.");
    Ok(())
}

/// `alwaysbot search browse <url>`: the browser by hand.
#[cfg(target_os = "linux")]
pub async fn browse(config: &Config, url: &str) -> Result<()> {
    let url = alwaysbot_core::links::normalize(url)?;
    let page = crate::browser::Opener::new(&config.search.browser_program)
        .map_err(anyhow::Error::msg)?
        .open(&url)
        .await
        .map_err(anyhow::Error::msg)?;
    let text = |name: &str| page[name].as_str().unwrap_or_default().to_string();
    println!("{}\n{}\n\n{}", text("title"), text("url"), text("text"));
    if page["cut"] == true {
        println!("[cut here]");
    }
    let links = page["links"].as_array().cloned().unwrap_or_default();
    if !links.is_empty() {
        println!("\nLinks:");
        for link in links {
            println!(
                "  {}: {}",
                link["text"].as_str().unwrap_or_default(),
                link["url"].as_str().unwrap_or_default()
            );
        }
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub async fn browse(config: &Config, _url: &str) -> Result<()> {
    match browser_found(config) {
        Err(why) => bail!(why),
        Ok(_) => Ok(()),
    }
}

fn print_brain_note(config: &Config) {
    if config.brain.kind != BrainKind::Symbiont {
        let switch = match Readiness::here().switch() {
            Some(switch) => format!("To switch, {switch}; it can use the same local model."),
            None => format!("{}.", symbiont_setup::UNAVAILABLE),
        };
        println!(
            "Note: only the symbiont brain uses these tools; the {} brain does not. {switch}",
            config.brain.kind.as_str()
        );
    }
}

/// How sure a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Note,
    Warn,
}

/// What `search status` and `doctor` say about web lookups.
pub async fn findings(paths: &Paths, config: &Config) -> Vec<(Level, String)> {
    let mut found = Vec::new();
    let search = &config.search;
    let project = paths.symbiont();
    let installed = |tool: &str| tools::manifest_path(&project, tool).exists();

    match search.provider {
        Provider::Off => found.push((
            Level::Note,
            "web search is off (`alwaysbot search use searxng|brave|tavily|ollama|agent`)"
                .to_string(),
        )),
        provider => {
            if installed(SEARCH_TOOL) {
                found.push((
                    Level::Ok,
                    format!(
                        "web search through {}; search words go {}",
                        provider.title(),
                        provider.where_queries_go()
                    ),
                ));
            } else {
                found.push((
                    Level::Warn,
                    format!(
                        "web search is set to {provider} but the tool is missing from the \
                         Symbiont project; run `alwaysbot search use {provider}` again"
                    ),
                ));
            }
        }
    }
    if let Some(variable) = search.key_variable() {
        if symbiont_env::lookup_in(&project, &variable, &variable).is_some() {
            found.push((Level::Ok, format!("search key in ${variable}")));
        } else {
            found.push((
                Level::Warn,
                format!(
                    "${variable} is not set: add {variable}=<your key> to {}",
                    symbiont_env::env_file(&project).display()
                ),
            ));
        }
    }
    if search.provider == Provider::Searxng {
        found.push(check_searxng(&search.searxng_url).await);
    }
    if search.provider == Provider::Agent {
        let program = command_program(config);
        if crate::doctor::installed(&program) {
            found.push((Level::Ok, format!("`{program}` is installed for searches")));
        } else {
            found.push((
                Level::Warn,
                format!("`{program}` is not installed, so the agent provider cannot search"),
            ));
        }
    }
    if search.reader {
        if installed(READER_TOOL) {
            found.push((
                Level::Ok,
                "page reader: opens links you sent or a search returned".to_string(),
            ));
        } else {
            found.push((
                Level::Warn,
                "the page reader is on but its tool is missing; run `alwaysbot search reader on` again"
                    .to_string(),
            ));
        }
    }
    if search.browser {
        if !installed(BROWSER_TOOL) {
            found.push((
                Level::Warn,
                "the browser is on but its tool is missing; run `alwaysbot search browser on` again"
                    .to_string(),
            ));
        }
        found.push(match browser_found(config) {
            Ok(program) => (
                Level::Ok,
                format!("browser: {program} with an empty profile; asks before every page"),
            ),
            Err(why) => (Level::Warn, format!("the browser cannot start: {why}")),
        });
    }
    if search.needs_helper() {
        if crate::lookup::helper_answers(search.helper_port).await {
            found.push((
                Level::Ok,
                format!("lookup helper answers on 127.0.0.1:{}", search.helper_port),
            ));
        } else {
            found.push((
                Level::Warn,
                format!(
                    "the lookup helper is not running on 127.0.0.1:{}; `alwaysbot symbiont up` \
                     starts it, or run `alwaysbot search serve`",
                    search.helper_port
                ),
            ));
        }
    }
    let any = search.provider != Provider::Off || search.reader || search.browser;
    if any && config.brain.kind != BrainKind::Symbiont {
        found.push((
            Level::Note,
            format!(
                "web lookups are Symbiont tools; the {} brain does not use them{}",
                config.brain.kind.as_str(),
                match Readiness::here().switch() {
                    Some(switch) => format!("; to switch, {switch}"),
                    None => format!(". {}", symbiont_setup::UNAVAILABLE),
                }
            ),
        ));
    }
    found
}

/// Asks SearXNG for JSON once, to tell a missing server from a server
/// without the JSON format.
async fn check_searxng(url: &str) -> (Level, String) {
    let Ok((origin, path, _)) = web::searxng_origin(url) else {
        return (
            Level::Warn,
            format!(
                "search.searxng_url {url} is not usable; see https://docs.alwaysbot.org/tools/"
            ),
        );
    };
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build();
    let Ok(client) = client else {
        return (Level::Warn, "could not check SearXNG".to_string());
    };
    let answer = client
        .get(format!("{origin}{path}/search"))
        .query(&[("q", "weather"), ("format", "json")])
        .send()
        .await;
    match answer {
        Ok(response) if response.status() == reqwest::StatusCode::FORBIDDEN => (
            Level::Warn,
            format!(
                "SearXNG at {origin} refuses JSON: add `- json` under `search: formats:` in its \
                 settings.yml and restart it (https://docs.alwaysbot.org/tools/)"
            ),
        ),
        Ok(response) if response.status().is_success() => {
            let json = response.json::<serde_json::Value>().await;
            match json {
                Ok(json) if json["results"].as_array().is_some_and(|r| r.is_empty()) => (
                    Level::Warn,
                    format!(
                        "SearXNG answers at {origin} but found nothing for \"weather\", so \
                         every search comes back empty{}; turn on other engines in its \
                         settings.yml or try again later",
                        failing_engines(&json)
                    ),
                ),
                Ok(json) if json.get("results").is_some() => {
                    (Level::Ok, format!("SearXNG answers at {origin}"))
                }
                _ => (
                    Level::Warn,
                    format!("something answers at {origin}, but not like SearXNG"),
                ),
            }
        }
        Ok(response) => (
            Level::Warn,
            format!("SearXNG at {origin} answered {}", response.status()),
        ),
        Err(_) => (
            Level::Warn,
            format!(
                "SearXNG does not answer at {origin}; start it (https://docs.alwaysbot.org/tools/)"
            ),
        ),
    }
}

/// The engines SearXNG says did not answer, as " (google: CAPTCHA, ...)".
fn failing_engines(json: &serde_json::Value) -> String {
    let engines: Vec<String> = json["unresponsive_engines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|engine| {
            let pair = engine.as_array()?;
            let name = pair.first()?.as_str()?;
            let why = pair.get(1).and_then(|w| w.as_str()).unwrap_or("no answer");
            Some(format!("{name}: {why}"))
        })
        .take(5)
        .collect();
    if engines.is_empty() {
        String::new()
    } else {
        format!(" (engines that failed: {})", engines.join(", "))
    }
}

/// `alwaysbot search status`.
pub async fn status(paths: &Paths, config: &Config) {
    for (level, line) in findings(paths, config).await {
        let mark = match level {
            Level::Ok => "ok      ",
            Level::Note => "note    ",
            Level::Warn => "WARNING ",
        };
        println!("  {mark} {line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("symbiont.toml"),
            "[runtime]\nname = \"x\"\n",
        )
        .unwrap();
        dir
    }

    fn capabilities(dir: &Path) -> toml::Value {
        let text = fs::read_to_string(dir.join("symbiont.toml")).unwrap();
        toml::from_str::<toml::Value>(&text).unwrap()["outbound"].clone()
    }

    #[test]
    fn failing_searxng_engines_are_named() {
        let json = serde_json::json!({"results": [], "unresponsive_engines": [
            ["google", "CAPTCHA"], ["duckduckgo", "timeout"]]});
        assert_eq!(
            failing_engines(&json),
            " (engines that failed: google: CAPTCHA, duckduckgo: timeout)"
        );
        assert_eq!(failing_engines(&serde_json::json!({"results": []})), "");
    }

    #[test]
    fn an_old_search_description_is_brought_up_to_date() {
        let dir = project();
        let search = web::SearchConfig {
            provider: Provider::Searxng,
            ..Default::default()
        };
        write_tool(dir.path(), &web::search_tool(&search).unwrap().unwrap()).unwrap();
        assert!(!refresh_description(dir.path()).unwrap());
        let manifest = tools::manifest_path(dir.path(), SEARCH_TOOL);
        let text = fs::read_to_string(&manifest).unwrap();
        let start = text.find("description = ").unwrap();
        let end = start + text[start..].find('\n').unwrap();
        let old = format!(
            "{}description = \"Search the web. Do not use it for general knowledge.\"{}",
            &text[..start],
            &text[end..]
        );
        fs::write(&manifest, &old).unwrap();
        assert!(refresh_description(dir.path()).unwrap());
        let now = fs::read_to_string(&manifest).unwrap();
        assert!(now.contains("look something up online"));
        assert!(now.contains("[http]"));
        assert!(!refresh_description(dir.path()).unwrap());
        // No search tool, nothing to do.
        assert!(!refresh_description(project().path()).unwrap());
    }

    #[test]
    fn a_provider_is_written_and_replaced() {
        let dir = project();
        let mut search = web::SearchConfig {
            provider: Provider::Brave,
            ..Default::default()
        };
        write_tool(dir.path(), &web::search_tool(&search).unwrap().unwrap()).unwrap();
        let outbound = capabilities(dir.path());
        let cap = &outbound["capabilities"]["search"];
        assert_eq!(cap["origin"].as_str(), Some("https://api.search.brave.com"));
        assert_eq!(cap["header"].as_str(), Some("x-subscription-token"));
        assert_eq!(cap["prefix"].as_str(), Some(""));
        assert_eq!(cap["credential"].as_str(), Some("search"));
        assert_eq!(
            outbound["credentials"]["search"]["variable"].as_str(),
            Some("BRAVE_API_KEY")
        );
        // The built-in capabilities are still there.
        assert!(outbound["capabilities"].get("weather").is_some());

        search.provider = Provider::Searxng;
        write_tool(dir.path(), &web::search_tool(&search).unwrap().unwrap()).unwrap();
        let outbound = capabilities(dir.path());
        let cap = &outbound["capabilities"]["search"];
        assert_eq!(cap["origin"].as_str(), Some("http://127.0.0.1:8888"));
        assert_eq!(cap["private_origin"].as_bool(), Some(true));
        assert!(cap.get("credential").is_none());
        assert!(outbound
            .get("credentials")
            .and_then(|c| c.get("search"))
            .is_none());
        let manifest = fs::read_to_string(dir.path().join("tools/search.clad.toml")).unwrap();
        assert!(manifest.contains("127.0.0.1:8888/search?q={query}"));
        let listed = tools::list(dir.path()).unwrap();
        let search = listed.iter().find(|t| t.name == "search").unwrap();
        assert_eq!(
            search.reach,
            "GET http://127.0.0.1:8888/search, on your own network"
        );
        assert!(!search.asks);
    }

    #[test]
    fn a_post_search_does_not_ask_but_does_under_ask() {
        let dir = project();
        let search = web::SearchConfig {
            provider: Provider::Tavily,
            ..Default::default()
        };
        write_tool(dir.path(), &web::search_tool(&search).unwrap().unwrap()).unwrap();
        let cap = &capabilities(dir.path())["capabilities"]["search"];
        assert_eq!(cap["allowed_query_keys"].as_array().unwrap().len(), 0);
        assert_eq!(cap["method"].as_str(), Some("POST"));
        permissions::apply(dir.path(), Preset::Open).unwrap();
        let listed = tools::list(dir.path()).unwrap();
        assert!(!listed.iter().find(|t| t.name == "search").unwrap().asks);
        permissions::apply(dir.path(), Preset::Ask).unwrap();
        let listed = tools::list(dir.path()).unwrap();
        assert!(listed.iter().find(|t| t.name == "search").unwrap().asks);
    }

    #[test]
    fn the_reader_reaches_only_the_helper_with_its_token() {
        let dir = project();
        write_tool(dir.path(), &web::reader_tool(&web::SearchConfig::default())).unwrap();
        ensure_token(dir.path()).unwrap();
        let outbound = capabilities(dir.path());
        let cap = &outbound["capabilities"]["read_page"];
        assert_eq!(cap["origin"].as_str(), Some("http://127.0.0.1:8097"));
        assert_eq!(cap["path_prefix"].as_str(), Some("/v1/read"));
        assert_eq!(
            outbound["credentials"]["read_page"]["variable"].as_str(),
            Some(HELPER_TOKEN_ENV)
        );
        let env = symbiont_env::read(&symbiont_env::env_file(dir.path()));
        let token = env.get(HELPER_TOKEN_ENV).unwrap().clone();
        assert!(token.len() >= 32);
        // A second time keeps the token.
        ensure_token(dir.path()).unwrap();
        let env = symbiont_env::read(&symbiont_env::env_file(dir.path()));
        assert_eq!(env.get(HELPER_TOKEN_ENV), Some(&token));
        assert!(tools::remove(dir.path(), READER_TOOL).unwrap());
        assert!(!dir.path().join("tools/read_page.clad.toml").exists());
    }

    #[test]
    fn the_browser_asks_under_every_preset() {
        let dir = project();
        write_tool(
            dir.path(),
            &web::browser_tool(&web::SearchConfig::default()),
        )
        .unwrap();
        let cap = &capabilities(dir.path())["capabilities"]["browse_page"];
        assert_eq!(cap["origin"].as_str(), Some("http://127.0.0.1:8097"));
        assert_eq!(cap["path_prefix"].as_str(), Some("/v1/browse"));
        for preset in [Preset::Open, Preset::Ask, Preset::Locked, Preset::Open] {
            permissions::apply(dir.path(), preset).unwrap();
            let listed = tools::list(dir.path()).unwrap();
            let tool = listed.iter().find(|t| t.name == BROWSER_TOOL).unwrap();
            assert!(tool.asks, "{preset}");
        }
        assert!(!permissions::repeatable(dir.path(), BROWSER_TOOL));
    }

    #[test]
    fn the_helper_keeps_off_symbiont_ports() {
        let mut config = Config::default();
        assert!(check_helper_port(&config).is_ok());
        config.search.helper_port = 8081;
        assert!(check_helper_port(&config).is_err());
        config.search.helper_port = 80;
        assert!(check_helper_port(&config).is_err());
    }
}
