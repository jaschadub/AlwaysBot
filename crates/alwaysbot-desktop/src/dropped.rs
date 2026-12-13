//! Files dropped on the bot, read as text in Rust: plain text (UTF-8 or an
//! older Windows encoding), PDFs, Word, OpenDocument and RTF files, whether
//! the page hands over the bytes or the desktop a `file://` address. Only
//! the one file dropped is read, as text; nothing next to it.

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

/// What a refused file is told.
fn not_readable(name: &str) -> String {
    format!(
        "I can read text files, PDFs with text in them, Word, OpenDocument and RTF \
         files for now, not {name}."
    )
}

/// The text of a dropped file: a PDF's words, a Word or OpenDocument
/// file's text, an RTF file without its formatting, or the file itself
/// when it is text (UTF-8, or an older Windows encoding, converted).
pub fn text_of(name: &str, bytes: &[u8]) -> Result<String, String> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("{name} is too big for me to read."));
    }
    let text = if is_pdf(bytes) {
        pdf_text(name, bytes.to_vec())?
    } else if bytes.starts_with(b"PK\x03\x04") {
        office_text(name, bytes)?
    } else {
        if bytes.len() > MAX_TEXT_BYTES {
            return Err(format!("{name} is too big for me to read."));
        }
        let text = plain_text(bytes).ok_or_else(|| not_readable(name))?;
        if text.trim_start().starts_with("{\\rtf") {
            rtf_text(&text)
        } else {
            text
        }
    };
    if text.trim().is_empty() {
        return Err(if is_pdf(bytes) {
            format!("{name} has no text I can read; it may be scanned pages.")
        } else {
            format!("{name} has no text in it.")
        });
    }
    Ok(text)
}

/// Text as it is: UTF-8, or else an older Windows encoding (Windows-1252,
/// which covers Latin-1's letters). `None` for anything that looks like a
/// program or a picture rather than text.
fn plain_text(bytes: &[u8]) -> Option<String> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if bytes.contains(&0) {
        return None;
    }
    // Text has almost no control bytes besides tab, newline and return.
    let odd = bytes
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c))
        .count();
    if odd * 100 > bytes.len().max(1) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_string()),
        Err(_) => {
            let (text, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
            Some(text.into_owned())
        }
    }
}

/// Unpacked parts bigger than this are not read: a small zip file can
/// unpack to gigabytes.
const MAX_UNPACKED_BYTES: u64 = 20 * 1024 * 1024;

/// The text of a Word (.docx) or OpenDocument (.odt) file: both are zip
/// files with the text in one XML part. Only that part is read, never
/// more than [`MAX_UNPACKED_BYTES`] of it; macros, pictures and links to
/// other files are never touched.
fn office_text(name: &str, bytes: &[u8]) -> Result<String, String> {
    use std::io::Read;
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| not_readable(name))?;
    let part = ["word/document.xml", "content.xml"]
        .into_iter()
        .find(|part| archive.by_name(part).is_ok())
        .ok_or_else(|| not_readable(name))?;
    let entry = archive
        .by_name(part)
        .map_err(|e| format!("I could not read {name}: {e}"))?;
    if entry.size() > MAX_UNPACKED_BYTES {
        return Err(format!("{name} is too big for me to read."));
    }
    let mut xml = Vec::new();
    // The size in the zip's own list can lie; the read stops anyway.
    entry
        .take(MAX_UNPACKED_BYTES + 1)
        .read_to_end(&mut xml)
        .map_err(|e| format!("I could not read {name}: {e}"))?;
    if xml.len() as u64 > MAX_UNPACKED_BYTES {
        return Err(format!("{name} is too big for me to read."));
    }
    Ok(xml_text(&xml))
}

