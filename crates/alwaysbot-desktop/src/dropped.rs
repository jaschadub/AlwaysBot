//! Files dropped on the bot that the page cannot read as text itself: PDFs,
//! and files the desktop hands over only as a `file://` address. Only the
//! one file dropped is read, as text; nothing next to it.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

/// PDFs bigger than this are not read.
pub const MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;
/// Text files bigger than this are not read (the same as the page's own
/// limit, so a file is treated alike however the desktop hands it over).
pub const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
/// How long reading a PDF may take before it is given up.
const PDF_SECONDS: u64 = 20;

/// The text of a dropped file: a PDF's words, or the file itself when it
/// is text.
pub fn text_of(name: &str, bytes: &[u8]) -> Result<String, String> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("{name} is too big for me to read."));
    }
    let text = if is_pdf(bytes) {
        pdf_text(name, bytes.to_vec())?
    } else {
        if bytes.len() > MAX_TEXT_BYTES {
            return Err(format!("{name} is too big for me to read."));
        }
        match std::str::from_utf8(bytes) {
            Ok(text) if !text.contains('\0') => text.to_string(),
            _ => {
                return Err(format!(
                    "I can only read text files and PDFs with text in them for now, not {name}."
                ))
            }
        }
    };
    if text.trim().is_empty() {
        return Err(if is_pdf(bytes) {
            format!("{name} has no text I can read; it may be scanned pages.")
        } else {
            format!("{name} is empty.")
        });
    }
    Ok(text)
}

fn is_pdf(bytes: &[u8]) -> bool {
    // The header may follow a little junk; readers look in the first KB.
    bytes
        .get(..bytes.len().min(1024))
        .is_some_and(|head| head.windows(5).any(|w| w == b"%PDF-"))
}

/// The words of a PDF, in reading order as far as the file tells it. The
/// reader runs on its own thread: a broken file may make it panic or take
/// for ever, and neither may take the bot down.
fn pdf_text(name: &str, bytes: Vec<u8>) -> Result<String, String> {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let text = std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem(&bytes));
        let _ = done.send(text);
    });
    match result.recv_timeout(Duration::from_secs(PDF_SECONDS)) {
        Ok(Ok(Ok(text))) => Ok(tidy(&text)),
        Ok(Ok(Err(e))) => Err(format!("I could not read {name}: {e}")),
        Ok(Err(_)) => Err(format!("I could not read {name}; the PDF looks broken.")),
        Err(_) => Err(format!("{name} took too long to read.")),
    }
}

/// PDF text comes with runs of blank lines and stray spaces.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(line);
    }
    out
}

/// The path in a `file://` address, such as one a file manager gives for a
/// dragged file.
pub fn path_of(uri: &str) -> Result<PathBuf, String> {
    let uri = uri
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'));
    let rest = uri
        .and_then(|uri| {
            uri.strip_prefix("file://")
                .or_else(|| uri.strip_prefix("FILE://"))
        })
        .ok_or("that is not a file address")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return Err("only files on this computer can be read".to_string());
    }
    let bytes = percent_decode(rest)?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(bytes)
            .map(PathBuf::from)
            .map_err(|_| "the file name could not be read".to_string())
    }
}

fn percent_decode(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = text
                .get(at + 1..at + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .ok_or("the file address is garbled")?;
            out.push(hex);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    if out.contains(&0) {
        return Err("the file address is garbled".to_string());
    }
    Ok(out)
}

/// Reads the one file at a `file://` address: its name and its text. Only
/// a plain file is read, never a folder or a device.
pub fn read_uri(uri: &str) -> Result<(String, String), String> {
    let path = path_of(uri)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "that file".to_string());
    let meta = std::fs::metadata(&path).map_err(|e| format!("I could not open {name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name} is not a file I can read."));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{name} is too big for me to read."));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("I could not read {name}: {e}"))?;
    let text = text_of(&name, &bytes)?;
    Ok((name, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF with "Hello PDF" on it, written by hand.
    fn tiny_pdf() -> Vec<u8> {
        let content = "BT /F1 24 Tf 72 720 Td (Hello PDF) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>"
                .to_string(),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn a_pdf_is_read_as_its_words() {
        let text = text_of("hello.pdf", &tiny_pdf()).unwrap();
        assert!(text.contains("Hello PDF"), "{text:?}");
    }

    #[test]
    fn broken_or_binary_files_are_turned_away_kindly() {
        let mut broken = b"%PDF-1.4\n".to_vec();
        broken.extend([0xff; 64]);
        assert!(text_of("broken.pdf", &broken).is_err());
        assert!(text_of("photo.png", &[0x89, b'P', b'N', b'G', 0, 1, 2])
            .unwrap_err()
            .contains("text files and PDFs"));
        assert_eq!(text_of("notes.md", b"# Hi\n").unwrap(), "# Hi\n");
    }

    #[test]
    fn a_file_address_is_read_once_and_only_as_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("my notes.pdf");
        std::fs::write(&file, tiny_pdf()).unwrap();
        let uri = format!("file://{}", file.display()).replace(' ', "%20");
        let (name, text) = read_uri(&format!("# comment\n{uri}\n")).unwrap();
        assert_eq!(name, "my notes.pdf");
        assert!(text.contains("Hello PDF"));
        let folder = format!("file://{}", dir.path().display());
        assert!(read_uri(&folder).unwrap_err().contains("not a file"));
        assert!(read_uri("https://example.com/a.pdf").is_err());
        assert!(read_uri("file://server/share/a.pdf").is_err());
        assert!(read_uri("file:///tmp/a%00b").is_err());
    }
}
