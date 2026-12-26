//! Talking to the browser over its debugging pipe (the DevTools protocol:
//! JSON messages, each ended by a zero byte): open one page, let its
//! scripts settle, read the text it shows. The only script run in the page
//! is `READ`, in a world of its own that the page cannot change.

use std::time::Duration;

use alwaysbot_core::browser::may_go_out;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::time::Instant;

/// How long a page may load before it is read as it stands.
const LOAD_SECONDS: u64 = 15;
/// A page counts as settled after this long without a new load.
const SETTLE: Duration = Duration::from_millis(500);
/// The largest message taken from the browser.
const MAX_MESSAGE: u64 = 16 * 1024 * 1024;

/// Reads what is on the page: hidden text is left out, as it is for a
/// person looking at it.
const READ: &str = r#"(() => {
  const text = document.body ? String(document.body.innerText) : "";
  const links = [];
  for (const a of document.querySelectorAll("a[href]")) {
    if (links.length >= 200) break;
    const label = String(a.innerText || "").trim().slice(0, 200);
    if (label && a.checkVisibility()) links.push([label, String(a.href).slice(0, 2000)]);
  }
  return JSON.stringify({
    title: String(document.title).slice(0, 300),
    kind: String(document.contentType),
    text: text.slice(0, 200000),
    cut: text.length > 200000,
    links,
  });
})()"#;

/// Takes away what sends data past `may_go_out`: web sockets (one that never
/// opens takes their place, so scripts that try carry on), and workers that
/// live outside the page.
const NO_SOCKETS: &str = r#"(() => {
  const never = class WebSocket extends EventTarget {
    constructor(url) {
      super();
      this.url = String(url);
      this.readyState = 3;
      setTimeout(() => {
        for (const type of ["error", "close"]) {
          const event = new Event(type);
          this["on" + type]?.(event);
          this.dispatchEvent(event);
        }
      });
    }
    send() {}
    close() {}
  };
  Object.assign(never, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 });
  if (self.WebSocket) self.WebSocket = never;
  for (const name of ["WebSocketStream", "WebTransport", "SharedWorker", "RTCPeerConnection"]) {
    delete self[name];
  }
  if (self.Navigator) delete Navigator.prototype.serviceWorker;
})()"#;

/// What a page showed.
#[derive(Debug, Default)]
pub struct Shown {
    /// Where the page ended up, after redirects.
    pub url: String,
    pub title: String,
    /// Its content type.
    pub kind: String,
    pub text: String,
    pub cut: bool,
    pub links: Vec<(String, String)>,
    /// The site's answer code, if one came.
    pub status: Option<u64>,
}

#[derive(Debug)]
pub enum Failed {
    /// The browser ended or never answered.
    Gone,
    /// The page could not be opened or read.
    Page(String),
}

impl From<std::io::Error> for Failed {
    fn from(_: std::io::Error) -> Self {
        Failed::Gone
    }
}

struct Browser {
    to: UnixStream,
    from: BufReader<UnixStream>,
    last: u64,
    /// The page's session and frame.
    session: String,
    frame: String,
    /// The page has loaded and its network has been quiet for a moment.
    quiet: bool,
    /// There is something to read.
    loaded: bool,
    status: Option<u64>,
}

/// Opens `url` in the browser at the other end of `to` and `from`.
pub async fn read_page(to: UnixStream, from: UnixStream, url: &url::Url) -> Result<Shown, Failed> {
    let mut browser = Browser {
        to,
        from: BufReader::new(from),
        last: 0,
        session: String::new(),
        frame: String::new(),
        quiet: false,
        loaded: false,
        status: None,
    };
    browser.prepare().await?;
    browser.open(url).await?;
    browser.read().await
}

impl Browser {
    /// Sends a command and returns its number. An empty `session` speaks to
    /// the browser itself.
    async fn send(&mut self, session: &str, method: &str, params: Value) -> Result<u64, Failed> {
        self.last += 1;
        let mut message = json!({"id": self.last, "method": method, "params": params});
        if !session.is_empty() {
            message["sessionId"] = json!(session);
        }
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        self.to.write_all(&bytes).await?;
        Ok(self.last)
    }

    async fn next(&mut self) -> Result<Value, Failed> {
        let mut bytes = Vec::new();
        (&mut self.from)
            .take(MAX_MESSAGE)
            .read_until(0, &mut bytes)
            .await?;
        if bytes.pop() != Some(0) {
            return Err(Failed::Gone);
        }
        serde_json::from_slice(&bytes).map_err(|_| Failed::Gone)
    }

