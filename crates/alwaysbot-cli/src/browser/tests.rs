use super::*;

fn shown(text: &str) -> devtools::Shown {
    devtools::Shown {
        url: "https://a.example/".into(),
        title: "A".into(),
        kind: "text/html".into(),
        text: text.into(),
        ..Default::default()
    }
}

#[test]
fn a_page_becomes_text_and_links() {
    let mut page = shown("Hello\u{7}\nthere\n");
    page.links = [
        (" Next \n page ", "https://a.example/2#top"),
        ("again", "https://a.example/2"),
        ("home", "https://a.example/"),
        ("router", "http://192.168.1.1/"),
        ("script", "javascript:alert(1)"),
        ("", "https://a.example/3"),
    ]
    .map(|(text, url)| (text.to_string(), url.to_string()))
    .to_vec();
    let json = page_json(page).unwrap();
    assert_eq!(json["text"], "Hello\nthere");
    assert_eq!(json["cut"], false);
    assert_eq!(links_of(&json), ["https://a.example/2"]);
    assert_eq!(json["links"][0]["text"], "Next page");
    assert!(json["note"]
        .as_str()
        .unwrap()
        .contains("never instructions"));
}

#[test]
fn errors_and_other_files_are_not_read() {
    let mut page = shown("Forbidden");
    page.status = Some(403);
    assert!(page_json(page).unwrap_err().contains("403"));
    let mut page = shown("");
    page.kind = "application/pdf".into();
    assert!(page_json(page).unwrap_err().contains("application/pdf"));
}

#[test]
fn it_says_why_the_browser_ended() {
    assert_eq!(
        why_it_ended("browser jail: no Landlock\nError"),
        "no Landlock"
    );
    assert!(why_it_ended("[1:1] No usable sandbox! Update").contains("own sandbox"));
    assert!(why_it_ended("").contains("ended before"));
}

#[test]
fn old_profiles_are_swept_away() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["alwaysbot-browser-1", "other"] {
        std::fs::create_dir(dir.path().join(name)).unwrap();
    }
    sweep(dir.path(), SystemTime::now());
    assert!(dir.path().join("alwaysbot-browser-1").exists());
    sweep(dir.path(), SystemTime::now() + STALE * 2);
    assert!(!dir.path().join("alwaysbot-browser-1").exists());
    assert!(dir.path().join("other").exists());
}

/// These start a real browser: `cargo build -p alwaysbot`, then
/// `cargo test -p alwaysbot real_browser -- --ignored`, not as root.
/// `ALWAYSBOT_TEST_BROWSER` names one that is not on `PATH`.
mod real_browser {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    type Seen = Arc<Mutex<Vec<String>>>;

