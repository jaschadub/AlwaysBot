//! Runs a skill's command inside its jail (`jail.rs`), with the skill's web
//! sites behind AlwaysBot's proxy.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use alwaysbot_core::skills::{self, Command, Skill};
use alwaysbot_core::{keys, private};
use tokio::io::{AsyncRead, AsyncReadExt};

use super::jail::REFUSED;
use crate::browser::proxy::Proxy;

/// Where the programs that run scripts are looked for: the system's own
/// folders, which the jail can read.
const PROGRAMS: [&str; 3] = ["/usr/local/bin", "/usr/bin", "/bin"];
/// Most a command may print.
const MAX_PRINTED: u64 = 4 * 1024 * 1024;

/// What a command did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ran {
    /// `None` when it was ended from outside.
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

/// The program that runs `script`, and the arguments that go before the
/// skill's own.
fn runner(script: &Path) -> Result<(PathBuf, Vec<String>), String> {
    let kind = script.extension().and_then(|e| e.to_str()).unwrap_or("");
    let name = match kind {
        "py" => "python3",
        "sh" => "bash",
        "js" | "mjs" => "node",
        _ => return Ok((script.to_path_buf(), Vec::new())),
    };
    let program = PROGRAMS
        .iter()
        .map(|folder| Path::new(folder).join(name))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            format!("this skill needs {name}, which is not installed in the system's own folders")
        })?;
    let script = script
        .to_str()
        .ok_or("the script's path is not readable text")?;
    Ok((program, vec![script.to_string()]))
}

/// A folder for temporary files, gone when this is dropped.
struct Temporary(PathBuf);

