//! The builds card: the newest run of each GitHub Actions workflow, and
//! whether the newest release has every kind of file the one before had.

use chrono::DateTime;
use serde_json::Value as Json;

use super::{short, Block, Card, Line};
use crate::canvas::surface::Tone;

const MAX_WORKFLOWS: usize = 10;

/// Kinds of files people install, by how their names end.
const KINDS: &[&str] = &[
    ".AppImage",
    ".deb",
    ".rpm",
    ".dmg",
    ".pkg",
    ".msi",
    ".exe",
    ".apk",
    ".flatpak",
    ".snap",
    ".tar.gz",
    ".tar.xz",
    ".zip",
];

fn seconds(value: &Json) -> i64 {
    value
        .as_str()
        .and_then(|text| DateTime::parse_from_rfc3339(text).ok())
        .map_or(0, |at| at.timestamp())
}

/// Only pages on GitHub open.
fn page(value: &Json) -> String {
    value
        .as_str()
        .filter(|url| url.starts_with("https://github.com/"))
        .unwrap_or_default()
        .to_string()
}

fn text(value: &Json, max: usize) -> String {
    short(value.as_str().unwrap_or_default(), max)
}

/// The card from the answers about runs and releases; `releases` is `None`
/// when they could not be read.
pub fn card(runs: &Json, releases: Option<&Json>) -> Result<Card, String> {
    let list = runs["workflow_runs"]
        .as_array()
        .ok_or("GitHub's answer could not be read")?;
    let mut blocks = vec![Block::Heading {
        text: "Builds".to_string(),
    }];
    let mut seen: Vec<i64> = Vec::new();
    for run in list {
        let workflow = run["workflow_id"].as_i64().unwrap_or_default();
        if seen.contains(&workflow) || seen.len() == MAX_WORKFLOWS {
            continue;
        }
        seen.push(workflow);
        blocks.push(Block::Line(build(run)));
    }
    if seen.is_empty() {
        blocks.push(Block::Note {
            text: "GitHub Actions has not built anything here yet.".to_string(),
        });
    }
    blocks.push(Block::Heading {
        text: "Newest release".to_string(),
    });
    match releases {
        None => blocks.push(Block::Note {
            text: "The releases could not be read this time.".to_string(),
        }),
        Some(releases) => release(releases, &mut blocks),
    }
    Ok(Card::new(blocks))
}

fn build(run: &Json) -> Line {
    let (state, tone) = match (
        run["status"].as_str().unwrap_or_default(),
        run["conclusion"].as_str().unwrap_or_default(),
    ) {
        ("completed", "success") => ("passed", Tone::Positive),
        ("completed", "failure" | "startup_failure") => ("failed", Tone::Negative),
        ("completed", "timed_out") => ("took too long", Tone::Negative),
        ("completed", "cancelled") => ("canceled", Tone::Neutral),
        ("completed", "action_required") => ("needs you", Tone::Caution),
        ("completed", _) => ("skipped", Tone::Neutral),
        ("in_progress", _) => ("running", Tone::Caution),
        _ => ("waiting", Tone::Caution),
    };
    let mut line = Line::new(format!("run:{}", run["id"]), text(&run["name"], 80));
    line.state = state.to_string();
    line.tone = tone;
    line.detail = [
        text(&run["head_branch"], 60),
        text(&run["display_title"], 120),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    line.at = match run["status"].as_str() {
        Some("completed") => seconds(&run["updated_at"]),
        _ => seconds(&run["run_started_at"]),
    };
    line.page = page(&run["html_url"]);
    line
}

fn kinds(release: &Json) -> Vec<&'static str> {
    let names: Vec<String> = release["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|asset| {
            asset["state"]
                .as_str()
                .is_none_or(|state| state == "uploaded")
        })
        .filter_map(|asset| Some(asset["name"].as_str()?.to_lowercase()))
        .collect();
    KINDS
        .iter()
        .copied()
        .filter(|kind| {
            names
                .iter()
                .any(|name| name.ends_with(&kind.to_lowercase()))
        })
        .collect()
}

