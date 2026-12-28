//! The news card: headlines from the RSS and Atom feeds of the sites the
//! user names, newest first. What a site writes is shown as text only.

use chrono::DateTime;
use quick_xml::events::Event;
use url::Url;

use super::{short, Block, Button, Card, Line};
use crate::canvas::surface::Tone;

pub const MAX_SITES: usize = 8;
const MAX_HEADLINES: usize = 30;
/// Read from one feed.
const MAX_ENTRIES: usize = 60;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Headline {
    pub title: String,
    pub page: String,
    pub at: i64,
    pub site: String,
}

/// The address of a site from what the user typed: "lwn.net",
/// "https://lwn.net/headlines/rss". Only `https`.
pub fn site(text: &str) -> Option<String> {
    let text = text.trim().trim_end_matches([',', '.', '!', '?']);
    let text = text.strip_prefix("http://").unwrap_or(text);
    let whole = match text.starts_with("https://") {
        true => text.to_string(),
        false => format!("https://{text}"),
    };
    let url = Url::parse(&whole).ok()?;
    let host = url.host_str()?;
    let plain = url.username().is_empty()
        && url.password().is_none()
        && host.contains('.')
        && !host.ends_with('.')
        && whole.len() <= 500
        && !text.chars().any(|c| c.is_whitespace() || c.is_control());
    plain.then(|| url.to_string())
}

/// "lwn.net" of its address.
pub fn site_name(address: &str) -> String {
    Url::parse(address)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .map(|host| host.trim_start_matches("www.").to_string())
        .unwrap_or_else(|| address.to_string())
}

