//! Unread mail over IMAP, read only, for the morning brief.
//!
//! A deliberately small client: it logs in, opens the folder with EXAMINE
//! (which the server treats as read only, so nothing is marked as read),
//! asks for the unseen messages, fetches the From and Subject lines of the
//! newest few with BODY.PEEK, and logs out. TLS from the first byte (port
//! 993) is required, except for a server on this computer (a mail bridge),
//! which may speak plain IMAP.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use alwaysbot_core::brief::{self, Mail};

/// Most bytes read from the server in one session.
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// Longest line or literal taken from the server.
const MAX_LINE: usize = 1024 * 1024;

/// What is needed to read one mailbox.
#[derive(Clone)]
pub struct Account {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    /// Empty: INBOX.
    pub folder: String,
}

impl std::fmt::Debug for Account {
    // The password never shows, not even in a debug print.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

struct Session {
    reader: BufReader<Box<dyn Stream>>,
    read: usize,
    next_tag: u32,
}

/// One response line, with the literals (`{n}` blocks) that came inside it.
struct Line {
    text: String,
    literals: Vec<Vec<u8>>,
}

impl Session {
    fn connect(account: &Account, timeout: Duration) -> Result<Self, String> {
        let address = (account.host.as_str(), account.port)
            .to_socket_addrs()
            .map_err(|_| format!("{} could not be found", account.host))?
            .next()
            .ok_or_else(|| format!("{} could not be found", account.host))?;
        let tcp = TcpStream::connect_timeout(&address, timeout)
            .map_err(|e| format!("{} could not be reached: {e}", account.host))?;
        tcp.set_read_timeout(Some(timeout)).ok();
        tcp.set_write_timeout(Some(timeout)).ok();
        let plain = account.port != 993 && brief::loopback_host(&account.host);
        let stream: Box<dyn Stream> = if plain {
            Box::new(tcp)
        } else {
            Box::new(tls(&account.host, tcp)?)
        };
        let mut session = Session {
            reader: BufReader::new(stream),
            read: 0,
            next_tag: 1,
        };
        let greeting = session.line()?;
        if !greeting.text.starts_with("* OK") && !greeting.text.starts_with("* PREAUTH") {
            return Err("the server did not greet like an IMAP server".to_string());
        }
        Ok(session)
    }

    /// Reads one response line with its literals.
    fn line(&mut self) -> Result<Line, String> {
        let mut text = String::new();
        let mut literals = Vec::new();
        loop {
            let mut raw = Vec::new();
            let got = (&mut self.reader)
                .take(MAX_LINE as u64)
                .read_until(b'\n', &mut raw)
                .map_err(|e| format!("the server stopped answering: {e}"))?;
            if got == 0 {
                return Err("the server closed the connection".to_string());
            }
            self.count(got)?;
            let piece = String::from_utf8_lossy(&raw);
            let piece = piece.trim_end_matches(['\r', '\n']);
            text.push_str(piece);
            // A line ending in {n} is followed by n bytes, then the rest.
            let Some(size) = literal_size(piece) else {
                return Ok(Line { text, literals });
            };
            if size > MAX_LINE {
                return Err("the server sent too much".to_string());
            }
            let mut literal = vec![0; size];
            self.reader
                .read_exact(&mut literal)
                .map_err(|e| format!("the server stopped answering: {e}"))?;
            self.count(size)?;
            literals.push(literal);
        }
    }

    fn count(&mut self, bytes: usize) -> Result<(), String> {
        self.read += bytes;
        if self.read > MAX_BYTES {
            return Err("the server sent too much".to_string());
        }
        Ok(())
    }

