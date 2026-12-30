//! The open sessions of Codex and Antigravity, found among this user's
//! running programs. That says where one is and since when, but not what it
//! does, so it fills in for sessions that the hooks
//! ([`crate::agent_hooks`]) have not told of: those from before the hooks
//! were on, those whose hooks are not trusted, and those without a message
//! so far. Only read, and nothing of it is kept. Not on Windows, which does
//! not tell the folder of another program.

use std::path::Path;

use crate::agent_hooks::{Heard, Tool};

/// How many programs up to look for the one that started a session.
#[cfg(any(target_os = "linux", target_os = "macos", test))]
const UP: usize = 6;

/// Whether open sessions can be found here at all.
pub const CAN_LOOK: bool = cfg!(any(target_os = "linux", target_os = "macos"));

/// A session in a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub folder: String,
    /// When it was started, in Unix seconds, or 0.
    pub began: i64,
}

/// A running program.
#[cfg(any(target_os = "linux", target_os = "macos", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Program {
    id: u32,
    parent: u32,
    /// The file name of the program.
    name: String,
    args: Vec<String>,
    began: i64,
}

/// The sessions of `tool` that are open in a terminal.
pub fn running(tool: Tool) -> Vec<Running> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let all = system::programs();
        let found = sessions(tool, &all);
        let folders = system::folders(&found.iter().map(|one| one.id).collect::<Vec<_>>());
        found
            .into_iter()
            .filter_map(|one| {
                let own = folders.iter().find(|(id, _)| *id == one.id)?;
                Some(Running {
                    folder: works_in(&own.1, &one.args),
                    began: one.began,
                })
            })
            .collect()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = tool;
        Vec::new()
    }
}

/// Those of `running` that `heard` does not have. The hooks run in a
/// program that all sessions share, so they are matched by folder.
pub fn unheard(running: &[Running], heard: &[Heard]) -> Vec<Running> {
    let mut known: Vec<&str> = heard.iter().map(|one| one.folder.as_str()).collect();
    let mut out: Vec<Running> = running.to_vec();
    // The oldest were heard first.
    out.sort_by_key(|one| one.began);
    out.retain(
        |one| match known.iter().position(|folder| same(folder, &one.folder)) {
            Some(at) => {
                known.swap_remove(at);
                false
            }
            None => true,
        },
    );
    out
}

