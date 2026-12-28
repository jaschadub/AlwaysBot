//! `/doctor` in a chat: runs `alwaysbot doctor` and keeps what needs the
//! user, short enough for a chat bubble. Running the program itself keeps
//! one set of checks for the terminal and the chats.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

/// How long the checks may take. Some ask servers that may be away.
const WAIT: Duration = Duration::from_secs(60);
/// The most findings shown in the chat.
const MOST: usize = 5;

/// What the checks found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkup {
    /// One sentence with a mood tag, also said out loud.
    pub said: String,
    /// The findings, shown and never said.
    pub lines: Vec<String>,
}

/// Runs the checks. `Err` says why they could not run.
pub async fn run(text_only: bool) -> Result<Checkup, String> {
    let program = alwaysbot_core::program::command_line()
        .ok_or("I couldn't find the `alwaysbot` command line program, which does the checks.")?;
    let printed = printed_by(&program, WAIT).await?;
    digest(&printed, text_only).ok_or_else(|| {
        "The checks stopped early. Try `alwaysbot doctor` in a terminal.".to_string()
    })
}

async fn printed_by(program: &Path, wait: Duration) -> Result<String, String> {
    let ran = tokio::process::Command::new(program)
        .arg("doctor")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    // It ends with an error code when it finds problems, so the code says
    // nothing about whether the checks ran.
    match tokio::time::timeout(wait, ran).await {
        Ok(Ok(output)) => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        Ok(Err(e)) => Err(format!("The checks could not start: {e}.")),
        Err(_) => Err("The checks took too long, so I stopped them.".to_string()),
    }
}

/// What to say about `alwaysbot doctor`'s output; `None` when it is not a
/// finished report. Missing voice parts count only while voice is wanted.
fn digest(printed: &str, text_only: bool) -> Option<Checkup> {
    if !printed.lines().any(|line| line.starts_with("Voice")) {
        return None;
    }
    let marked = |mark: &str| -> Vec<&str> {
        printed
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix(mark))
            .filter(|rest| rest.starts_with("  "))
            .map(str::trim)
            .collect()
    };
    let problems = marked("PROBLEM");
    let warnings = marked("WARNING");
    let missing = if text_only {
        Vec::new()
    } else {
        marked("missing")
    };
    let things = |count: usize| match count {
        1 => "1 thing".to_string(),
        count => format!("{count} things"),
    };
    let said = if !problems.is_empty() {
        let need = if problems.len() == 1 { "needs" } else { "need" };
        format!("[sad] {} {need} fixing.", things(problems.len()))
    } else if !warnings.is_empty() {
        format!(
            "[neutral] I work, but {} could cause trouble.",
            things(warnings.len())
        )
    } else if !missing.is_empty() {
        "[neutral] Chatting works. Some of voice is not set up yet.".to_string()
    } else {
        "[happy] Everything looks good.".to_string()
    };
    let all = [
        ("Needs fixing", problems),
        ("Careful", warnings),
        ("Not set up", missing),
    ];
    let mut lines: Vec<String> = all
        .into_iter()
        .flat_map(|(label, found)| found.into_iter().map(move |f| format!("- {label}: {f}")))
        .collect();
    let left = lines.len().saturating_sub(MOST);
    lines.truncate(MOST);
    if left > 0 {
        lines.push(format!(
            "And {left} more; `alwaysbot doctor` lists them all."
        ));
    }
    Some(Checkup { said, lines })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_program::program;

    const REPORT: &str = "AlwaysBot 0.4.0\n  ok       configuration for \"Buddy\"\n\
        Main brain: direct (runs on this computer)\n  PROBLEM  no model server at :11434\n\
        Voice (each part works on its own)\n  missing  hands-free: no wake word yet\n\
        \x20 note     missing nothing else\n1 problem(s) found.\n";

    #[test]
    fn only_what_needs_the_user_is_kept() {
        let found = digest(REPORT, false).unwrap();
        assert_eq!(found.said, "[sad] 1 thing needs fixing.");
        assert_eq!(
            found.lines,
            [
                "- Needs fixing: no model server at :11434",
                "- Not set up: hands-free: no wake word yet",
            ]
        );
        assert_eq!(digest(REPORT, true).unwrap().lines.len(), 1);
        let fine = REPORT.replace("PROBLEM", "ok     ");
        assert!(digest(&fine, false).unwrap().said.contains("not set up"));
        assert!(digest(&fine, true).unwrap().said.contains("looks good"));
        let careful = REPORT.replace("PROBLEM", "WARNING");
        assert!(digest(&careful, true)
            .unwrap()
            .said
            .contains("1 thing could"));
        assert_eq!(digest("AlwaysBot 0.4.0\n", false), None);
    }

    #[test]
    fn a_long_list_is_cut() {
        let many = format!("{REPORT}{}", "  PROBLEM  another\n".repeat(7));
        let found = digest(&many, false).unwrap();
        assert_eq!(found.lines.len(), MOST + 1);
        assert!(found.lines[MOST].starts_with("And 4 more"), "{found:?}");
    }

    #[tokio::test]
    async fn a_program_that_is_no_doctor_gives_no_report() {
        let missing = printed_by(Path::new("/no/such/alwaysbot"), WAIT).await;
        assert!(missing.unwrap_err().contains("could not start"));
        let other = printed_by(Path::new(program()), WAIT)
            .await
            .unwrap_or_default();
        assert_eq!(digest(&other, false), None);
    }
}
