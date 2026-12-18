//! The web page a tool's answer came from, so the Info Sheet can offer to
//! open it in the browser ("Open in Mealie").
//!
//! A tool declares its page in a file beside its manifest in the Symbiont
//! project, `tools/<tool>.page.toml`:
//!
//! ```toml
//! url = "http://192.168.0.121:9925/g/home/r/{slug}"
//! label = "Mealie"
//! ```
//!
//! `{slug}` is filled in from the arguments the tool was called with. Symbiont
//! reads only `*.clad.toml` files, so the page file never reaches the model or
//! the runtime.
//!
//! The page must be on the same address (scheme, host and port) the tool's
//! own manifest reaches, and placeholders may only stand in the path or the
//! query. Argument values are percent-encoded whole, so a model-chosen value
//! can never change where the link leads: at worst it names another page of
//! the same site. The link is only ever handed to the user's own browser,
//! after a click.

use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;
use url::Url;

/// The button's label is cut to this many characters.
const MAX_LABEL: usize = 30;
/// A built link longer than this is not offered.
const MAX_URL: usize = 2048;

/// A page to offer: "Open in {label}".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePage {
    pub label: String,
    pub url: String,
}

/// A tool's declared page, checked against its manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRule {
    label: String,
    template: String,
    origin: url::Origin,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageFile {
    url: String,
    #[serde(default)]
    label: Option<String>,
}

/// The file that declares `tool`'s page.
pub fn page_file(tools: &Path, tool: &str) -> std::path::PathBuf {
    tools.join(format!("{tool}.page.toml"))
}