/// The headlines of a feed, or `None` when `text` is not one.
pub fn read(text: &str, address: &Url) -> Option<Vec<Headline>> {
    let mut reader = quick_xml::Reader::from_reader(text.as_bytes());
    let mut buf = Vec::new();
    let mut entries = Vec::new();
    let mut is_feed = false;
    let mut entry: Option<Headline> = None;
    // The tags open inside an entry; only its own children count.
    let mut inside: Vec<String> = Vec::new();
    let mut words = String::new();
    while let Ok(event) = reader.read_event_into(&mut buf) {
        match event {
            Event::Start(tag) => {
                let name = tag.local_name().into_inner().to_string();
                if let Some(entry) = entry.as_mut() {
                    if inside.is_empty() {
                        words.clear();
                        if name == "link" {
                            link(&tag, address, entry);
                        }
                    }
                    inside.push(name);
                } else if matches!(name.as_str(), "rss" | "feed" | "RDF") {
                    is_feed = true;
                } else if is_feed && matches!(name.as_str(), "item" | "entry") {
                    entry = Some(Headline::default());
                }
            }
            Event::Empty(tag) => {
                if let Some(entry) = entry.as_mut().filter(|_| inside.is_empty()) {
                    if tag.local_name().into_inner() == "link" {
                        link(&tag, address, entry);
                    }
                }
            }
            Event::Text(text) if !inside.is_empty() => words.push_str(&text),
            Event::CData(text) if !inside.is_empty() => words.push_str(&text),
            Event::GeneralRef(name) if !inside.is_empty() => {
                words.push('&');
                words.push_str(&name);
                words.push(';');
            }
            Event::End(_) => match (inside.pop(), entry.as_mut()) {
                (Some(name), Some(entry)) if inside.is_empty() => {
                    take(entry, &name, words.trim(), address);
                }
                (None, Some(_)) => {
                    let done = entry.take().unwrap_or_default();
                    if !done.title.is_empty() {
                        entries.push(done);
                    }
                    if entries.len() == MAX_ENTRIES {
                        break;
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    is_feed.then_some(entries)
}

fn link(tag: &quick_xml::events::BytesStart<'_>, address: &Url, entry: &mut Headline) {
    let of = |name: &str| attribute(tag, name);
    let about = of("rel").unwrap_or_else(|| "alternate".to_string());
    if let (true, Some(href)) = (about == "alternate", of("href")) {
        entry.page = page(&href, address);
    }
}

fn attribute(tag: &quick_xml::events::BytesStart<'_>, name: &str) -> Option<String> {
    let mut all = tag.attributes().filter_map(Result::ok);
    let found = all.find(|attribute| attribute.key.as_ref() == name)?;
    Some(plain(&found.value))
}

fn page(link: &str, address: &Url) -> String {
    address
        .join(link.trim())
        .ok()
        .filter(|url| matches!(url.scheme(), "https" | "http") && url.as_str().len() <= 2000)
        .map(|url| url.to_string())
        .unwrap_or_default()
}

fn take(entry: &mut Headline, name: &str, words: &str, address: &Url) {
    match name {
        "title" => entry.title = short(&plain(words), 200),
        "link" if !words.is_empty() => entry.page = page(&plain(words), address),
        "pubDate" | "published" | "date" | "updated" => {
            let at = DateTime::parse_from_rfc3339(words)
                .or_else(|_| DateTime::parse_from_rfc2822(words))
                .map_or(0, |at| at.timestamp());
            if entry.at == 0 || name != "updated" {
                entry.at = at;
            }
        }
        _ => {}
    }
}

/// Text without tags and with its characters written out, also when both
/// were packed twice.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|end| *end <= 10);
        let found = end.and_then(|end| {
            let name = &rest[1..end];
            let number = name
                .strip_prefix('#')
                .and_then(|n| match n.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => n.parse().ok(),
                });
            let ch = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "ndash" => Some('\u{2013}'),
                "mdash" => Some('\u{2014}'),
                "lsquo" => Some('\u{2018}'),
                "rsquo" => Some('\u{2019}'),
                "ldquo" => Some('\u{201c}'),
                "rdquo" => Some('\u{201d}'),
                "hellip" => Some('\u{2026}'),
                _ => number.and_then(char::from_u32),
            };
            Some((end, ch?))
        });
        match found {
            Some((end, ch)) => {
                out.push(ch);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    // "&amp;#8217;" is packed twice.
    if out != text && out.contains('&') && out.contains(';') {
        return plain(&out);
    }
    let mut shown = String::new();
    let mut rest = out.as_str();
    while let Some(at) = rest.find('<') {
        let tag = rest[at + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match rest[at..].find('>').filter(|_| tag) {
            Some(end) => {
                shown.push_str(&rest[..at]);
                rest = &rest[at + end + 1..];
            }
            None => {
                shown.push_str(&rest[..=at]);
                rest = &rest[at + 1..];
            }
        }
    }
    shown.push_str(rest);
    shown
}

/// The address of the feed a web page names in its head.
pub fn feed_of(html: &str, address: &Url) -> Option<Url> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("<link") {
        let start = from + at;
        let end = start + lower[start..].find('>')?;
        let (tag, small) = (&html[start..end], &lower[start..end]);
        from = end;
        if !small.contains("application/rss+xml") && !small.contains("application/atom+xml") {
            continue;
        }
        let href = small.find("href=")? + 5;
        let value = tag[href..].trim_start_matches(['"', '\'']);
        let value = value.split(['"', '\'', ' ', '>']).next()?;
        return address.join(&plain(value)).ok();
    }
    None
}

/// The card: `sites` with what each brought, or why it did not.
pub fn card(sites: Vec<(String, Result<Vec<Headline>, String>)>) -> Card {
    let mut blocks = Vec::new();
    let mut all: Vec<Headline> = Vec::new();
    let mut names = Vec::new();
    for (address, brought) in sites {
        let name = site_name(&address);
        let mut line = Line::new(format!("site:{address}"), name.clone());
        line.buttons = vec![Button::new(format!("drop:{address}"), "Remove")];
        match brought {
            Ok(headlines) => {
                line.detail = match headlines.len() {
                    1 => "1 headline".to_string(),
                    many => format!("{many} headlines"),
                };
                all.extend(headlines.into_iter().map(|h| Headline {
                    site: name.clone(),
                    ..h
                }));
            }
            Err(why) => {
                line.state = "not read".to_string();
                line.tone = Tone::Caution;
                line.detail = short(&why, 200);
            }
        }
        names.push(line);
    }
    all.sort_by_key(|headline| std::cmp::Reverse(headline.at));
    // Two feeds of one site bring the same.
    let mut seen = std::collections::BTreeSet::new();
    all.retain(|h| h.page.is_empty() || seen.insert(h.page.clone()));
    if names.is_empty() {
        blocks.push(Block::Note {
            text: "Add a site whose headlines you want, such as lwn.net.".to_string(),
        });
    }
    let many = names.len() > 1;
    for (at, headline) in all.into_iter().take(MAX_HEADLINES).enumerate() {
        let mut line = Line::new(format!("read:{at}"), headline.title);
        line.page = headline.page;
        line.at = headline.at;
        if many {
            line.detail = headline.site;
        }
        blocks.push(Block::Line(line));
    }
    if !names.is_empty() {
        blocks.push(Block::Heading {
            text: "Sites".to_string(),
        });
    }
    let full = names.len() >= MAX_SITES;
    blocks.extend(names.into_iter().map(Block::Line));
    if !full {
        blocks.push(Block::Entry {
            key: "add".to_string(),
            hint: "Add a site: example.com".to_string(),
            button: "Add".to_string(),
        });
    }
    Card::new(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> Url {
        Url::parse("https://news.example/feed").unwrap()
    }

    #[test]
    fn rss_and_atom_are_read() {
        let rss = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>The site</title>
            <link>https://news.example/</link>
            <item><title><![CDATA[Cats &amp; <b>dogs</b>]]></title><link>/a?x=1&amp;y=2</link>
              <pubDate>Mon, 28 Dec 2026 10:00:00 GMT</pubDate>
              <media:content xmlns:media="m"><media:title>Not this</media:title></media:content></item>
            <item><title>It&amp;#8217;s 3 &lt; 5</title><link>javascript:alert(1)</link></item>
            <item><description>No title</description></item></channel></rss>"#;
        let read_rss = read(rss, &home()).unwrap();
        assert_eq!(read_rss.len(), 2);
        assert_eq!(read_rss[0].title, "Cats & dogs");
        assert_eq!(read_rss[0].page, "https://news.example/a?x=1&y=2");
        assert_eq!(read_rss[0].at, 1_798_452_000);
        assert_eq!(read_rss[1].title, "It\u{2019}s 3 < 5");
        assert_eq!(read_rss[1].page, "");

        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>T</title><entry>
            <title type="html">Hello</title><link rel="edit" href="https://x.example/edit"/>
            <link rel="alternate" href="https://x.example/1"/>
            <published>2026-12-28T10:00:00Z</published><updated>2026-12-28T12:00:00Z</updated>
            </entry></feed>"#;
        let read_atom = read(atom, &home()).unwrap();
        assert_eq!(read_atom[0].page, "https://x.example/1");
        assert_eq!(read_atom[0].at, 1_798_452_000);
        assert_eq!(read("<html><body>Hi</body></html>", &home()), None);
    }

    #[test]
    fn a_page_names_its_feed() {
        let html = r#"<html><head><link rel="stylesheet" href="/a.css">
            <LINK rel="alternate" type="application/rss+xml" title="All" href="/rss.xml"></head>"#;
        let found = feed_of(html, &home()).unwrap();
        assert_eq!(found.as_str(), "https://news.example/rss.xml");
        assert_eq!(feed_of("<html>", &home()), None);
    }

    #[test]
    fn sites_are_read_from_words() {
        assert_eq!(site("lwn.net").as_deref(), Some("https://lwn.net/"));
        assert_eq!(
            site("http://a.example/rss").as_deref(),
            Some("https://a.example/rss")
        );
        assert_eq!(site_name("https://www.bbc.com/news"), "bbc.com");
        for bad in [
            "news",
            "a b.com",
            "https://me:pw@a.example/",
            "file:///etc",
            "",
        ] {
            assert_eq!(site(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_card_is_sorted_and_says_what_failed() {
        let headline = |title: &str, at: i64| Headline {
            title: title.to_string(),
            page: format!("https://a.example/{title}"),
            at,
            site: String::new(),
        };
        let card = card(vec![
            (
                "https://a.example/".to_string(),
                Ok(vec![
                    headline("old", 1),
                    headline("new", 9),
                    headline("new", 9),
                ]),
            ),
            ("https://b.example/".to_string(), Err("gone".to_string())),
        ]);
        assert_eq!(card.check(), Ok(()));
        assert_eq!(card.line("read:0").unwrap().title, "new");
        assert_eq!(card.line("read:1").unwrap().title, "old");
        assert_eq!(card.line("read:2"), None);
        assert_eq!(card.line("site:https://b.example/").unwrap().detail, "gone");
    }
}