    /// Sends a command and reads up to its tagged answer. `shown` is the
    /// command as it may appear in an error (never the password).
    fn command(&mut self, command: &str, shown: &str) -> Result<Vec<Line>, String> {
        let tag = format!("a{}", self.next_tag);
        self.next_tag += 1;
        let stream = self.reader.get_mut();
        stream
            .write_all(format!("{tag} {command}\r\n").as_bytes())
            .and_then(|()| stream.flush())
            .map_err(|e| format!("the server could not be written to: {e}"))?;
        let mut lines = Vec::new();
        loop {
            let line = self.line()?;
            if let Some(rest) = line.text.strip_prefix(&format!("{tag} ")) {
                if rest.get(..2).is_some_and(|s| s.eq_ignore_ascii_case("OK")) {
                    return Ok(lines);
                }
                return Err(format!(
                    "the server refused {shown}: {}",
                    alwaysbot_core::card::plain(rest, 120)
                ));
            }
            lines.push(line);
        }
    }
}

/// The n of a line ending in `{n}` (or `{n+}`).
fn literal_size(line: &str) -> Option<usize> {
    let open = line.strip_suffix('}')?.rfind('{')?;
    line[open + 1..line.len() - 1]
        .trim_end_matches('+')
        .parse()
        .ok()
}

fn tls(
    host: &str,
    tcp: TcpStream,
) -> Result<rustls::StreamOwned<rustls::ClientConnection, TcpStream>, String> {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    // The same ring provider the web client uses; its post-quantum key
    // exchange is not offered by ring, which is fine for reading mail.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|_| format!("'{host}' is not a server name"))?;
    let connection =
        rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    Ok(rustls::StreamOwned::new(connection, tcp))
}

/// An IMAP quoted string.
fn quoted(text: &str) -> Result<String, String> {
    if text.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
        return Err("a line break is not allowed here".to_string());
    }
    Ok(format!(
        "\"{}\"",
        text.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

/// The message numbers in `* SEARCH` lines.
fn search_numbers(lines: &[Line]) -> Vec<u32> {
    lines
        .iter()
        .filter_map(|line| {
            let upper = line.text.to_ascii_uppercase();
            upper
                .starts_with("* SEARCH")
                .then(|| line.text["* SEARCH".len()..].to_string())
        })
        .flat_map(|rest| {
            rest.split_whitespace()
                .filter_map(|n| n.parse().ok())
                .collect::<Vec<u32>>()
        })
        .collect()
}

/// Unread count and the newest `top` senders and subjects in `account`'s
/// folder, without changing anything on the server.
pub fn unread(account: &Account, top: usize, timeout: Duration) -> Result<Mail, String> {
    let mut session = Session::connect(account, timeout)?;
    let login = format!(
        "LOGIN {} {}",
        quoted(&account.user)?,
        quoted(&account.password)?
    );
    session.command(&login, "the login").map_err(|_| {
        "the server did not take the user name and password (Gmail, iCloud, Yahoo and others \
         need an app password here, not your usual one)"
            .to_string()
    })?;
    let folder = match account.folder.trim() {
        "" => "INBOX",
        folder => folder,
    };
    session.command(
        &format!("EXAMINE {}", quoted(folder)?),
        "opening the folder",
    )?;
    let found = session.command("SEARCH UNSEEN", "the search for unread mail")?;
    let mut numbers = search_numbers(&found);
    numbers.sort_unstable();
    numbers.dedup();
    let newest: Vec<u32> = numbers.iter().rev().take(top).copied().collect();
    let mut listed = Vec::new();
    if !newest.is_empty() {
        let set: Vec<String> = newest.iter().map(u32::to_string).collect();
        let fetched = session.command(
            &format!(
                "FETCH {} (BODY.PEEK[HEADER.FIELDS (FROM SUBJECT)])",
                set.join(",")
            ),
            "fetching senders",
        )?;
        let mut by_number: Vec<(u32, (String, String))> = fetched
            .iter()
            .filter_map(|line| {
                let number = line
                    .text
                    .strip_prefix("* ")?
                    .split_whitespace()
                    .next()?
                    .parse()
                    .ok()?;
                let header = line.literals.first()?;
                Some((number, alwaysbot_core::maildir::header_fields(header)?))
            })
            .collect();
        by_number.sort_by_key(|(number, _)| std::cmp::Reverse(*number));
        listed = by_number.into_iter().map(|(_, pair)| pair).collect();
    }
    let _ = session.command("LOGOUT", "logging out");
    Ok(Mail {
        unread: numbers.len(),
        more: false,
        top: listed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A stand-in IMAP server on this computer: answers each expected
    /// command in turn and records what it got.
    fn stand_in(password_ok: bool) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let mut seen = Vec::new();
            out.write_all(b"* OK IMAP4rev1 ready\r\n").unwrap();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let line = line.trim_end().to_string();
                let (tag, command) = line.split_once(' ').unwrap();
                let tag = tag.to_string();
                seen.push(command.to_string());
                let word = command.split(' ').next().unwrap().to_ascii_uppercase();
                let reply = match word.as_str() {
                    "LOGIN" if !password_ok => format!("{tag} NO [AUTHENTICATIONFAILED] nope\r\n"),
                    "LOGIN" => format!("{tag} OK logged in\r\n"),
                    "EXAMINE" => format!("* 40 EXISTS\r\n{tag} OK [READ-ONLY] done\r\n"),
                    "SEARCH" => format!("* SEARCH 3 12 39\r\n{tag} OK done\r\n"),
                    "FETCH" => {
                        let a = "From: Dana Smith <dana@example.com>\r\nSubject: Lunch?\r\n\r\n";
                        let b = "From: =?utf-8?Q?Ren=C3=A9?= <r@example.com>\r\nSubject: Re: plans\r\n\r\n";
                        format!(
                            "* 12 FETCH (BODY[HEADER.FIELDS (FROM SUBJECT)] {{{}}}\r\n{b})\r\n\
                             * 39 FETCH (BODY[HEADER.FIELDS (FROM SUBJECT)] {{{}}}\r\n{a})\r\n\
                             {tag} OK done\r\n",
                            b.len(),
                            a.len()
                        )
                    }
                    "LOGOUT" => format!("* BYE\r\n{tag} OK bye\r\n"),
                    _ => format!("{tag} BAD what\r\n"),
                };
                out.write_all(reply.as_bytes()).unwrap();
                if word == "LOGOUT" || (word == "LOGIN" && !password_ok) {
                    break;
                }
            }
            seen
        });
        (port, handle)
    }

    fn account(port: u16) -> Account {
        Account {
            host: "127.0.0.1".into(),
            port,
            user: "me@example.com".into(),
            password: "app \"pass\"".into(),
            folder: String::new(),
        }
    }

    #[test]
    fn reads_unread_mail_without_marking_it() {
        let (port, server) = stand_in(true);
        let mail = unread(&account(port), 2, Duration::from_secs(5)).unwrap();
        assert_eq!(mail.unread, 3);
        assert_eq!(
            mail.top,
            [
                (
                    "Dana Smith <dana@example.com>".to_string(),
                    "Lunch?".to_string()
                ),
                ("René <r@example.com>".to_string(), "Re: plans".to_string()),
            ]
        );
        let seen = server.join().unwrap();
        assert_eq!(seen[0], r#"LOGIN "me@example.com" "app \"pass\"""#);
        assert_eq!(seen[1], r#"EXAMINE "INBOX""#, "read only");
        assert_eq!(seen[2], "SEARCH UNSEEN");
        assert_eq!(
            seen[3],
            "FETCH 39,12 (BODY.PEEK[HEADER.FIELDS (FROM SUBJECT)])"
        );
        assert!(seen.iter().all(|c| !c.contains("STORE")));
    }

    #[test]
    fn a_refused_login_says_what_to_do_and_never_shows_the_password() {
        let (port, server) = stand_in(false);
        let why = unread(&account(port), 3, Duration::from_secs(5)).unwrap_err();
        assert!(why.contains("app password"), "{why}");
        assert!(!why.contains("pass\""));
        server.join().unwrap();
        assert!(!format!("{:?}", account(1)).contains("pass"));
    }

    #[test]
    fn literals_and_quoting() {
        assert_eq!(literal_size("* 1 FETCH (BODY[] {42}"), Some(42));
        assert_eq!(literal_size("* 1 FETCH (BODY[] {42+}"), Some(42));
        assert_eq!(literal_size("* OK done"), None);
        assert!(quoted("a\r\nb").is_err());
    }
}
