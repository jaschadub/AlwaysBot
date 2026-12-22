//! The line the running desktop app listens on, so `alwaysbot-desktop
//! --talk`, the `alwaysbot` command line and the tray can hand it a
//! one-word request.
//!
//! On Linux and macOS it is a Unix socket, `desktop.sock` in AlwaysBot's
//! folder. Windows has no Unix sockets in Rust's standard library, so there
//! it is a named pipe whose name is made from the same path, which keeps
//! one channel per AlwaysBot folder (and so per user and per test folder).

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::time::Duration;

/// How long a request may take to write or read. A named pipe has no
/// timeouts, so Windows does without.
#[cfg_attr(windows, allow(dead_code))]
const WAIT: Duration = Duration::from_secs(2);

/// The longest request read, in bytes.
const MAX_LINE: u64 = 4096;

/// Writes `line` to whoever listens at `path`. An error means nobody does.
pub fn send_line(path: &Path, line: &str) -> std::io::Result<()> {
    platform::send_line(path, line)
}

/// Whether something listens at `path`.
pub fn answers(path: &Path) -> bool {
    platform::answers(path)
}

/// Starts listening at `path` and calls `on_line` with each request's first
/// line, trimmed, on a thread of its own. A channel left behind by a run
/// that has gone is replaced; one that still answers is an error.
pub fn serve(path: &Path, on_line: impl Fn(&str) + Send + Sync + 'static) -> std::io::Result<()> {
    if answers(path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrInUse,
            "AlwaysBot's face is already running",
        ));
    }
    platform::serve(path, on_line)
}

/// Removes what [`serve`] left on disk, if anything. Only a socket is
/// removed, never another kind of file that happens to have its name.
pub fn remove(path: &Path) {
    platform::remove(path)
}

/// Reads one line from `stream` and hands it on, trimmed.
fn read_request(stream: impl std::io::Read, on_line: &impl Fn(&str)) {
    let mut line = String::new();
    // Requests are a word or two; a longer line is cut there and dropped.
    let stream = std::io::Read::take(stream, MAX_LINE);
    if BufReader::new(stream).read_line(&mut line).is_ok() && (line.len() as u64) < MAX_LINE {
        let line = line.trim();
        if !line.is_empty() {
            on_line(line);
        }
    }
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::os::unix::net::{UnixListener, UnixStream};

    pub fn send_line(path: &Path, line: &str) -> std::io::Result<()> {
        let mut stream = UnixStream::connect(path)?;
        stream.set_write_timeout(Some(WAIT))?;
        writeln!(stream, "{line}")
    }

    pub fn answers(path: &Path) -> bool {
        UnixStream::connect(path).is_ok()
    }

    pub fn serve(
        path: &Path,
        on_line: impl Fn(&str) + Send + Sync + 'static,
    ) -> std::io::Result<()> {
        let _ = std::fs::remove_file(path);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let listener = UnixListener::bind(path)?;
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                // A caller that sends nothing must not hold up the next one.
                let _ = stream.set_read_timeout(Some(WAIT));
                read_request(stream, &on_line);
            }
        });
        Ok(())
    }

    pub fn remove(path: &Path) {
        use std::os::unix::fs::FileTypeExt;
        let is_socket = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket());
        if is_socket {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use interprocess::local_socket::{prelude::*, GenericNamespaced, ListenerOptions, Stream};
    use std::sync::Arc;

    /// The pipe's name for `path`: the same folder always gives the same
    /// name, and different folders different ones.
    pub(super) fn pipe_name(path: &Path) -> String {
        use sha2::{Digest, Sha256};
        let lowered = path.to_string_lossy().to_lowercase();
        let digest = Sha256::digest(lowered.as_bytes());
        let short: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        format!("alwaysbot-{short}")
    }

    fn connect(path: &Path) -> std::io::Result<Stream> {
        let name = pipe_name(path).to_ns_name::<GenericNamespaced>()?;
        Stream::connect(name)
    }

    pub fn send_line(path: &Path, line: &str) -> std::io::Result<()> {
        let mut stream = connect(path)?;
        writeln!(stream, "{line}")?;
        stream.flush()
    }

    pub fn answers(path: &Path) -> bool {
        connect(path).is_ok()
    }

    pub fn serve(
        path: &Path,
        on_line: impl Fn(&str) + Send + Sync + 'static,
    ) -> std::io::Result<()> {
        let name = pipe_name(path).to_ns_name::<GenericNamespaced>()?;
        let listener = ListenerOptions::new().name(name).create_sync()?;
        let on_line = Arc::new(on_line);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                // A pipe has no read timeout: each caller gets a thread, so
                // one that sends nothing holds up nobody else.
                let on_line = Arc::clone(&on_line);
                std::thread::spawn(move || read_request(stream, &*on_line));
            }
        });
        Ok(())
    }

    /// A named pipe leaves nothing on disk.
    pub fn remove(_path: &Path) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_request_reaches_the_listener() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("desktop.sock");
        assert!(!answers(&path));
        assert!(send_line(&path, "talk").is_err());
        let (tx, rx) = mpsc::channel();
        serve(&path, move |line| tx.send(line.to_string()).unwrap()).unwrap();
        send_line(&path, "talk").unwrap();
        send_line(&path, "chat").unwrap();
        let wait = Duration::from_secs(5);
        let mut got = vec![
            rx.recv_timeout(wait).unwrap(),
            rx.recv_timeout(wait).unwrap(),
        ];
        got.sort();
        assert_eq!(got, ["chat", "talk"]);
        assert!(answers(&path));
        assert!(serve(&path, |_| {}).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn each_folder_has_its_own_pipe() {
        let a = platform::pipe_name(Path::new(
            r"C:\Users\sam\AppData\Roaming\alwaysbot\desktop.sock",
        ));
        let b = platform::pipe_name(Path::new(
            r"C:\Users\ana\AppData\Roaming\alwaysbot\desktop.sock",
        ));
        let c = platform::pipe_name(Path::new(
            r"c:\users\sam\appdata\roaming\alwaysbot\desktop.sock",
        ));
        assert_ne!(a, b);
        assert_eq!(a, c);
    }

    #[test]
    fn an_endless_line_is_dropped() {
        let heard = std::cell::RefCell::new(Vec::new());
        let hear = |line: &str| heard.borrow_mut().push(line.to_string());
        read_request(std::io::repeat(b'a'), &hear);
        read_request(&b"talk\nmore"[..], &hear);
        assert_eq!(*heard.borrow(), ["talk"]);
    }
}
