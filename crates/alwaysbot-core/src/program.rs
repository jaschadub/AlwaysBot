//! Finding programs the way the system's own command line does. On Windows
//! a program is `ollama.exe` or `codex.cmd`, so a bare name is also tried
//! with each ending in `PATHEXT`; elsewhere names are used as they are.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Where `program` is: itself when it is a path to a file, else the first
/// match in a folder of `PATH`.
pub fn find(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let endings = std::env::var("PATHEXT").ok();
    find_in(
        program,
        &path,
        &endings_for(cfg!(windows), endings.as_deref()),
    )
}

/// Whether [`find`] finds `program`.
pub fn found(program: &str) -> bool {
    find(program).is_some()
}

/// The `alwaysbot` command line program: next to this program (as the
/// packages install both, and itself when this is it), else on `PATH`.
pub fn command_line() -> Option<PathBuf> {
    let name = format!("alwaysbot{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .filter(|path| path.is_file())
        .or_else(|| find("alwaysbot"))
}

/// [`find`] with the `PATH` value and the endings to try given.
pub fn find_in(program: &str, path: &OsStr, endings: &[String]) -> Option<PathBuf> {
    if program.is_empty() {
        return None;
    }
    if is_path(program) {
        return with_endings(Path::new(program), endings);
    }
    std::env::split_paths(path)
        .filter(|folder| !folder.as_os_str().is_empty())
        .find_map(|folder| with_endings(&folder.join(program), endings))
}

/// The endings to try after a name: on Unix only the name itself (`""`);
/// on Windows those in `PATHEXT` (or the usual ones without it). A bare
/// name is never run on Windows: npm puts a shell script called `codex`
/// beside `codex.cmd`, and only the second one runs there.
pub fn endings_for(windows: bool, pathext: Option<&str>) -> Vec<String> {
    if !windows {
        return vec![String::new()];
    }
    let list = pathext
        .filter(|list| !list.trim().is_empty())
        .unwrap_or(".COM;.EXE;.BAT;.CMD");
    list.split(';')
        .map(|ending| ending.trim().to_ascii_lowercase())
        .filter(|ending| ending.starts_with('.') && ending.len() > 1)
        .collect()
}

/// Whether `program` names a file by its path rather than a program to look
/// up.
fn is_path(program: &str) -> bool {
    program.contains('/')
        || (cfg!(windows) && program.contains('\\'))
        || Path::new(program).is_absolute()
}

/// `candidate` with the first ending that names a file, or itself when it
/// already ends in one of them.
fn with_endings(candidate: &Path, endings: &[String]) -> Option<PathBuf> {
    let has_one = candidate
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy().to_ascii_lowercase()))
        .is_some_and(|ext| endings.contains(&ext));
    if has_one && candidate.is_file() {
        return Some(candidate.to_path_buf());
    }
    endings.iter().find_map(|ending| {
        let mut name = candidate.as_os_str().to_os_string();
        name.push(ending);
        let file = PathBuf::from(name);
        file.is_file().then_some(file)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_tries_the_endings_in_pathext() {
        assert_eq!(endings_for(false, Some(".EXE")), [""]);
        assert_eq!(
            endings_for(true, Some(".COM;.EXE;.CMD; ;x")),
            [".com", ".exe", ".cmd"]
        );
        assert_eq!(endings_for(true, None), [".com", ".exe", ".bat", ".cmd"]);
    }

    #[test]
    fn finds_a_program_with_or_without_its_ending() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        std::fs::write(second.path().join("codex.cmd"), "").unwrap();
        // npm's shell script for Git Bash, which Windows cannot run.
        std::fs::write(first.path().join("codex"), "").unwrap();
        std::fs::write(second.path().join("ollama"), "").unwrap();
        std::fs::create_dir(first.path().join("ollama")).unwrap();
        let path = std::env::join_paths([first.path(), second.path()]).unwrap();
        let windows = endings_for(true, None);
        let unix = endings_for(false, None);

        assert_eq!(
            find_in("codex", &path, &windows),
            Some(second.path().join("codex.cmd"))
        );
        assert_eq!(
            find_in("codex", &path, &unix),
            Some(first.path().join("codex"))
        );
        assert_eq!(
            find_in("codex.cmd", &path, &windows),
            Some(second.path().join("codex.cmd"))
        );
        // A folder of the same name is not a program.
        assert_eq!(
            find_in("ollama", &path, &unix),
            Some(second.path().join("ollama"))
        );
        assert_eq!(find_in("piper", &path, &windows), None);
        assert_eq!(find_in("", &path, &windows), None);

        let full = second.path().join("codex");
        assert_eq!(
            find_in(full.to_str().unwrap(), OsStr::new(""), &windows),
            Some(second.path().join("codex.cmd"))
        );
    }
}