/// The words in a document's XML: paragraphs and headings end a line,
/// tabs and breaks keep their place. Field codes and deleted text are left
/// out. Entities other than XML's own are never expanded.
fn xml_text(xml: &[u8]) -> String {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut out = String::new();
    let mut buf = Vec::new();
    // Inside text that is not shown: field codes, deleted runs.
    let mut hidden = 0usize;
    // A broken document ends the reading where it breaks.
    while let Ok(event) = reader.read_event_into(&mut buf) {
        match event {
            Event::Start(tag) => {
                if matches!(
                    tag.local_name().into_inner(),
                    "instrText" | "delText" | "del"
                ) {
                    hidden += 1;
                }
            }
            Event::End(tag) => match tag.local_name().into_inner() {
                "instrText" | "delText" | "del" => hidden = hidden.saturating_sub(1),
                "p" | "h" => out.push('\n'),
                _ => {}
            },
            Event::Empty(tag) => match tag.local_name().into_inner() {
                "tab" => out.push('\t'),
                "br" | "cr" | "line-break" => out.push('\n'),
                "s" => out.push(' '),
                "p" | "h" => out.push('\n'),
                _ => {}
            },
            // Line breaks between tags only lay out the XML.
            Event::Text(text)
                if hidden == 0 && !(text.trim().is_empty() && text.contains('\n')) =>
            {
                out.push_str(&text);
            }
            Event::GeneralRef(name) if hidden == 0 => {
                // &amp; and the like, and numbered characters.
                let name: &str = &name;
                let ch = match name {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    n => n
                        .strip_prefix("#x")
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                        .or_else(|| n.strip_prefix('#').and_then(|d| d.parse().ok()))
                        .and_then(char::from_u32),
                };
                out.extend(ch);
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    tidy(&out)
}

/// The words in an RTF file: groups that hold no text (fonts, colors,
/// pictures, document data) are skipped, \par and \line end lines, \'hh
/// and \uN characters are decoded.
fn rtf_text(rtf: &str) -> String {
    const SKIPPED: &[&str] = &[
        "fonttbl",
        "colortbl",
        "stylesheet",
        "info",
        "pict",
        "object",
        "header",
        "footer",
        "headerl",
        "headerr",
        "footerl",
        "footerr",
        "themedata",
        "colorschememapping",
        "datastore",
        "latentstyles",
        "listtable",
        "listoverridetable",
        "rsidtbl",
        "generator",
        "xmlnstbl",
        "mmathPr",
        "fldinst",
        "filetbl",
        "revtbl",
        "pgdsctbl",
    ];
    let chars: Vec<char> = rtf.chars().collect();
    let mut out = String::new();
    // Per open group: whether its text is skipped.
    let mut groups: Vec<bool> = Vec::new();
    let mut skip = false;
    // After \uN, how many fallback characters to leave out.
    let mut fallback = 0usize;
    let mut i = 0;
    let push = |out: &mut String, skip: bool, c: char| {
        if !skip {
            out.push(c);
        }
    };
    while i < chars.len() {
        let c = chars[i];
        match c {
            '{' => {
                groups.push(skip);
                i += 1;
                // {\* ...} is a group a reader may skip.
                if chars.get(i) == Some(&'\\') && chars.get(i + 1) == Some(&'*') {
                    skip = true;
                }
            }
            '}' => {
                skip = groups.pop().unwrap_or(false);
                i += 1;
            }
            '\\' => {
                i += 1;
                let Some(&next) = chars.get(i) else { break };
                if next.is_ascii_alphabetic() {
                    let start = i;
                    while chars.get(i).is_some_and(char::is_ascii_alphabetic) {
                        i += 1;
                    }
                    let word: String = chars[start..i].iter().collect();
                    let num_start = i;
                    if chars.get(i) == Some(&'-') {
                        i += 1;
                    }
                    while chars.get(i).is_some_and(char::is_ascii_digit) {
                        i += 1;
                    }
                    let number: Option<i32> =
                        chars[num_start..i].iter().collect::<String>().parse().ok();
                    if chars.get(i) == Some(&' ') {
                        i += 1;
                    }
                    match word.as_str() {
                        "par" | "line" | "row" | "sect" | "page" => push(&mut out, skip, '\n'),
                        "tab" | "cell" => push(&mut out, skip, '\t'),
                        "u" => {
                            if let Some(n) = number {
                                let code = if n < 0 { n + 65536 } else { n };
                                if let Some(ch) = char::from_u32(code as u32) {
                                    push(&mut out, skip, ch);
                                }
                                fallback = 1;
                            }
                        }
                        w if SKIPPED.contains(&w) => skip = true,
                        _ => {}
                    }
                } else if next == '\'' {
                    let hex: String = chars.get(i + 1..i + 3).unwrap_or(&[]).iter().collect();
                    i += 3;
                    if fallback > 0 {
                        fallback -= 1;
                    } else if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                        let one = [byte];
                        let (text, _, _) = encoding_rs::WINDOWS_1252.decode(&one);
                        for ch in text.chars() {
                            push(&mut out, skip, ch);
                        }
                    }
                } else {
                    // \\ \{ \} are themselves; \~ is a space; others are dropped.
                    match next {
                        '\\' | '{' | '}' => push(&mut out, skip, next),
                        '~' => push(&mut out, skip, ' '),
                        '\n' | '\r' => push(&mut out, skip, '\n'),
                        _ => {}
                    }
                    i += 1;
                }
            }
            '\n' | '\r' => i += 1,
            _ => {
                if fallback > 0 {
                    fallback -= 1;
                } else {
                    push(&mut out, skip, c);
                }
                i += 1;
            }
        }
    }
    tidy(&out)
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
    // Windows writes a drive as `file:///C:/Users/...`.
    #[cfg(not(unix))]
    {
        let text =
            String::from_utf8(bytes).map_err(|_| "the file name could not be read".to_string())?;
        let b = text.as_bytes();
        let drive = b.len() >= 3 && b[1].is_ascii_alphabetic() && b[2] == b':';
        Ok(PathBuf::from(if drive { &text[1..] } else { &text[..] }))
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
            .contains("text files, PDFs"));
        assert_eq!(text_of("notes.md", b"# Hi\n").unwrap(), "# Hi\n");
    }

    fn zipped(parts: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut out = std::io::Cursor::new(Vec::new());
        let mut writer = zip::ZipWriter::new(&mut out);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in parts {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
        out.into_inner()
    }

    #[test]
    fn word_and_opendocument_files_are_read_as_their_words() {
        let docx = zipped(&[(
            "word/document.xml",
            br#"<?xml version="1.0"?><w:document xmlns:w="w"><w:body>
<w:p><w:r><w:t>Hello</w:t></w:r><w:r><w:tab/><w:t>A &amp; B &#233;</w:t></w:r></w:p>
<w:p><w:r><w:instrText>HYPERLINK "x"</w:instrText></w:r><w:r><w:t>World</w:t></w:r></w:p>
</w:body></w:document>"#,
        )]);
        assert_eq!(text_of("a.docx", &docx).unwrap(), "Hello\tA & B é\nWorld");
        let odt = zipped(&[(
            "content.xml",
            br#"<office:document-content xmlns:office="o" xmlns:text="t"><office:body><office:text>
<text:h>Title</text:h><text:p>One<text:s/>two</text:p></office:text></office:body></office:document-content>"#,
        )]);
        assert_eq!(text_of("b.odt", &odt).unwrap(), "Title\nOne two");
    }

    #[test]
    fn zips_that_are_not_documents_or_unpack_too_far_are_turned_away() {
        let archive = zipped(&[("photos/a.txt", b"hi")]);
        assert!(text_of("photos.zip", &archive)
            .unwrap_err()
            .contains("not photos.zip"));
        let bomb = vec![b' '; (MAX_UNPACKED_BYTES + 1024) as usize];
        let bomb = zipped(&[("word/document.xml", &bomb)]);
        assert!(bomb.len() < 1024 * 1024, "it packs small");
        assert!(text_of("bomb.docx", &bomb).unwrap_err().contains("too big"));
    }

    #[test]
    fn entities_from_a_doctype_are_never_expanded() {
        let docx = zipped(&[(
            "word/document.xml",
            br#"<?xml version="1.0"?><!DOCTYPE d [<!ENTITY xxe SYSTEM "file:///etc/passwd">]>
<w:document xmlns:w="w"><w:body><w:p><w:r><w:t>Hi &xxe;</w:t></w:r></w:p></w:body></w:document>"#,
        )]);
        assert_eq!(text_of("x.docx", &docx).unwrap(), "Hi");
    }

    #[test]
    fn rtf_is_read_without_its_formatting() {
        let rtf = br"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\colortbl;\red0\green0\blue0;}{\*\generator Word;}\f0 Caf\'e9 is \b bold\b0.\par Second line\tab x \u8364?}";
        assert_eq!(
            text_of("a.rtf", rtf).unwrap(),
            "Café is bold.\nSecond line\tx €"
        );
    }

    #[test]
    fn older_windows_text_is_converted_and_binaries_are_not() {
        assert_eq!(
            text_of("old.txt", b"Caf\xe9 costs \x80 5").unwrap(),
            "Café costs € 5"
        );
        assert_eq!(text_of("bom.txt", b"\xEF\xBB\xBFhi").unwrap(), "hi");
        let program: Vec<u8> = (0u8..32).cycle().take(400).collect();
        assert!(text_of("a.out", &program).is_err());
    }

    /// A `file://` address as file managers write it, `file:///C:/...` on
    /// Windows.
    fn file_uri(path: &std::path::Path) -> String {
        let text = path.display().to_string().replace('\\', "/");
        let slash = if text.starts_with('/') { "" } else { "/" };
        format!("file://{slash}{text}").replace(' ', "%20")
    }

    #[test]
    fn a_file_address_is_read_once_and_only_as_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("my notes.pdf");
        std::fs::write(&file, tiny_pdf()).unwrap();
        let uri = file_uri(&file);
        let (name, text) = read_uri(&format!("# comment\n{uri}\n")).unwrap();
        assert_eq!(name, "my notes.pdf");
        assert!(text.contains("Hello PDF"));
        let folder = file_uri(dir.path());
        assert!(read_uri(&folder).unwrap_err().contains("not a file"));
        assert!(read_uri("https://example.com/a.pdf").is_err());
        assert!(read_uri("file://server/share/a.pdf").is_err());
        assert!(read_uri("file:///tmp/a%00b").is_err());
    }
}