/// Replaces every `{name}` with `x`, so a template parses as an address.
fn filled_with_x(template: &str) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        match rest[open..].find('}') {
            Some(close) => {
                out.push('x');
                rest = &rest[open + close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Where the address part (scheme, host, port) of `template` ends.
fn authority_end(template: &str) -> Option<usize> {
    let start = template.find("://")? + 3;
    let after = &template[start..];
    Some(start + after.find(['/', '?', '#']).unwrap_or(after.len()))
}

/// The address `template` leads to, refusing placeholders before its path.
fn origin_of(template: &str) -> Result<url::Origin, String> {
    let end = authority_end(template).ok_or("it is not a web address")?;
    if template[..end].contains(['{', '}', '@']) {
        return Err("the address part may not hold placeholders or a user name".to_string());
    }
    let url = Url::parse(&filled_with_x(template)).map_err(|e| e.to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https pages open".to_string());
    }
    Ok(url.origin())
}

impl PageRule {
    /// Reads `tool`'s page file from the Symbiont project's `tools` folder.
    /// `None` when the tool declares no page; an error says what is wrong
    /// with one that does.
    pub fn load(tools: &Path, tool: &str) -> Option<Result<PageRule, String>> {
        let text = fs::read_to_string(page_file(tools, tool)).ok()?;
        Some(Self::check(tools, tool, &text))
    }

    fn check(tools: &Path, tool: &str, text: &str) -> Result<PageRule, String> {
        let file: PageFile = toml::from_str(text).map_err(|e| e.to_string())?;
        let manifest = fs::read_to_string(tools.join(format!("{tool}.clad.toml")))
            .map_err(|_| format!("no manifest {tool}.clad.toml beside it"))?;
        let manifest: toml::Value = toml::from_str(&manifest).map_err(|e| e.to_string())?;
        let reaches = manifest
            .get("http")
            .and_then(|http| http.get("url"))
            .and_then(toml::Value::as_str)
            .ok_or("its manifest has no [http] url, so there is no site to match")?;
        let origin = origin_of(&file.url).map_err(|e| format!("url: {e}"))?;
        let tool_origin = origin_of(reaches).map_err(|e| format!("manifest url: {e}"))?;
        if origin != tool_origin {
            return Err(format!(
                "url must be on {}, the address the tool itself reaches",
                tool_origin.ascii_serialization()
            ));
        }
        let label = file
            .label
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| match &origin {
                url::Origin::Tuple(_, host, _) => host.to_string(),
                url::Origin::Opaque(_) => "the browser".to_string(),
            });
        Ok(PageRule {
            label: label
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_LABEL)
                .collect(),
            template: file.url,
            origin,
        })
    }

    /// The button's label: "Open in {label}".
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The page for one call of the tool, from the arguments it was given.
    /// `None` when an argument the page needs is missing or unusable.
    pub fn page(&self, input: &Value) -> Option<SourcePage> {
        let mut url = String::new();
        let mut rest = self.template.as_str();
        while let Some(open) = rest.find('{') {
            url.push_str(&rest[..open]);
            let close = rest[open..].find('}')? + open;
            let value = match input.get(&rest[open + 1..close])? {
                Value::String(s) => s.trim().to_string(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => return None,
            };
            if value.is_empty() || value == "." || value == ".." {
                return None;
            }
            url.push_str(&encode(&value));
            rest = &rest[close + 1..];
        }
        url.push_str(rest);
        let parsed = Url::parse(&url).ok()?;
        (parsed.origin() == self.origin && url.len() <= MAX_URL).then(|| SourcePage {
            label: self.label.clone(),
            url: parsed.to_string(),
        })
    }
}

/// Percent-encodes everything but unreserved characters, so a value stays
/// one path segment or one query value.
fn encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The page to offer for a reply: that of the last tool run that has one.
/// `runs` are the tools that ran, each with the arguments it was given.
pub fn for_runs<'a>(
    tools: &Path,
    runs: impl IntoIterator<Item = (&'a str, &'a Value)>,
) -> Option<SourcePage> {
    let runs: Vec<_> = runs.into_iter().collect();
    runs.into_iter().rev().find_map(|(tool, input)| {
        if tool.is_empty()
            || !tool
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return None;
        }
        PageRule::load(tools, tool)?.ok()?.page(input)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MANIFEST: &str = r#"
[tool]
name = "mealie_get_recipe"
version = "1.0.0"
description = "One recipe"

[http]
capability = "mealie_get_recipe"
method = "GET"
url = "http://192.168.0.121:9925/api/recipes/{slug}"
"#;

    fn tools(page: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("mealie_get_recipe.clad.toml"), MANIFEST).unwrap();
        fs::write(page_file(dir.path(), "mealie_get_recipe"), page).unwrap();
        dir
    }

    fn rule(page: &str) -> Result<PageRule, String> {
        let dir = tools(page);
        PageRule::load(dir.path(), "mealie_get_recipe").unwrap()
    }

    #[test]
    fn builds_the_page_from_the_arguments() {
        let rule =
            rule("url = \"http://192.168.0.121:9925/g/home/r/{slug}\"\nlabel = \"Mealie\"\n")
                .unwrap();
        assert_eq!(
            rule.page(&json!({"slug": "pad-thai"})),
            Some(SourcePage {
                label: "Mealie".to_string(),
                url: "http://192.168.0.121:9925/g/home/r/pad-thai".to_string(),
            })
        );
        assert_eq!(rule.page(&json!({})), None);
        assert_eq!(rule.page(&json!({"slug": ".."})), None);
        assert_eq!(rule.page(&json!({"slug": ""})), None);
        assert_eq!(rule.page(&json!({"slug": {"a": 1}})), None);
    }

    #[test]
    fn a_value_never_changes_where_the_link_leads() {
        let rule = rule("url = \"http://192.168.0.121:9925/g/home/r/{slug}\"\n").unwrap();
        for evil in [
            "../../admin",
            "x?y#z",
            "//evil.example/",
            "a b",
            "@evil.example",
            "x/../../../",
        ] {
            let page = rule.page(&json!({ "slug": evil })).unwrap();
            let url = Url::parse(&page.url).unwrap();
            assert_eq!(url.host_str(), Some("192.168.0.121"), "{evil}");
            assert_eq!(url.path_segments().unwrap().count(), 4, "{evil}: {url}");
            assert_eq!(url.query(), None, "{evil}");
            assert_eq!(url.fragment(), None, "{evil}");
        }
    }

    #[test]
    fn the_page_must_be_on_the_tools_own_address() {
        let wrong = [
            "url = \"http://evil.example/r/{slug}\"\n",
            "url = \"http://192.168.0.121:9926/r/{slug}\"\n",
            "url = \"https://192.168.0.121:9925/r/{slug}\"\n",
            "url = \"http://{host}/r/{slug}\"\n",
            "url = \"http://192.168.0.121:{port}/r\"\n",
            "url = \"http://me@192.168.0.121:9925/r/{slug}\"\n",
            "url = \"file:///etc/passwd\"\n",
            "url = \"javascript:alert(1)\"\n",
            "link = \"http://192.168.0.121:9925/\"\n",
        ];
        for page in wrong {
            assert!(rule(page).is_err(), "{page}");
        }
    }

    #[test]
    fn label_defaults_to_the_host_and_stays_short() {
        let rule = rule("url = \"http://192.168.0.121:9925/g/home/r/{slug}\"\n").unwrap();
        assert_eq!(
            rule.page(&json!({"slug": "a"})).unwrap().label,
            "192.168.0.121"
        );
        let long = format!(
            "url = \"http://192.168.0.121:9925/r/{{slug}}\"\nlabel = \"{}\"\n",
            "M".repeat(80)
        );
        let rule = self::rule(&long).unwrap();
        assert_eq!(
            rule.page(&json!({"slug": "a"})).unwrap().label.len(),
            MAX_LABEL
        );
    }

    #[test]
    fn the_last_run_with_a_page_wins() {
        let dir =
            tools("url = \"http://192.168.0.121:9925/g/home/r/{slug}\"\nlabel = \"Mealie\"\n");
        let first = json!({"slug": "soup"});
        let second = json!({"slug": "stew"});
        let none = json!({"latitude": 1});
        let page = for_runs(
            dir.path(),
            [
                ("mealie_get_recipe", &first),
                ("mealie_get_recipe", &second),
                ("weather", &none),
                ("../mealie_get_recipe", &none),
            ],
        )
        .unwrap();
        assert!(page.url.ends_with("/stew"));
        assert_eq!(for_runs(dir.path(), [("weather", &none)]), None);
    }
}
