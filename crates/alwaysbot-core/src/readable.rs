//! Turns a web page into its readable text: the title and the words of the
//! page, without scripts, styles, menus, forms or markup. When the page
//! marks its main part (`<main>` or `<article>`), only that is kept.
//!
//! This is deliberately simple: no layout, no JavaScript. A page that only
//! fills itself in with JavaScript reads as nearly empty.

/// A page reduced to text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    pub title: String,
    pub text: String,
    /// The text was longer than asked for and was cut.
    pub cut: bool,
}

/// Elements whose content is never text for a reader.
const SKIPPED: [&str; 14] = [
    "script", "style", "noscript", "template", "svg", "iframe", "object", "nav", "footer", "aside",
    "form", "button", "select", "head",
];

/// Elements that start a new line.
const BLOCKS: [&str; 26] = [
    "p",
    "div",
    "br",
    "li",
    "ul",
    "ol",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "tr",
    "table",
    "section",
    "article",
    "main",
    "header",
    "pre",
    "blockquote",
    "dd",
    "dt",
    "dl",
    "hr",
    "figcaption",
    "summary",
];

/// The readable text of `html`, at most `max_chars` characters of it.
pub fn html_to_text(html: &str, max_chars: usize) -> Page {
    let mut title = String::new();
    let mut whole = String::new();
    let mut main = String::new();
    // Depth inside skipped elements, and inside <main>/<article>.
    let mut skipping: Vec<String> = Vec::new();
    let mut main_depth = 0usize;
    let mut main_seen = false;
    let mut in_title = false;

    let mut rest = html;
    while !rest.is_empty() {
        let Some(open) = rest.find('<') else {
            push_text(
                rest, &mut whole, &mut main, &skipping, main_depth, in_title, &mut title,
            );
            break;
        };
        let (text, after) = rest.split_at(open);
        push_text(
            text, &mut whole, &mut main, &skipping, main_depth, in_title, &mut title,
        );
        if let Some(comment) = after.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let Some(close) = after.find('>') else {
            break;
        };
        let tag = &after[1..close];
        rest = &after[close + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        let self_closing = tag.ends_with('/');

        if name == "title" && skipping.iter().all(|s| s == "head") {
            in_title = !closing;
            continue;
        }
        if SKIPPED.contains(&name.as_str()) && !self_closing {
            if closing {
                if let Some(at) = skipping.iter().rposition(|s| *s == name) {
                    skipping.truncate(at);
                }
            } else {
                skipping.push(name.clone());
            }
            // Raw text elements: skip straight to their end tag, since
            // their content may hold `<` that is not markup.
            if !closing && matches!(name.as_str(), "script" | "style" | "template") {
                let end = format!("</{name}");
                match find_ignoring_case(rest, &end) {
                    Some(at) => {
                        rest = &rest[at..];
                    }
                    None => rest = "",
                }
            }
            continue;
        }
        if matches!(name.as_str(), "main" | "article") {
            if closing {
                main_depth = main_depth.saturating_sub(1);
            } else if !self_closing {
                main_depth += 1;
                main_seen = true;
            }
        }
        if BLOCKS.contains(&name.as_str()) && skipping.is_empty() {
            whole.push('\n');
            if main_depth > 0 || (closing && matches!(name.as_str(), "main" | "article")) {
                main.push('\n');
            }
            if name == "li" && !closing {
                whole.push_str("- ");
                if main_depth > 0 {
                    main.push_str("- ");
                }
            }
        }
    }

    let main = tidy(&main);
    let text = if main_seen && main.chars().count() >= 200 {
        main
    } else {
        tidy(&whole)
    };
    let (text, cut) = cut_to(&text, max_chars);
    Page {
        title: tidy(&title).replace('\n', " "),
        text,
        cut,
    }
}

fn push_text(
    text: &str,
    whole: &mut String,
    main: &mut String,
    skipping: &[String],
    main_depth: usize,
    in_title: bool,
    title: &mut String,
) {
    if text.is_empty() {
        return;
    }
    let decoded = decode_entities(text);
    if in_title {
        title.push_str(&decoded);
        return;
    }
    if !skipping.is_empty() {
        return;
    }
    whole.push_str(&decoded);
    if main_depth > 0 {
        main.push_str(&decoded);
    }
}

fn find_ignoring_case(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .to_ascii_lowercase()
        .find(&needle.to_ascii_lowercase())
}

/// Spaces collapsed within lines, empty lines dropped.
fn tidy(text: &str) -> String {
    text.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty() && line != "-")
        .collect::<Vec<_>>()
        .join("\n")
}

