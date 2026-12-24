//! First-run setup for the command line: finds a model on this computer so
//! `alwaysbot chat` answers without further steps.

use std::io::Write;

use alwaysbot_brain::discover::{self, FoundServer, NextStep, Pick};
use alwaysbot_core::config::{BrainKind, Config};
use anyhow::Result;

/// Looks for local model servers and points the `direct` brain at a model.
/// Asks which model when there are several and `interactive`; otherwise
/// takes the best one. Returns lines telling the user what is left to do.
pub async fn choose_local_model(config: &mut Config, interactive: bool) -> Result<Vec<String>> {
    println!("Looking for models on this computer…");
    let found = discover::scan().await;
    let step = discover::next_step(
        &found,
        &config.brain.direct.model,
        discover::ollama_installed(),
        discover::total_memory(),
    );
    // The Symbiont brain keeps its kind: it hands this model to the
    // runtime (`symbiont init`).
    if config.brain.kind != BrainKind::Symbiont {
        config.brain.kind = BrainKind::Direct;
    }
    let pick = match step {
        NextStep::Use(best) => {
            if interactive {
                ask_model(&found, best)?
            } else {
                best
            }
        }
        other => {
            let (lines, model) = missing_lines(&other);
            config.brain.direct.model = model.to_string();
            return Ok(lines);
        }
    };
    println!("Using {} from {}.", pick.model, server_name(&found, &pick));
    config.brain.direct.base_url = pick.base_url;
    config.brain.direct.model = pick.model;
    Ok(Vec::new())
}

fn server_name<'a>(found: &'a [FoundServer], pick: &Pick) -> &'a str {
    found
        .iter()
        .find(|s| s.base_url == pick.base_url)
        .map_or("a local server", |s| s.name.as_str())
}

/// Every model found, numbered from 1, as (server index, model index).
fn numbered(found: &[FoundServer]) -> Vec<(usize, usize)> {
    found
        .iter()
        .enumerate()
        .flat_map(|(s, server)| (0..server.models.len()).map(move |m| (s, m)))
        .collect()
}

fn ask_model(found: &[FoundServer], best: Pick) -> Result<Pick> {
    let all = numbered(found);
    if all.len() < 2 {
        return Ok(best);
    }
    println!("Models found:");
    let mut default = 1;
    for (n, &(s, m)) in all.iter().enumerate() {
        let (server, model) = (&found[s], &found[s].models[m]);
        if server.base_url == best.base_url && model.name == best.model {
            default = n + 1;
        }
        let size = model
            .size
            .map(|b| format!(", {:.1} GB", b as f64 / 1e9))
            .unwrap_or_default();
        println!("  {:>2}. {} ({}{size})", n + 1, model.name, server.name);
    }
    print!("Which one should answer? [{default}]: ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(pick_numbered(found, &all, answer.trim(), default).unwrap_or(best))
}

fn pick_numbered(
    found: &[FoundServer],
    all: &[(usize, usize)],
    answer: &str,
    default: usize,
) -> Option<Pick> {
    let n = if answer.is_empty() {
        default
    } else {
        answer.parse::<usize>().ok()?
    };
    let &(s, m) = all.get(n.checked_sub(1)?)?;
    Some(Pick {
        base_url: found[s].base_url.clone(),
        model: found[s].models[m].name.clone(),
    })
}

/// What to tell the user when no model is ready, and the model to set.
fn missing_lines(step: &NextStep) -> (Vec<String>, &'static str) {
    match step {
        NextStep::Use(_) => (Vec::new(), ""),
        NextStep::Download { download, .. } => (
            vec![format!(
                "Ollama runs but has no model to chat with. Download one ({}, {}): \
                 `ollama pull {}`",
                download.label, download.about, download.model
            )],
            download.model,
        ),
        NextStep::StartOllama { download } => (
            vec![
                format!(
                    "Ollama is installed but not running. Start it: {}.",
                    discover::OLLAMA_START
                ),
                format!(
                    "Then download a model ({}, {}): `ollama pull {}`",
                    download.label, download.about, download.model
                ),
            ],
            download.model,
        ),
        NextStep::InstallOllama { download } => (
            vec![
                install_line(discover::ollama_install_command()),
                format!(
                    "Then download a model ({}, {}): `ollama pull {}`",
                    download.label, download.about, download.model
                ),
            ],
            download.model,
        ),
    }
}

/// How to install Ollama: the terminal command when there is one, or else
/// its download page.
fn install_line(command: Option<&str>) -> String {
    match command {
        Some(command) => {
            format!("No model server found on this computer. Install Ollama: `{command}`")
        }
        None => format!(
            "No model server found on this computer. Install Ollama from {}",
            discover::OLLAMA_DOWNLOAD_PAGE
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_brain::discover::{LocalModel, DOWNLOADS};

    fn found() -> Vec<FoundServer> {
        let server = |name: &str, url: &str, models: &[&str]| FoundServer {
            name: name.to_string(),
            base_url: url.to_string(),
            ollama: false,
            models: models
                .iter()
                .map(|m| LocalModel {
                    name: m.to_string(),
                    size: None,
                })
                .collect(),
        };
        vec![
            server("Ollama", "http://a/v1", &["gemma4:e4b", "qwen3:8b"]),
            server("LM Studio", "http://b/v1", &["phi-5"]),
        ]
    }

    #[test]
    fn a_number_picks_across_servers() {
        let found = found();
        let all = numbered(&found);
        assert_eq!(all.len(), 3);
        let third = pick_numbered(&found, &all, "3", 1).unwrap();
        assert_eq!(
            (third.base_url.as_str(), third.model.as_str()),
            ("http://b/v1", "phi-5")
        );
        assert_eq!(
            pick_numbered(&found, &all, "", 2).unwrap().model,
            "qwen3:8b"
        );
        assert_eq!(pick_numbered(&found, &all, "0", 1), None);
        assert_eq!(pick_numbered(&found, &all, "9", 1), None);
        assert_eq!(pick_numbered(&found, &all, "two", 1), None);
    }

    #[test]
    fn missing_models_say_what_to_run() {
        let (lines, model) = missing_lines(&NextStep::InstallOllama {
            download: DOWNLOADS[1],
        });
        assert_eq!(model, "gemma4:e4b");
        // On a Mac it depends on whether Homebrew is there.
        assert_eq!(lines[0], install_line(discover::ollama_install_command()));
        assert!(lines[1].contains("ollama pull gemma4:e4b"));
        let (lines, _) = missing_lines(&NextStep::StartOllama {
            download: DOWNLOADS[0],
        });
        assert!(lines[0].contains(discover::OLLAMA_START));
    }

    #[test]
    fn without_an_install_command_the_download_page_is_given() {
        assert!(install_line(Some("brew install ollama")).contains("`brew install ollama`"));
        let line = install_line(None);
        assert!(line.contains("https://ollama.com/download"), "{line}");
        assert!(!line.contains('`'), "{line}");
    }
}