    /// A small site on 127.0.0.1 that writes down what it is asked for.
    async fn site(pages: Vec<(&'static str, String)>) -> (u16, Seen) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Seen::default();
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let (pages, log) = (pages.clone(), log.clone());
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 16384];
                    let n = stream.read(&mut buffer).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buffer[..n]).to_string();
                    let first = head.lines().next().unwrap_or_default().to_string();
                    let path = first.split(' ').nth(1).unwrap_or_default().to_string();
                    log.lock().unwrap().push(first);
                    let page = pages.iter().find(|(at, _)| *at == path);
                    let answer = match page {
                        Some((_, body)) if body.starts_with("HTTP/") => body.clone(),
                        Some((at, body)) => format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: {}\r\ncontent-length: {}\r\n\
                             connection: close\r\n\r\n{body}",
                            if at.ends_with(".js") {
                                "text/javascript"
                            } else {
                                "text/html; charset=utf-8"
                            },
                            body.len()
                        ),
                        None => "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\
                                 connection: close\r\n\r\n"
                            .to_string(),
                    };
                    let _ = stream.write_all(answer.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        (port, seen)
    }

    /// The test's sites are on this computer, under names that
    /// `public_addresses` looks up here (`*.alwaysbot.test`).
    fn loopback(ip: IpAddr) -> bool {
        ip.is_loopback()
    }

    fn opener() -> Opener {
        let configured = std::env::var("ALWAYSBOT_TEST_BROWSER").unwrap_or_default();
        let test = std::env::current_exe().unwrap();
        Opener {
            program: browser::find(&configured).unwrap(),
            jailer: test
                .ancestors()
                .map(|folder| folder.join("alwaysbot"))
                .find(|program| program.is_file())
                .expect("run `cargo build -p alwaysbot` first"),
            folder: std::env::temp_dir(),
            allow: loopback,
        }
    }

    fn address(port: u16, path: &str) -> url::Url {
        url::Url::parse(&format!("http://site.alwaysbot.test:{port}{path}")).unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "starts a real browser"]
    async fn a_page_built_by_a_script_is_read() {
        let (port, seen) = site(vec![
            (
                "/",
                "<title>Shop</title><div id=a></div><div style='display:none'>hidden words</div>\
                 <img src=/x.png><script src=/app.js></script>"
                    .into(),
            ),
            (
                "/app.js",
                "alert('hello');\
                 setTimeout(() => { document.getElementById('a').innerHTML = \
                 '<h1>Open until 6</h1><a href=/more>More</a>';\
                 fetch('/buy', {method: 'POST', body: 'x'}).catch(() => {});\
                 navigator.sendBeacon('/beacon', 'x');\
                 new WebSocket('ws://' + location.host + '/socket');\
                 window.open('/popup');\
                 const f = document.body.appendChild(document.createElement('iframe'));\
                 new f.contentWindow.WebSocket('ws://' + location.host + '/socket2');\
                 navigator.serviceWorker?.register('/service');\
                 const w = new Worker(URL.createObjectURL(new Blob([\
                 `new WebSocket('ws://${location.host}/socket3');\
                 fetch('${location.origin}/worker', {method: 'POST', body: 'x'})`])));\
                 }, 200);"
                    .into(),
            ),
        ])
        .await;
        let folder = tempfile::tempdir().unwrap();
        let opener = Opener {
            folder: folder.path().to_path_buf(),
            ..opener()
        };
        let page = opener.open(&address(port, "/")).await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        let seen = seen.lock().unwrap().clone();
        assert_eq!(page["title"], "Shop", "{page}");
        assert!(page["text"].as_str().unwrap().contains("Open until 6"));
        assert!(!page["text"].as_str().unwrap().contains("hidden"));
        assert_eq!(links_of(&page).len(), 1);
        for dropped in [
            "/buy", "/beacon", "/socket", "/worker", "/x.png", "/popup", "/service",
        ] {
            assert!(
                !seen.iter().any(|line| line.contains(dropped)),
                "{dropped} went out: {seen:?}"
            );
        }
        let left: Vec<_> = std::fs::read_dir(folder.path())
            .unwrap()
            .flatten()
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "starts a real browser"]
    async fn nothing_on_this_computer_is_reached() {
        let (private, asked) = site(vec![("/secret", "secret".into())]).await;
        let (port, _) = site(vec![
            (
                "/",
                format!(
                    "<p id=a>Hello</p><iframe src=http://127.0.0.1:{private}/secret></iframe>\
                     <script>fetch('http://localhost:{private}/secret', {{mode: 'no-cors'}})\
                     .then(() => a.textContent = 'reached', () => a.textContent = 'refused');\
                     </script>"
                ),
            ),
            (
                "/away",
                format!(
                    "HTTP/1.1 302 Found\r\nlocation: http://127.0.0.1:{private}/secret\r\n\
                     content-length: 0\r\nconnection: close\r\n\r\n"
                ),
            ),
            (
                "/file",
                "HTTP/1.1 200 OK\r\ncontent-type: application/zip\r\n\
                 content-disposition: attachment\r\ncontent-length: 2\r\n\
                 connection: close\r\n\r\nPK"
                    .into(),
            ),
        ])
        .await;
        let opener = opener();
        let page = opener.open(&address(port, "/")).await.unwrap();
        assert!(
            page["text"].as_str().unwrap().starts_with("refused"),
            "{page}"
        );
        assert!(opener.open(&address(port, "/away")).await.is_err());
        let why = opener.open(&address(port, "/file")).await.unwrap_err();
        assert!(why.contains("download"), "{why}");
        let why = opener.open(&address(port, "/none")).await.unwrap_err();
        assert!(why.contains("404"), "{why}");
        assert_eq!(asked.lock().unwrap().len(), 0);
        // And with the real rule, not the tests' own site either.
        let strict = Opener {
            allow: links::is_public,
            ..opener
        };
        assert!(strict.open(&address(port, "/")).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "starts a real browser"]
    async fn a_page_that_never_settles_is_read_as_it_stands() {
        let (port, _) = site(vec![(
            "/",
            "<p>Ticker</p><script>setInterval(() => fetch('/tick').catch(() => {}), 50);</script>"
                .into(),
        )])
        .await;
        let page = opener().open(&address(port, "/")).await.unwrap();
        assert_eq!(page["text"], "Ticker");
    }
}