/// Plain text cut to `max_chars` characters at a word where possible.
pub fn cut_to(text: &str, max_chars: usize) -> (String, bool) {
    if text.chars().count() <= max_chars {
        return (text.to_string(), false);
    }
    let cut: String = text.chars().take(max_chars).collect();
    let at = cut
        .rfind(char::is_whitespace)
        .filter(|at| *at > max_chars / 2);
    (at.map_or(cut.clone(), |at| cut[..at].to_string()), true)
}

/// The common character references, numeric ones included.
pub fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let end = after.find(';').filter(|end| *end <= 10);
        let decoded = end.and_then(|end| entity(&after[..end]));
        match (end, decoded) {
            (Some(end), Some(c)) => {
                out.push(c);
                rest = &after[end + 1..];
            }
            _ => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        // Control characters stay out of the text.
        return char::from_u32(code).filter(|c| !c.is_control() || *c == '\n' || *c == '\t');
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '\u{2013}',
        "mdash" => '\u{2014}',
        "hellip" => '\u{2026}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "deg" => '\u{b0}',
        "euro" => '\u{20ac}',
        "pound" => '\u{a3}',
        "times" => '\u{d7}',
        "middot" => '\u{b7}',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_words_and_drops_the_rest() {
        let html = r#"<!DOCTYPE html><html><head><title>The &amp; Page</title>
            <style>p { color: red }</style><script>if (a < b) { alert("<p>no</p>") }</script>
            </head><body><nav><a href="/">Home</a> | <a>Menu</a></nav>
            <h1>Big   news</h1><p>First line&nbsp;here.<br>Second &#8212; line &#x27;quoted&#x27;.</p>
            <!-- a comment <p>hidden</p> -->
            <ul><li>one</li><li>two</li></ul>
            <form><input name=q><button>Go</button></form>
            <footer>Copyright</footer></body></html>"#;
        let page = html_to_text(html, 10_000);
        assert_eq!(page.title, "The & Page");
        assert_eq!(
            page.text,
            "Big news\nFirst line here.\nSecond \u{2014} line 'quoted'.\n- one\n- two"
        );
        assert!(!page.cut);
        for gone in [
            "alert",
            "color",
            "Home",
            "Menu",
            "hidden",
            "Go",
            "Copyright",
        ] {
            assert!(!page.text.contains(gone), "{gone}");
        }
    }

    #[test]
    fn prefers_the_main_part_when_marked() {
        let words = "word ".repeat(60);
        let html = format!(
            "<body><div>Sign up for our newsletter</div><main><p>{words}</p></main>\
             <div>Related links</div></body>"
        );
        let page = html_to_text(&html, 10_000);
        assert!(page.text.starts_with("word word"));
        assert!(!page.text.contains("newsletter"));
        assert!(!page.text.contains("Related"));
        // A tiny <main> is not trusted to be the whole story.
        let page = html_to_text("<div>Intro text</div><main>Hi</main>", 10_000);
        assert_eq!(page.text, "Intro text\nHi");
    }

    #[test]
    fn cuts_long_pages_at_a_word() {
        let page = html_to_text(&"<p>alpha beta gamma delta</p>".repeat(100), 30);
        assert!(page.cut);
        assert!(page.text.chars().count() <= 30);
        assert!(!page.text.ends_with(' '));
        assert_eq!(cut_to("short", 30), ("short".to_string(), false));
    }

    #[test]
    fn odd_markup_does_not_break_it() {
        assert_eq!(html_to_text("a < b and c > d", 100).text, "a d");
        assert_eq!(html_to_text("<p>unclosed <b", 100).text, "unclosed");
        assert_eq!(html_to_text("<script>never ends", 100).text, "");
        assert_eq!(
            decode_entities("R&D &unknown; &#0; &#x1F600;"),
            "R&D &unknown; &#0; \u{1F600}"
        );
        assert_eq!(
            html_to_text("<P>Upper</P><SCRIPT>x</SCRIPT>ok", 100).text,
            "Upper\nok"
        );
    }
}
