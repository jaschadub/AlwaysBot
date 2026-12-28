//! Only one AlwaysBot at a time: the desktop app, `alwaysbot face` and
//! `alwaysbot listen` each run the whole bot (microphone, wake word, spoken
//! replies, the pet), so two of them would both hear "hey bot" and both
//! answer. Whichever starts first takes a lock on `running.lock` in
//! AlwaysBot's folder and keeps it until it ends; the next one finds the
//! lock taken and steps aside.
//!
//! The lock belongs to the open file, not to the file on disk: the system
//! lets go of it when the process ends, however it ends, so a crash never
//! leaves a lock behind that blocks the next start. Two copies of the
//! program installed in different places (an old package and a new one, or
//! an app on a mounted disk image beside the installed one) share the same
//! folder and so the same lock.
//!
//! `alwaysbot chat` and the other one-off commands do not take the lock:
//! they type to the bot without opening the microphone and work alongside
//! the running one.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::paths::Paths;

/// The lock's file name in AlwaysBot's folder.
pub const FILE_NAME: &str = "running.lock";

/// There while the one that runs is quitting, so that the next start waits
/// for it instead of showing it.
const LEAVING: &str = "running.leaving";

/// How often a taken lock is tried again before it counts as taken.
const LOOKS: usize = 3;

/// Held for as long as this AlwaysBot runs. Dropping it, or the process
/// ending, lets the next one start.
#[derive(Debug)]
pub struct Running {
    _file: Option<File>,
}

impl Running {
    /// No lock, for a start that goes ahead without one because the lock
    /// file could not be used (the caller has said why).
    pub fn none() -> Self {
        Self { _file: None }
    }
}

/// Why this AlwaysBot cannot start.
#[derive(Debug)]
pub enum Taken {
    /// Another one runs; what it wrote about itself, such as
    /// "the desktop app (process 4321)", when it could be read.
    ByOther(Option<String>),
    /// The lock file could not be opened or locked at all.
    Io(std::io::Error),
}

impl std::fmt::Display for Taken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Taken::ByOther(Some(who)) => write!(f, "AlwaysBot is already running: {who}"),
            Taken::ByOther(None) => write!(f, "AlwaysBot is already running"),
            Taken::Io(e) => write!(f, "could not check whether AlwaysBot already runs: {e}"),
        }
    }
}

impl std::error::Error for Taken {}

/// Takes the lock for this AlwaysBot, described as `who` (for example
/// "the desktop app") so that one started later can say what is running.
pub fn claim(paths: &Paths, who: &str) -> Result<Running, Taken> {
    claim_at(&paths.home.join(FILE_NAME), who)
}

/// Says that the AlwaysBot that runs is about to end.
pub fn leaving(paths: &Paths) {
    let _ = crate::private::write(&paths.home.join(LEAVING), "");
}

/// Whether the one that holds the lock is about to end.
pub fn is_leaving(paths: &Paths) -> bool {
    paths.home.join(LEAVING).exists()
}

fn claim_at(lock: &Path, who: &str) -> Result<Running, Taken> {
    if let Some(folder) = lock.parent() {
        // Often the first thing either program writes, so this makes
        // AlwaysBot's own folder: private, like everything in it.
        crate::private::create_folder(folder).map_err(Taken::Io)?;
    }
    // Not truncated on open: the one holding the lock wrote who it is.
    let mut open = OpenOptions::new();
    open.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    let mut file = open.open(lock).map_err(Taken::Io)?;
    let mut locked = file.try_lock();
    for _ in 0..LOOKS {
        // Perhaps only [`running`] looking, which holds it for a moment.
        if !matches!(locked, Err(TryLockError::WouldBlock)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        locked = file.try_lock();
    }
    match locked {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(Taken::ByOther(holder(&mut file))),
        Err(TryLockError::Error(e)) => return Err(Taken::Io(e)),
    }
    let _ = std::fs::remove_file(lock.with_file_name(LEAVING));
    // Who runs, for the next one to tell the user. Only a courtesy: the
    // lock works without it.
    let _ = file.set_len(0).and_then(|()| {
        file.seek(SeekFrom::Start(0))?;
        write!(file, "{who} (process {})", std::process::id())?;
        file.flush()
    });
    Ok(Running { _file: Some(file) })
}

/// Whether the bot runs in another program: the desktop app, `alwaysbot
/// face` or `alwaysbot listen`. It does not start or wait for anything.
pub fn running(paths: &Paths) -> bool {
    running_at(&paths.home.join(FILE_NAME))
}

fn running_at(lock: &Path) -> bool {
    let Ok(file) = OpenOptions::new().read(true).write(true).open(lock) else {
        return false;
    };
    matches!(file.try_lock(), Err(TryLockError::WouldBlock))
}

fn holder(file: &mut File) -> Option<String> {
    let mut text = String::new();
    file.take(200).read_to_string(&mut text).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_is_quitting_says_so_until_the_next_one_runs() {
        let folder = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: folder.path().to_path_buf(),
        };
        let first = claim(&paths, "the desktop app").unwrap();
        assert!(!is_leaving(&paths));
        leaving(&paths);
        assert!(claim(&paths, "the desktop app").is_err());
        assert!(is_leaving(&paths));
        drop(first);
        let _next = claim(&paths, "the desktop app").unwrap();
        assert!(!is_leaving(&paths));
    }

    #[test]
    fn a_second_one_is_turned_away_until_the_first_ends() {
        let folder = tempfile::tempdir().unwrap();
        let lock = folder.path().join(FILE_NAME);
        let first = claim_at(&lock, "the desktop app").unwrap();
        match claim_at(&lock, "alwaysbot listen") {
            Err(Taken::ByOther(Some(who))) => {
                assert!(who.starts_with("the desktop app (process "), "{who}");
            }
            // Windows locks keep other handles from reading the holder's name.
            Err(Taken::ByOther(None)) if cfg!(windows) => {}
            other => panic!("expected the lock to be taken, got {other:?}"),
        }
        drop(first);
        let second = claim_at(&lock, "alwaysbot listen").unwrap();
        drop(second);
        let text = std::fs::read_to_string(&lock).unwrap();
        assert!(text.starts_with("alwaysbot listen (process "), "{text}");
    }

    #[test]
    fn a_chat_can_tell_whether_the_bot_runs() {
        let folder = tempfile::tempdir().unwrap();
        let lock = folder.path().join(FILE_NAME);
        assert!(!running_at(&lock));
        assert!(!lock.exists());
        let first = claim_at(&lock, "the desktop app").unwrap();
        assert!(running_at(&lock));
        drop(first);
        assert!(!running_at(&lock));
        // Looking leaves the lock free.
        claim_at(&lock, "the desktop app").unwrap();
    }

    #[test]
    fn a_file_left_behind_does_not_block() {
        let folder = tempfile::tempdir().unwrap();
        let lock = folder.path().join(FILE_NAME);
        // As after a crash: the file is there, nobody holds it.
        std::fs::write(&lock, "the desktop app (process 1)").unwrap();
        claim_at(&lock, "the desktop app").unwrap();
    }

    #[test]
    fn makes_the_folder_on_first_start() {
        let folder = tempfile::tempdir().unwrap();
        let lock = folder.path().join("new").join(FILE_NAME);
        claim_at(&lock, "alwaysbot face").unwrap();
        assert!(lock.exists());
        // The desktop app often starts first: its lock makes the folder.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(lock.parent().unwrap()), 0o700);
            assert_eq!(mode(&lock), 0o600);
        }
    }
}
