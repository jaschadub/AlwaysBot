//! Files and folders that only their owner may read.
//!
//! AlwaysBot's folder holds the conversation, what the bot remembers, the
//! notes index and the personality, so what it writes there is created for
//! its owner only: folders 0700, files 0600. A file that is written again
//! loses any read or write permission it gave to others. Nothing here ever
//! widens a mode. On systems without Unix modes these are plain writes.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// The files SQLite may keep beside a database. SQLite gives the ones it
/// creates the database's own mode, so a private database has private
/// ones; ones left from before are narrowed with it.
pub const SQLITE_SIDECARS: [&str; 3] = ["-journal", "-wal", "-shm"];

/// Creates `folder` and its missing parents; the folders created here are
/// owner-only. Folders that are already there are left as they are.
pub fn create_folder(folder: &Path) -> std::io::Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(folder)
}

/// Writes `bytes` to `path`, which only its owner can read: a new file is
/// created 0600, and one that is there loses what it let others do. Its
/// folder is created as [`create_folder`] does. The file is replaced whole
/// or not at all, as [`replace`] does.
pub fn write(path: &Path, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        create_folder(parent)?;
    }
    narrow(path)?;
    swap(path, bytes.as_ref(), true)
}

/// Writes `bytes` to `path` so that a crash or a full disk leaves either
/// the old file or the new one, never an empty or cut one. For files that
/// are the user's or another program's: one that is there keeps its mode,
/// and a new one gets the usual mode.
pub fn replace(path: &Path, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    swap(path, bytes.as_ref(), false)
}

/// Writes a file beside `path` and renames it over `path`.
fn swap(path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    // A link stays a link: what it leads to is replaced.
    let real = match std::fs::canonicalize(path) {
        Ok(real) => Some(real),
        // A link to nothing: writing through it makes the file.
        Err(_) if path.is_symlink() => return write_over(path, bytes, private),
        Err(_) => None,
    };
    let there = match &real {
        // Opening it says no where writing over it would have: to a
        // read-only file or a folder.
        Some(real) => {
            let file = std::fs::OpenOptions::new().write(true).open(real)?;
            let meta = file.metadata()?;
            if !meta.is_file() {
                return write_over(path, bytes, private);
            }
            Some(meta.permissions())
        }
        None => None,
    };
    let target = real.as_deref().unwrap_or(path);
    let partial = beside(target)?;
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    if private || there.is_some() {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut out = match open.open(&partial) {
        Ok(out) => out,
        // The file may be written but nothing added to its folder.
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && there.is_some() => {
            return write_over(path, bytes, private);
        }
        Err(e) => return Err(e),
    };
    let written = (|| {
        out.write_all(bytes)?;
        if let Some(permissions) = there {
            out.set_permissions(permissions)?;
        }
        // On the disk before the name is, or a power cut could leave the
        // name with nothing behind it. An empty marker has nothing to lose.
        if !bytes.is_empty() {
            out.sync_all()?;
        }
        drop(out);
        std::fs::rename(&partial, target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// Writes in place, for what cannot be replaced by a rename.
fn write_over(path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    open.open(path)?.write_all(bytes)
}

/// A hidden name in the folder of `path` that no other write uses.
fn beside(path: &Path) -> std::io::Result<std::path::PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("that is not a file's name"))?;
    let mut hidden = std::ffi::OsString::from(".");
    hidden.push(name);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    hidden.push(format!(".{}-{number}.new", std::process::id()));
    Ok(path.with_file_name(hidden))
}

/// Makes ready a database file at `path` before SQLite opens it: creates
/// it empty and owner-only when it is not there (SQLite takes an empty
/// file as a new database), and narrows it and the files SQLite keeps
/// beside it when they let others in.
pub fn prepare_database(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        create_folder(parent)?;
    }
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    match open.open(path) {
        // One that is there is not opened here, so a read-only one stays
        // readable.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        other => drop(other?),
    }
    narrow(path)?;
    for suffix in SQLITE_SIDECARS {
        narrow(&sidecar(path, suffix))?;
    }
    Ok(())
}

/// `memory.db-wal` for `memory.db` and `-wal`.
pub fn sidecar(path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    name.into()
}

/// The mode of `path` when it lets anyone but its owner in (any group or
/// other bit); `None` when it does not, or is not there.
#[cfg(unix)]
pub fn open_to_others(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path).ok()?.permissions().mode() & 0o777;
    (mode & 0o077 != 0).then_some(mode)
}

#[cfg(not(unix))]
pub fn open_to_others(_path: &Path) -> Option<u32> {
    None
}

/// Takes the group and other bits off `path` when it has any. A path that
/// is not there is left alone.
#[cfg(unix)]
fn narrow(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    match open_to_others(path) {
        Some(mode) => std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o700)),
        None => Ok(()),
    }
}