impl Temporary {
    fn new() -> Result<Self, String> {
        let name = format!("alwaysbot-skill-{}", uuid::Uuid::new_v4().simple());
        let folder = std::env::temp_dir().join(name);
        private::create_folder(&folder)
            .and_then(|()| folder.canonicalize())
            .map(Self)
            .map_err(|e| format!("could not make a temporary folder: {e}"))
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The folders in `given` that are there, by where they really are, each
/// checked once more there. Missing ones are made when `make`.
fn folders(given: &[String], home: &Path, own: &Path, make: bool) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for one in given {
        let path = skills::reachable(one, home, own)?;
        if make && !path.exists() {
            std::fs::create_dir_all(&path)
                .map_err(|e| format!("could not make {}: {e}", path.display()))?;
        }
        let Ok(real) = path.canonicalize() else {
            continue;
        };
        let text = real.to_str().ok_or("a folder's name is not readable")?;
        found.push(skills::reachable(text, home, own)?);
    }
    Ok(found)
}

/// Runs `command`, at most for `wait`. With `attached` it has the terminal
/// to itself and nothing is collected.
pub async fn run(
    own: &Path,
    skill: &Skill,
    command: &Command,
    wait: Option<Duration>,
    attached: bool,
) -> Result<Ran, String> {
    let failed = |e: std::io::Error| format!("could not start the skill's script: {e}");
    let users = directories::UserDirs::new().ok_or("there is no home folder")?;
    let home = users.home_dir();
    let files = skill
        .files()
        .canonicalize()
        .map_err(|e| format!("the skill's files are gone: {e}"))?;
    let (program, mut args) = runner(&files.join(&command.script))?;
    args.extend(command.args.iter().cloned());
    private::create_folder(&skill.work())
        .map_err(|e| format!("could not make the skill's folder: {e}"))?;
    let work = skill.work().canonicalize().map_err(failed)?;
    let temporary = Temporary::new()?;
    let real_own = own.canonicalize().unwrap_or_else(|_| own.to_path_buf());

    let mut read = folders(&skill.access.read, home, &real_own, false)?;
    read.push(files);
    let mut write = folders(&skill.access.write, home, &real_own, true)?;
    write.extend([work.clone(), temporary.0.clone()]);

    let sites: Vec<String> = skill
        .access
        .sites
        .iter()
        .map(|site| skills::site(site))
        .collect::<Result<_, _>>()?;
    let proxy = if sites.is_empty() {
        None
    } else {
        let started = Proxy::for_sites(sites).await;
        Some(started.map_err(|e| format!("could not start the skill's proxy: {e}"))?)
    };

    let jailer = std::env::current_exe().map_err(failed)?;
    let mut child = tokio::process::Command::new(jailer);
    child.args(["skills", "jail"]);
    for (option, all) in [("--read", &read), ("--write", &write)] {
        for folder in all {
            child.arg(option).arg(folder);
        }
    }
    if let Some(proxy) = &proxy {
        child.args(["--proxy-port", &proxy.port.to_string()]);
    }
    child
        .arg("--program")
        .arg(&program)
        .arg("--")
        .args(&args)
        .current_dir(&work)
        // Nothing of the user's but these: no tokens, no session bus.
        .env_clear()
        .envs(
            ["LANG", "LC_ALL", "LC_CTYPE", "TZ", "USER", "TERM"]
                .into_iter()
                .filter_map(|name| Some((name, std::env::var_os(name)?))),
        )
        .env("HOME", home)
        .env("PATH", PROGRAMS.join(":"))
        .env("TMPDIR", &temporary.0)
        // The skill's own files cannot be written.
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("PYTHONNOUSERSITE", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .kill_on_drop(true);
    if let Some(proxy) = &proxy {
        let address = format!("http://127.0.0.1:{}", proxy.port);
        for name in ["https_proxy", "HTTPS_PROXY", "http_proxy", "HTTP_PROXY"] {
            child.env(name, &address);
        }
        // Node looks at the proxy only when told to.
        child.env("NODE_USE_ENV_PROXY", "1");
    }
    let mut secrets = Vec::new();
    for name in &skill.access.keys {
        if let Some(value) = keys::lookup_in(own, name) {
            child.env(name, &value);
            secrets.push(value);
        }
    }

    if attached {
        let status = child.status().await.map_err(failed)?;
        return Ok(Ran {
            code: status.code(),
            ..Ran::default()
        });
    }
    let mut child = child
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // A group of its own, so that what the script starts ends with it.
        .process_group(0)
        .spawn()
        .map_err(failed)?;
    let group = child.id();
    let _ends = EndGroup(group);
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let work = async {
        let (out, err) = tokio::join!(collect(out), collect(err));
        (child.wait().await, out, err)
    };
    let (status, out, err) = match wait {
        Some(wait) => tokio::time::timeout(wait, work).await.map_err(|_| {
            format!(
                "it was not done after {} seconds and was stopped. Long work goes in the \
                 background (background: yes), or the user runs it in a terminal: alwaysbot \
                 skills run {} {}",
                wait.as_secs(),
                skill.name(),
                command.script
            )
        })?,
        None => work.await,
    };
    let status = status.map_err(failed)?;
    if let Some(why) = err.lines().find_map(|line| line.strip_prefix(REFUSED)) {
        return Err(why.trim().to_string());
    }
    let clean = |text: String| {
        let text = alwaysbot_brain::mcp::withhold(&text, &secrets);
        alwaysbot_core::text::clean_controls(&text).into_owned()
    };
    Ok(Ran {
        code: status.code(),
        out: clean(out),
        err: clean(err),
    })
}

/// Whether the jail closes on this computer.
pub async fn check() -> Result<(), String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let done = tokio::process::Command::new(program)
        .args(["skills", "jail", "--program", "/bin/true"])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    let said = String::from_utf8_lossy(&done.stderr);
    match said.lines().find_map(|line| line.strip_prefix(REFUSED)) {
        Some(why) => Err(why.trim().to_string()),
        None => Ok(()),
    }
}

/// Ends what is left of a process group when dropped.
struct EndGroup(Option<u32>);

impl Drop for EndGroup {
    fn drop(&mut self) {
        let group = self
            .0
            .and_then(|id| i32::try_from(id).ok())
            .and_then(rustix::process::Pid::from_raw);
        if let Some(group) = group {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
    }
}

/// Reads a pipe to its end, keeping the first [`MAX_PRINTED`] bytes.
async fn collect(pipe: Option<impl AsyncRead + Unpin>) -> String {
    let Some(mut pipe) = pipe else {
        return String::new();
    };
    let mut bytes = Vec::new();
    let _ = (&mut pipe).take(MAX_PRINTED).read_to_end(&mut bytes).await;
    let _ = tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await;
    String::from_utf8_lossy(&bytes).into_owned()
}