    /// Sends a command and waits for its answer, seeing to whatever else
    /// happens in between.
    async fn call(&mut self, session: &str, method: &str, params: Value) -> Result<Value, Failed> {
        let id = self.send(session, method, params).await?;
        loop {
            let mut message = self.next().await?;
            if message["id"] == id {
                if let Some(error) = message.get("error") {
                    let why = error["message"].as_str().unwrap_or("no reason given");
                    return Err(Failed::Page(format!("the browser refused {method}: {why}")));
                }
                return Ok(message["result"].take());
            }
            self.happened(&message).await?;
        }
    }

    /// Sees to an event. Every held request gets an answer here, or the
    /// page would wait for ever.
    async fn happened(&mut self, event: &Value) -> Result<(), Failed> {
        let session = event["sessionId"].as_str().unwrap_or_default().to_string();
        let params = &event["params"];
        let ours = session == self.session && params["frameId"] == self.frame.as_str();
        match event["method"].as_str().unwrap_or_default() {
            "Fetch.requestPaused" => {
                let request = &params["request"];
                let fine = may_go_out(
                    request["method"].as_str().unwrap_or_default(),
                    request["url"].as_str().unwrap_or_default(),
                    params["resourceType"].as_str().unwrap_or_default(),
                );
                let id = &params["requestId"];
                if fine {
                    self.send(&session, "Fetch.continueRequest", json!({"requestId": id}))
                        .await?;
                } else {
                    let refuse = json!({"requestId": id, "errorReason": "BlockedByClient"});
                    self.send(&session, "Fetch.failRequest", refuse).await?;
                }
            }
            // The page itself, attached to in `prepare`.
            "Target.attachedToTarget" if self.session.is_empty() => {}
            "Target.detachedFromTarget" if params["sessionId"] == self.session.as_str() => {
                return Err(Failed::Page("the page closed itself".to_string()));
            }
            "Target.attachedToTarget" => {
                let child = params["sessionId"].as_str().unwrap_or_default().to_string();
                let target = &params["targetInfo"];
                if target["type"] == "page" {
                    // A window the page opened.
                    let close = json!({"targetId": target["targetId"]});
                    self.send("", "Target.closeTarget", close).await?;
                } else {
                    // A frame from another site, or a worker: the same
                    // rules before it does anything.
                    self.hold_requests(&child).await?;
                    self.send(&child, "Runtime.runIfWaitingForDebugger", json!({}))
                        .await?;
                }
            }
            "Page.javascriptDialogOpening" => {
                let no = json!({"accept": false});
                self.send(&session, "Page.handleJavaScriptDialog", no)
                    .await?;
            }
            "Page.lifecycleEvent" if ours => match params["name"].as_str().unwrap_or_default() {
                "init" => {
                    self.quiet = false;
                    self.loaded = false;
                }
                "DOMContentLoaded" | "load" => self.loaded = true,
                "networkIdle" => self.quiet = true,
                _ => {}
            },
            "Network.responseReceived" if ours && params["type"] == "Document" => {
                self.status = params["response"]["status"].as_u64();
            }
            "Inspector.targetCrashed" if session == self.session => {
                return Err(Failed::Page("the page crashed".to_string()));
            }
            _ => {}
        }
        Ok(())
    }