#[cfg(not(unix))]
fn narrow(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn new_folders_and_files_are_the_owners_only() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a/b/config.toml");
        write(&file, "x").unwrap();
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&dir.path().join("a")), 0o700);
        assert_eq!(mode(&dir.path().join("a/b")), 0o700);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "x");
    }

    #[test]
    fn writing_again_narrows_but_never_widens() {
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("dnd.json");
        std::fs::write(&open, "old").unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o664)).unwrap();
        write(&open, "new").unwrap();
        assert_eq!(mode(&open), 0o600);
        assert_eq!(std::fs::read_to_string(&open).unwrap(), "new");

        let read_only = dir.path().join("ro");
        std::fs::write(&read_only, "").unwrap();
        std::fs::set_permissions(&read_only, std::fs::Permissions::from_mode(0o400)).unwrap();
        prepare_database(&read_only).unwrap();
        assert_eq!(mode(&read_only), 0o400, "a narrower mode stays");
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_is_replaced_whole_and_nothing_is_left_beside_it() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        write(&file, "old").unwrap();
        // Whoever has the old file open still reads all of it.
        let before = std::fs::File::open(&file).unwrap();
        write(&file, "new").unwrap();
        assert_eq!(std::io::read_to_string(&before).unwrap(), "old");
        assert_ne!(
            before.metadata().unwrap().ino(),
            std::fs::metadata(&file).unwrap().ino()
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(names(dir.path()), ["config.toml"]);
    }

    #[test]
    fn a_link_stays_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("dotfiles/config.toml");
        let link = dir.path().join("config.toml");
        std::fs::create_dir(dir.path().join("dotfiles")).unwrap();
        std::os::unix::fs::symlink("dotfiles/config.toml", &link).unwrap();
        write(&link, "first").unwrap();
        assert_eq!(mode(&real), 0o600);
        write(&link, "second").unwrap();
        assert!(link.is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "second");
        assert_eq!(names(&dir.path().join("dotfiles")), ["config.toml"]);
    }

    #[test]
    fn replacing_keeps_the_mode() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("Memory.md");
        std::fs::write(&note, "old").unwrap();
        for wanted in [0o664, 0o600] {
            std::fs::set_permissions(&note, std::fs::Permissions::from_mode(wanted)).unwrap();
            replace(&note, "new").unwrap();
            assert_eq!(mode(&note), wanted);
        }
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "new");
    }

    #[test]
    fn a_write_that_fails_leaves_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        assert!(write(&folder, "x").is_err());
        assert_eq!(names(dir.path()), ["folder"]);
        // `/dev/full` is a disk without room.
        let full = Path::new("/dev/full");
        if full.exists() {
            assert!(replace(full, "x").is_err());
        }
    }

    #[test]
    fn a_folder_already_there_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        write(&dir.path().join("f"), "x").unwrap();
        assert_eq!(mode(dir.path()), 0o755);
    }

    #[test]
    fn a_database_and_its_leftovers_are_made_private() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("memory.db");
        prepare_database(&db).unwrap();
        assert_eq!(mode(&db), 0o600);
        assert_eq!(std::fs::metadata(&db).unwrap().len(), 0);

        std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o644)).unwrap();
        let wal = sidecar(&db, "-wal");
        std::fs::write(&wal, "").unwrap();
        std::fs::set_permissions(&wal, std::fs::Permissions::from_mode(0o644)).unwrap();
        prepare_database(&db).unwrap();
        assert_eq!(mode(&db), 0o600);
        assert_eq!(mode(&wal), 0o600);
        assert_eq!(open_to_others(&db), None);
    }
}