fn release(releases: &Json, blocks: &mut Vec<Block>) {
    let mut out = releases
        .as_array()
        .into_iter()
        .flatten()
        .filter(|release| release["draft"].as_bool() != Some(true));
    let Some(newest) = out.next() else {
        blocks.push(Block::Note {
            text: "No release yet.".to_string(),
        });
        return;
    };
    let tag = text(&newest["tag_name"], 60);
    let (has, before) = (kinds(newest), out.next());
    let had = before.map(kinds).unwrap_or_default();
    let missing: Vec<&str> = had.into_iter().filter(|kind| !has.contains(kind)).collect();
    let mut line = Line::new("release", tag);
    line.at = seconds(&newest["published_at"]);
    line.page = page(&newest["html_url"]);
    line.detail = match has.is_empty() {
        true => "No files to install".to_string(),
        false => has.join("  "),
    };
    if newest["prerelease"].as_bool() == Some(true) {
        line.detail.push_str(" · pre-release");
    }
    blocks.push(Block::Line(line));
    if let (false, Some(before)) = (missing.is_empty(), before) {
        let mut line = Line::new("missing", format!("No {}", missing.join(", no ")));
        line.state = "missing".to_string();
        line.tone = Tone::Negative;
        line.detail = format!("{} had it", text(&before["tag_name"], 60));
        line.page = page(&newest["html_url"]);
        blocks.push(Block::Line(line));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lines(card: &Card) -> Vec<&Line> {
        card.blocks
            .iter()
            .filter_map(|block| match block {
                Block::Line(line) => Some(line),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_newest_run_of_each_workflow_and_a_missing_file_show() {
        let run = |id: i64, workflow: i64, name: &str, status: &str, conclusion: Json| {
            json!({"id": id, "workflow_id": workflow, "name": name, "status": status,
                "conclusion": conclusion, "head_branch": "main", "display_title": "Fix it",
                "run_started_at": "2026-12-28T10:00:00Z", "updated_at": "2026-12-28T10:09:00Z",
                "html_url": format!("https://github.com/a/b/actions/runs/{id}")})
        };
        let runs = json!({"workflow_runs": [
            run(3, 7, "Tests", "completed", json!("failure")),
            run(2, 8, "Release", "in_progress", Json::Null),
            run(1, 7, "Tests", "completed", json!("success")),
        ]});
        let file = |name: &str| json!({"name": name, "state": "uploaded"});
        let releases = json!([
            {"tag_name": "v3-draft", "draft": true, "assets": []},
            {"tag_name": "v2", "prerelease": true, "published_at": "2026-12-28T09:00:00Z",
             "html_url": "https://evil.example/", "assets": [file("app_2.deb"),
                {"name": "app.dmg", "state": "starter"}]},
            {"tag_name": "v1", "assets": [file("app_1.deb"), file("App_1.dmg")]},
        ]);
        let card = card(&runs, Some(&releases)).unwrap();
        assert_eq!(card.check(), Ok(()));
        let lines = lines(&card);
        let told: Vec<_> = lines
            .iter()
            .map(|l| (l.title.as_str(), l.state.as_str(), l.detail.as_str()))
            .collect();
        assert_eq!(
            told,
            [
                ("Tests", "failed", "main · Fix it"),
                ("Release", "running", "main · Fix it"),
                ("v2", "", ".deb · pre-release"),
                ("No .dmg", "missing", "v1 had it"),
            ]
        );
        assert_eq!(lines[1].at - lines[0].at, -540);
        assert_eq!(lines[2].page, "");
    }

    #[test]
    fn a_quiet_repository_says_so() {
        let card = card(&json!({"workflow_runs": []}), Some(&json!([]))).unwrap();
        assert!(card.lines().join("\n").contains("No release yet."));
        assert!(super::card(&json!({}), None).is_err());
    }
}