    /// Has every request of `session` held for `may_go_out`, and those of
    /// the frames and workers it starts. Answers are not waited for: what a
    /// kind of worker does not know it refuses.
    async fn hold_requests(&mut self, session: &str) -> Result<(), Failed> {
        let all = json!({"patterns": [{"urlPattern": "*"}]});
        self.send(session, "Fetch.enable", all).await?;
        self.send(session, "Network.enable", json!({})).await?;
        // The protocol cannot hold web sockets, so pages do without: a frame
        // gets the script before its own, a worker while it still waits.
        // Each refuses the command meant for the other.
        let script = json!({"source": NO_SOCKETS, "runImmediately": true});
        self.send(session, "Page.addScriptToEvaluateOnNewDocument", script)
            .await?;
        self.send(
            session,
            "Runtime.evaluate",
            json!({"expression": NO_SOCKETS}),
        )
        .await?;
        let children = json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true});
        self.send(session, "Target.setAutoAttach", children).await?;
        Ok(())
    }

    async fn prepare(&mut self) -> Result<(), Failed> {
        let deny = json!({"behavior": "deny"});
        self.call("", "Browser.setDownloadBehavior", deny).await?;
        let blank = json!({"url": "about:blank"});
        let target = self.call("", "Target.createTarget", blank).await?;
        let attach = json!({"targetId": target["targetId"], "flatten": true});
        let page = self.call("", "Target.attachToTarget", attach).await?;
        self.session = page["sessionId"].as_str().unwrap_or_default().to_string();
        let session = self.session.clone();
        self.call(&session, "Page.enable", json!({})).await?;
        let tree = self.call(&session, "Page.getFrameTree", json!({})).await?;
        self.frame = tree["frameTree"]["frame"]["id"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        self.hold_requests(&session).await?;
        // This one must hold; the ones sent just before it may fail only
        // where a browser does not know them.
        let all = json!({"patterns": [{"urlPattern": "*"}]});
        self.call(&session, "Fetch.enable", all).await?;
        let bypass = json!({"bypass": true});
        self.call(&session, "Network.setBypassServiceWorker", bypass)
            .await?;
        let on = json!({"enabled": true});
        self.call(&session, "Page.setLifecycleEventsEnabled", on)
            .await?;
        self.quiet = false;
        self.loaded = false;
        Ok(())
    }

    /// Goes to `url` and waits until the page has settled, or for
    /// [`LOAD_SECONDS`].
    async fn open(&mut self, url: &url::Url) -> Result<(), Failed> {
        let deadline = Instant::now() + Duration::from_secs(LOAD_SECONDS);
        let session = self.session.clone();
        let go = json!({"url": url.as_str()});
        let opened = tokio::time::timeout_at(deadline, self.call(&session, "Page.navigate", go))
            .await
            .map_err(|_| Failed::Page("the page took too long to answer".to_string()))??;
        if let Some(why) = opened["errorText"].as_str().filter(|why| !why.is_empty()) {
            return Err(Failed::Page(match why {
                "net::ERR_HTTP_RESPONSE_CODE_FAILURE" => match self.status {
                    Some(status) => format!("the page answered {status}"),
                    None => "the page answered with an error".to_string(),
                },
                "net::ERR_ABORTED" => {
                    "that link is a download, not a page; only web pages are read".to_string()
                }
                "net::ERR_TUNNEL_CONNECTION_FAILED" | "net::ERR_EMPTY_RESPONSE" => {
                    "the page could not be reached, or it leads to this computer or a private \
                     network"
                        .to_string()
                }
                why => format!("the page could not be opened ({why})"),
            }));
        }
        loop {
            let until = if self.quiet {
                deadline.min(Instant::now() + SETTLE)
            } else {
                deadline
            };
            match tokio::time::timeout_at(until, self.next()).await {
                Ok(event) => self.happened(&event?).await?,
                Err(_) if self.quiet || self.loaded => return Ok(()),
                Err(_) => {
                    return Err(Failed::Page("the page took too long to load".to_string()));
                }
            }
            // A page that never stops sending is read all the same.
            if Instant::now() >= deadline && self.loaded {
                return Ok(());
            }
        }
    }

    async fn read(&mut self) -> Result<Shown, Failed> {
        let session = self.session.clone();
        let world = json!({"frameId": self.frame, "worldName": "reader"});
        let world = self
            .call(&session, "Page.createIsolatedWorld", world)
            .await?;
        let read = json!({
            "expression": READ,
            "contextId": world["executionContextId"],
            "returnByValue": true,
            "timeout": 5000,
        });
        let answer = self.call(&session, "Runtime.evaluate", read).await?;
        let unreadable = || Failed::Page("the page could not be read".to_string());
        let page: Value = answer["result"]["value"]
            .as_str()
            .and_then(|text| serde_json::from_str(text).ok())
            .ok_or_else(unreadable)?;
        let tree = self.call(&session, "Page.getFrameTree", json!({})).await?;
        let text = |name: &str| page[name].as_str().unwrap_or_default().to_string();
        Ok(Shown {
            url: tree["frameTree"]["frame"]["url"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            title: text("title"),
            kind: text("kind"),
            text: text("text"),
            cut: page["cut"].as_bool().unwrap_or(false),
            links: page["links"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|link| {
                    Some((link[0].as_str()?.to_string(), link[1].as_str()?.to_string()))
                })
                .collect(),
            status: self.status,
        })
    }
}
