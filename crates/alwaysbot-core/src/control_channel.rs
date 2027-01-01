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
    // Requests are a word or two; a longer line is cut there and dropped.
    if let Some(line) = read_line(stream, MAX_LINE) {
        on_line(&line);
    }
}

/// One trimmed line of fewer than `max` bytes, unless it is empty.
fn read_line(stream: impl std::io::Read, max: u64) -> Option<String> {
    let mut line = String::new();
    let stream = std::io::Read::take(stream, max);
    let read = BufReader::new(stream).read_line(&mut line).is_ok();
    let line = line.trim();
    (read && (line.len() as u64) < max && !line.is_empty()).then(|| line.to_string())
}

// --- Calls that are answered ------------------------------------------------

/// The longest call read by [`serve_calls`], in bytes.
const MAX_CALL: u64 = 32 * 1024;

/// Most calls answered at once; further ones are closed unanswered.
const MAX_CALLS: usize = 32;

/// How long a caller waits for the next line of an answer. The one who
/// answers sends a line every second or so.
#[cfg_attr(windows, allow(dead_code))]
const NEXT_LINE: Duration = Duration::from_secs(15);

/// Sends `line` to whoever serves calls at `path` and returns what the
/// answer is read from, line by line. Dropping it takes the call back. An
/// error means nobody listens.
pub fn call(path: &Path, line: &str) -> std::io::Result<Box<dyn BufRead + Send>> {
    platform::call(path, line)
}

/// Starts taking calls at `path`: `answer` gets each call's line and what
/// to write the answer to, on a thread of the call's own. Reading and
/// writing never overlap, which a Windows pipe would not allow; an error
/// from a write means the caller has gone.
pub fn serve_calls(
    path: &Path,
    answer: impl Fn(&str, &mut dyn Write) + Send + Sync + 'static,
) -> std::io::Result<()> {
    if answers(path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrInUse,
            "calls are already taken there",
        ));
    }
    platform::serve_calls(path, std::sync::Arc::new(answer))
}

/// What [`serve_calls`] answers with.
type Answer = std::sync::Arc<dyn Fn(&str, &mut dyn Write) + Send + Sync>;

/// Answers one call on a thread of its own, unless too many are running.
fn answer_call<S: std::io::Read + Write + Send + 'static>(
    mut stream: S,
    answer: &Answer,
    running: &std::sync::Arc<()>,
) {
    if std::sync::Arc::strong_count(running) > MAX_CALLS {
        return;
    }
    let (answer, running) = (answer.clone(), running.clone());
    std::thread::spawn(move || {
        if let Some(line) = read_line(&mut stream, MAX_CALL) {
            answer(&line, &mut stream);
        }
        drop(running);
    });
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

    /// A socket at `path` that only its owner can connect to.
    fn bind(path: &Path) -> std::io::Result<UnixListener> {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::remove_file(path);
        if let Some(folder) = path.parent() {
            crate::private::create_folder(folder)?;
        }
        let listener = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    }

    pub fn serve(
        path: &Path,
        on_line: impl Fn(&str) + Send + Sync + 'static,
    ) -> std::io::Result<()> {
        let listener = bind(path)?;
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                // A caller that sends nothing must not hold up the next one.
                let _ = stream.set_read_timeout(Some(WAIT));
                read_request(stream, &on_line);
            }
        });
        Ok(())
    }

    pub fn call(path: &Path, line: &str) -> std::io::Result<Box<dyn BufRead + Send>> {
        let mut stream = UnixStream::connect(path)?;
        stream.set_write_timeout(Some(WAIT))?;
        stream.set_read_timeout(Some(NEXT_LINE))?;
        writeln!(stream, "{line}")?;
        Ok(Box::new(BufReader::new(stream)))
    }

    pub fn serve_calls(path: &Path, answer: Answer) -> std::io::Result<()> {
        let listener = bind(path)?;
        std::thread::spawn(move || {
            let running = std::sync::Arc::new(());
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(WAIT));
                let _ = stream.set_write_timeout(Some(WAIT));
                answer_call(stream, &answer, &running);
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
    use interprocess::local_socket::{
        prelude::*, GenericNamespaced, Listener, ListenerOptions, Stream,
    };
    use interprocess::os::windows::local_socket::ListenerOptionsExt;
    use interprocess::os::windows::security_descriptor::SecurityDescriptor;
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

    /// Connects to the pipe, if it is this user's: a pipe's name can be
    /// taken by any account on the computer.
    fn connect(path: &Path) -> std::io::Result<Stream> {
        let name = pipe_name(path).to_ns_name::<GenericNamespaced>()?;
        let stream = Stream::connect(name)?;
        let ours = stream
            .peer_creds()?
            .pid()
            .is_some_and(alwaysbot_layer::windows::runs_as_this_user);
        if !ours {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "another user's program answers there",
            ));
        }
        Ok(stream)
    }

    /// Makes the pipe, which only this user (and Windows itself) may open.
    fn listen(path: &Path) -> std::io::Result<Listener> {
        let name = pipe_name(path).to_ns_name::<GenericNamespaced>()?;
        let only_ours = widestring::u16cstr!("D:P(A;;GA;;;OW)(A;;GA;;;SY)");
        ListenerOptions::new()
            .name(name)
            .security_descriptor(SecurityDescriptor::deserialize(only_ours)?)
            .create_sync()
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
        let listener = listen(path)?;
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

    pub fn call(path: &Path, line: &str) -> std::io::Result<Box<dyn BufRead + Send>> {
        let mut stream = connect(path)?;
        writeln!(stream, "{line}")?;
        stream.flush()?;
        Ok(Box::new(BufReader::new(stream)))
    }

    pub fn serve_calls(path: &Path, answer: Answer) -> std::io::Result<()> {
        let listener = listen(path)?;
        std::thread::spawn(move || {
            let running = Arc::new(());
            for stream in listener.incoming().flatten() {
                answer_call(stream, &answer, &running);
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

    #[test]
    fn a_call_is_answered_line_by_line_and_notices_a_caller_who_left() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("calls.sock");
        assert!(call(&path, "hello").is_err());
        let (gone, left) = mpsc::channel();
        serve_calls(&path, move |line, out| {
            writeln!(out, "one {line}").unwrap();
            writeln!(out, "two {line}").unwrap();
            if line == "stay" {
                while writeln!(out, "waiting").and_then(|()| out.flush()).is_ok() {
                    std::thread::sleep(Duration::from_millis(10));
                }
                gone.send(()).unwrap();
            }
        })
        .unwrap();
        let lines: Vec<String> = call(&path, "hello")
            .unwrap()
            .lines()
            .map(Result::unwrap)
            .collect();
        assert_eq!(lines, ["one hello", "two hello"]);

        let mut answer = call(&path, "stay").unwrap();
        let mut line = String::new();
        answer.read_line(&mut line).unwrap();
        answer.read_line(&mut line).unwrap();
        assert_eq!(line, "one stay\ntwo stay\n");
        assert!(left.try_recv().is_err());
        drop(answer);
        left.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_may_call() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("calls.sock");
        serve_calls(&path, |_, _| {}).unwrap();
        let control = folder.path().join("desktop.sock");
        serve(&control, |_| {}).unwrap();
        for path in [path, control] {
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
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