/// Whether two paths are the same folder.
pub fn same(a: &str, b: &str) -> bool {
    let plain = |path: &str| path.trim_end_matches('/').to_string();
    plain(a) == plain(b)
        || matches!((Path::new(a).canonicalize(), Path::new(b).canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// The programs that are a session of `tool`: not its servers and helpers,
/// and not one that AlwaysBot itself asks.
#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn sessions(tool: Tool, all: &[Program]) -> Vec<Program> {
    let is_tool = |program: &Program| match tool {
        Tool::Codex => {
            program.name.starts_with("codex") && !program.name.starts_with("codex-linux-san")
        }
        Tool::Antigravity => program.name == "agy",
    };
    let other = |program: &Program| {
        program.args.iter().skip(1).any(|arg| {
            matches!(
                arg.as_str(),
                "app-server"
                    | "exec-server"
                    | "mcp-server"
                    | "mcp"
                    | "login"
                    | "logout"
                    | "completion"
                    | "sandbox"
                    | "features"
                    | "--version"
                    | "-V"
                    | "--help"
                    | "-h"
            )
        })
    };
    let inside = |program: &Program| {
        let mut parent = program.parent;
        for _ in 0..UP {
            let Some(up) = all.iter().find(|one| one.id == parent) else {
                return false;
            };
            if is_tool(up) || up.name.starts_with("alwaysbot") {
                return true;
            }
            parent = up.parent;
        }
        false
    };
    all.iter()
        .filter(|program| is_tool(program) && !other(program) && !inside(program))
        .cloned()
        .collect()
}

/// The folder a session works in: the one it was told, or the one it was
/// started in.
#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn works_in(started_in: &str, args: &[String]) -> String {
    let told = args.iter().enumerate().find_map(|(at, arg)| {
        if arg == "-C" || arg == "--cd" {
            return args.get(at + 1).cloned();
        }
        arg.strip_prefix("--cd=").map(String::from)
    });
    match told {
        Some(told) => Path::new(started_in).join(told).display().to_string(),
        None => started_in.to_string(),
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::Program;
    use std::fs;

    /// The unit of the times in `/proc`, the same on every Linux.
    const TICKS: i64 = 100;

    pub fn programs() -> Vec<Program> {
        let start = fs::read_to_string("/proc/stat").unwrap_or_default();
        let start: Option<i64> = start
            .lines()
            .find_map(|line| line.strip_prefix("btime ")?.trim().parse().ok());
        let Ok(entries) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let id: u32 = entry.file_name().to_str()?.parse().ok()?;
                let text = fs::read_to_string(entry.path().join("stat")).ok()?;
                // The name can hold spaces and brackets.
                let (name, rest) = text.split_once('(')?.1.rsplit_once(')')?;
                let rest: Vec<&str> = rest.split_whitespace().collect();
                let ticks: Option<i64> = rest.get(19).and_then(|n| n.parse().ok());
                let args = fs::read(entry.path().join("cmdline")).unwrap_or_default();
                Some(Program {
                    id,
                    parent: rest.get(1)?.parse().ok()?,
                    name: name.to_string(),
                    args: args
                        .split(|byte| *byte == 0)
                        .map(|arg| String::from_utf8_lossy(arg).into_owned())
                        .collect(),
                    began: match (start, ticks) {
                        (Some(start), Some(ticks)) => start + ticks / TICKS,
                        _ => 0,
                    },
                })
            })
            .collect()
    }

    /// Another user's folder cannot be read, which leaves those out.
    pub fn folders(ids: &[u32]) -> Vec<(u32, String)> {
        ids.iter()
            .filter_map(|id| {
                let folder = fs::read_link(format!("/proc/{id}/cwd")).ok()?;
                Some((*id, folder.display().to_string()))
            })
            .collect()
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::{listed, open_folders, Program};
    use std::process::{Command, Stdio};

    fn said(program: &str, args: &[&str]) -> String {
        let output = Command::new(program)
            .args(args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        output.map_or_else(
            |_| String::new(),
            |output| String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    }

    pub fn programs() -> Vec<Program> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        listed(&said("/bin/ps", &["-xo", "pid=,ppid=,etime=,args="]), now)
    }

    pub fn folders(ids: &[u32]) -> Vec<(u32, String)> {
        if ids.is_empty() {
            return Vec::new();
        }
        let ids: Vec<String> = ids.iter().map(u32::to_string).collect();
        open_folders(&said(
            "/usr/sbin/lsof",
            &["-a", "-d", "cwd", "-Fpn", "-p", &ids.join(",")],
        ))
    }
}

/// The programs in the answer of `ps -xo pid=,ppid=,etime=,args=`.
#[cfg(any(target_os = "macos", test))]
fn listed(answer: &str, now: i64) -> Vec<Program> {
    let program = |line: &str| {
        let mut words = line.split_whitespace();
        let id = words.next()?.parse().ok()?;
        let parent = words.next()?.parse().ok()?;
        let ran = seconds(words.next()?)?;
        let args: Vec<String> = words.map(String::from).collect();
        let name = args.first()?.rsplit('/').next()?.to_string();
        Some(Program {
            id,
            parent,
            name,
            args,
            began: now - ran,
        })
    };
    answer.lines().filter_map(program).collect()
}

/// "2-03:04:05", "03:04:05" or "04:05" in seconds.
#[cfg(any(target_os = "macos", test))]
fn seconds(etime: &str) -> Option<i64> {
    let (days, time) = etime.split_once('-').unwrap_or(("0", etime));
    let mut total: i64 = 0;
    for part in time.split(':') {
        total = total * 60 + part.parse::<i64>().ok()?;
    }
    Some(days.parse::<i64>().ok()? * 86_400 + total)
}

/// The folders in the answer of `lsof -d cwd -Fpn`: a line `p<id>`, then
/// one `n<folder>`.
#[cfg(any(target_os = "macos", test))]
fn open_folders(answer: &str) -> Vec<(u32, String)> {
    let mut id = None;
    let mut out = Vec::new();
    for line in answer.lines() {
        if let Some(number) = line.strip_prefix('p') {
            id = number.parse().ok();
        } else if let (Some(id), Some(folder)) = (id, line.strip_prefix('n')) {
            out.push((id, folder.to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_hooks::Doing;

    const PS: &str = "\
    1     0 10-00:00:00 /sbin/launchd
  500     1    02:00:00 node /opt/homebrew/bin/codex
  501   500    02:00:00 /opt/homebrew/lib/node_modules/@openai/codex/bin/codex --cd ../shop
  502   501    01:59:00 /opt/homebrew/lib/codex app-server --listen unix://
  503   502       00:05 /opt/homebrew/lib/codex something
  600     1       10:00 /Applications/AlwaysBot.app/Contents/MacOS/alwaysbot-desktop
  601   600       00:09 /opt/homebrew/bin/codex exec -
  700     1       00:30 codex resume
";

    #[test]
    fn only_sessions_of_the_users_own_count() {
        let all = listed(PS, 100_000);
        let found = sessions(Tool::Codex, &all);
        let ids: Vec<u32> = found.iter().map(|one| one.id).collect();
        assert_eq!(ids, [501, 700]);
        assert_eq!(found[0].began, 100_000 - 7200);
        assert_eq!(
            // Windows joins the two with its own separator.
            works_in("/home/a/docs", &found[0].args).replace('\\', "/"),
            "/home/a/docs/../shop"
        );
        assert_eq!(works_in("/home/a/docs", &found[1].args), "/home/a/docs");
        assert!(sessions(Tool::Antigravity, &all).is_empty());
        assert_eq!(seconds("2-03:04:05"), Some(2 * 86_400 + 3 * 3600 + 245));
        assert_eq!(
            open_folders("p501\nfcwd\nn/home/a/docs\np700\nfcwd\nn/home/b\n"),
            [(501, "/home/a/docs".into()), (700, "/home/b".into())]
        );
    }

    #[test]
    fn a_session_that_was_heard_is_not_listed_twice() {
        let running = |folder: &str, began| Running {
            folder: folder.into(),
            began,
        };
        let all = [
            running("/x/shop", 9),
            running("/x/shop", 5),
            running("/x/api", 7),
        ];
        let heard = Heard {
            tool: Tool::Codex,
            folder: "/x/shop/".into(),
            doing: Doing::Idle,
            wants: String::new(),
            helpers: Default::default(),
            began: 6,
            at: 6,
            process: None,
        };
        assert_eq!(
            unheard(&all, &[heard]),
            [running("/x/api", 7), running("/x/shop", 9)]
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_program_is_among_the_running_ones() {
        let me = std::process::id();
        let all = system::programs();
        let own = all.iter().find(|one| one.id == me).unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert!((now - own.began).abs() < 3600, "{own:?}");
        assert_eq!(system::folders(&[me]).len(), 1);
    }
}
