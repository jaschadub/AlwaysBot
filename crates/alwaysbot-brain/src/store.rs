//! Downloads from the character store, only ever when the user asks.
//!
//! Everything comes from one place: the store's repository over HTTPS
//! (`alwaysbot_core::store::STORE_BASE`). Redirects are not followed, every
//! download has a size limit set before it starts, and files are checked
//! against the index by `alwaysbot_core::store` before anything is written.
//! The index itself is signed; cosign checks that where it is installed.
//!
//! The server now and then answers 503 for a moment, and a pack is many
//! small files, so a request is tried again after a short wait, only a few
//! run at once, and files that passed their checksum are kept in memory: a
//! second attempt asks only for what is still missing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use alwaysbot_core::store::{self, Entry, FileRef, Index, MAX_INDEX_BYTES};
use alwaysbot_core::update::store_cosign_args;
use futures_util::{StreamExt, TryStreamExt};
use tokio::sync::Semaphore;

use crate::update::{cosign, Cosign};

/// Points the store somewhere else, for trying a store locally. Only
/// HTTPS addresses, or plain HTTP on this computer, are taken.
pub const STORE_ENV: &str = "ALWAYSBOT_CHARACTER_STORE";

/// How long to wait before asking again when the store is busy.
const PAUSES: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(3),
];
/// The longest wait taken from the server's own `Retry-After`.
const MAX_PAUSE: Duration = Duration::from_secs(10);
/// How many downloads run at once.
const AT_ONCE: usize = 4;
/// Checked files are forgotten once they add up to more than this.
const MAX_KEPT_BYTES: usize = 32 * 1024 * 1024;

/// What went wrong with the store, so callers know what may help.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// It was busy or could not be reached; trying later may work.
    Away,
    /// It has no such file.
    Missing,
    /// A file is not the one the list describes: the store may have
    /// changed since the list was read.
    Mismatch,
    /// Anything else.
    Other,
}

/// Why the store could not do something, as one sentence for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    pub trouble: Trouble,
    message: String,
}

impl StoreError {
    fn new(trouble: Trouble, message: impl Into<String>) -> Self {
        Self {
            trouble,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StoreError {}

impl From<StoreError> for String {
    fn from(error: StoreError) -> Self {
        error.message
    }
}

/// One failed request, and whether asking again may help.
struct Failed {
    error: StoreError,
    again: bool,
    /// The wait the server asked for.
    wait: Option<Duration>,
}

impl Failed {
    fn for_good(trouble: Trouble, message: impl Into<String>) -> Self {
        Self {
            error: StoreError::new(trouble, message),
            again: false,
            wait: None,
        }
    }

    fn connection(error: &reqwest::Error) -> Self {
        let message = if error.is_timeout() {
            "The character store took too long to answer. Try again in a minute."
        } else {
            "The character store could not be reached. Check your internet connection and try again."
        };
        Self {
            error: StoreError::new(Trouble::Away, message),
            // A slow answer already had its minute.
            again: !error.is_timeout() || error.is_connect(),
            wait: None,
        }
    }
}

/// Talks to the character store. Clones share their connections and the
/// files already downloaded.
#[derive(Debug, Clone)]
pub struct StoreClient {
    base: String,
    http: reqwest::Client,
    pauses: [Duration; 3],
    slots: Arc<Semaphore>,
    /// Files that passed their checksum, by that checksum.
    kept: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
}

/// Whether `base` may serve a store: HTTPS anywhere, plain HTTP only on
/// this computer.
fn base_ok(base: &str) -> bool {
    let Ok(url) = url::Url::parse(base) else {
        return false;
    };
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && (url.scheme() == "https" || (url.scheme() == "http" && local))
}

fn cosign_installed() -> bool {
    alwaysbot_core::program::find("cosign").is_some()
}

impl StoreClient {
    /// The official store, or the one `ALWAYSBOT_CHARACTER_STORE` names.
    pub fn new() -> Result<Self, String> {
        match std::env::var(STORE_ENV) {
            Ok(base) if !base.trim().is_empty() => Self::at(base.trim()),
            _ => Self::at(store::STORE_BASE),
        }
    }

    /// A store at `base`, the address that holds `index.json`.
    pub fn at(base: &str) -> Result<Self, String> {
        let mut base = base.to_string();
        if !base.ends_with('/') {
            base.push('/');
        }
        if !base_ok(&base) {
            return Err(format!(
                "{base} cannot be a character store: use an https:// address"
            ));
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .user_agent(concat!("AlwaysBot/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| format!("could not start downloading: {error}"))?;
        Ok(Self {
            base,
            http,
            pauses: PAUSES,
            slots: Arc::new(Semaphore::new(AT_ONCE)),
            kept: Arc::default(),
        })
    }

    /// Where the store is.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Downloads `url`, asking again after a short wait when the store is
    /// busy or the connection fails.
    async fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, StoreError> {
        let mut pauses = self.pauses.iter();
        loop {
            let failed = match self.get_once(url, limit).await {
                Ok(body) => return Ok(body),
                Err(failed) => failed,
            };
            match pauses.next() {
                Some(pause) if failed.again => {
                    let wait = failed.wait.unwrap_or(*pause).clamp(*pause, MAX_PAUSE);
                    tokio::time::sleep(wait).await;
                }
                _ => return Err(failed.error),
            }
        }
    }

    async fn get_once(&self, url: &str, limit: u64) -> Result<Vec<u8>, Failed> {
        // Held for one request, not for the waits between them.
        let _slot = self.slots.acquire().await;
        let name = url.rsplit('/').next().unwrap_or(url);
        let too_large = || {
            Failed::for_good(
                Trouble::Other,
                format!("{name} from the character store is larger than expected."),
            )
        };
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|error| Failed::connection(&error))?;
        let status = response.status();
        if status.is_server_error() || status.as_u16() == 429 {
            let wait = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()?.trim().parse().ok())
                .map(Duration::from_secs);
            return Err(Failed {
                error: StoreError::new(
                    Trouble::Away,
                    format!(
                        "The character store is busy right now ({}). Try again in a minute.",
                        status.as_u16()
                    ),
                ),
                again: true,
                wait,
            });
        }
        if !status.is_success() {
            let trouble = if status.as_u16() == 404 {
                Trouble::Missing
            } else {
                Trouble::Other
            };
            return Err(Failed::for_good(
                trouble,
                format!(
                    "The character store did not hand over {name} ({}).",
                    status.as_u16()
                ),
            ));
        }
        if response
            .content_length()
            .is_some_and(|length| length > limit)
        {
            return Err(too_large());
        }
        let mut body = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| Failed::connection(&error))?;
            if (body.len() + chunk.len()) as u64 > limit {
                return Err(too_large());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    /// The store's list of packs, checked, with what `extras.json` adds
    /// when the store has it and it can be read. Where cosign is installed,
    /// the official store's list must carry the signature of the store's
    /// own workflow.
    pub async fn index(&self) -> Result<Index, StoreError> {
        let url = format!("{}{}", self.base, store::INDEX);
        let bytes = self.get(&url, MAX_INDEX_BYTES).await?;
        self.check_signature(store::INDEX, &bytes).await?;
        let mut index = Index::parse(&bytes)
            .map_err(|problems| StoreError::new(Trouble::Other, problems.to_string()))?;
        let extras = format!("{}{}", self.base, store::EXTRAS);
        // Some packs have files only `extras.json` lists. A store without
        // it is fine, but when it is there and cannot be had right now, a
        // pack added from this list would miss those files.
        let bytes = match self.get(&extras, MAX_INDEX_BYTES).await {
            Ok(bytes) => bytes,
            Err(error) if error.trouble == Trouble::Away => return Err(error),
            Err(_) => return Ok(index),
        };
        match self.check_signature(store::EXTRAS, &bytes).await {
            Ok(()) => index.apply_extras(&bytes),
            Err(error) if error.trouble == Trouble::Away => return Err(error),
            Err(why) => eprintln!("character store: {why}"),
        }
        Ok(index)
    }

    /// Checks the signature of one of the store's lists with cosign. Fine
    /// without a check for another store, or when cosign is not installed.
    /// What passed is not checked again while the program runs.
    async fn check_signature(&self, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        static PASSED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
        if self.base != store::STORE_BASE || !cosign_installed() {
            return Ok(());
        }
        let sum = store::sha256(bytes);
        if PASSED.lock().is_ok_and(|passed| passed.contains(&sum)) {
            return Ok(());
        }
        let bundle_url = format!("{}{name}.sigstore.json", self.base);
        let bundle = self.get(&bundle_url, MAX_INDEX_BYTES).await?;
        let folder = std::env::temp_dir().join(format!("alwaysbot-store-{}", uuid::Uuid::new_v4()));
        let (file, signed) = (folder.join(name), folder.join("bundle.json"));
        let written = alwaysbot_core::private::write(&file, bytes)
            .and_then(|()| alwaysbot_core::private::write(&signed, &bundle));
        let said = match written {
            Ok(()) => cosign(store_cosign_args(&file, &signed)).await,
            Err(error) => Cosign::Failed(error.to_string()),
        };
        let _ = std::fs::remove_dir_all(&folder);
        match said {
            Cosign::Verified => {
                if let Ok(mut passed) = PASSED.lock() {
                    passed.insert(sum);
                }
                Ok(())
            }
            Cosign::Missing => Ok(()),
            Cosign::Failed(why) => Err(StoreError::new(
                Trouble::Other,
                format!(
                    "the signature of the store's {name} did not check out; if the store just \
                 changed, try again in a few minutes ({why})"
                ),
            )),
        }
    }

    async fn file(&self, entry: &Entry, file: &FileRef) -> Result<Vec<u8>, StoreError> {
        if let Some(bytes) = self
            .kept
            .lock()
            .ok()
            .and_then(|kept| kept.get(&file.sha256).cloned())
        {
            return Ok(bytes);
        }
        let bytes = self.get(&entry.url(&self.base, file), file.bytes).await?;
        if store::sha256(&bytes) != file.sha256 {
            return Err(StoreError::new(
                Trouble::Mismatch,
                format!(
                    "{} from the character store does not match its checksum. If the store \
                     just changed, try again in a few minutes.",
                    file.name
                ),
            ));
        }
        if let Ok(mut kept) = self.kept.lock() {
            if kept.values().map(Vec::len).sum::<usize>() + bytes.len() > MAX_KEPT_BYTES {
                kept.clear();
            }
            kept.insert(file.sha256.clone(), bytes.clone());
        }
        Ok(bytes)
    }

    /// Downloads a pack's files, all of them or none. They still go through
    /// `alwaysbot_core::store::install`, which checks them again as a pack.
    pub async fn download(&self, entry: &Entry) -> Result<BTreeMap<String, Vec<u8>>, StoreError> {
        let wanted: Vec<_> = entry
            .files
            .iter()
            .map(|file| async move { Ok((file.name.clone(), self.file(entry, file).await?)) })
            .collect();
        futures_util::stream::iter(wanted)
            .buffer_unordered(AT_ONCE)
            .try_collect()
            .await
    }

    /// A pack's preview picture, if it has one.
    pub async fn preview(&self, entry: &Entry) -> Result<Option<Vec<u8>>, StoreError> {
        match &entry.preview {
            Some(preview) => self.file(entry, preview).await.map(Some),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::store::{FileRef, Index, INDEX_FORMAT};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const MANIFEST: &str = r##"format = 1
name = "Blob"
author = "Someone"
license = "CC0-1.0"
width = 40
height = 40

[face]
part = "body"
x = 4
y = 4
width = 32
height = 20

[[parts]]
name = "body"
role = "head"
x = 0
y = 0
width = 40
height = 40
fill = "#336699"
"##;

    fn index_for(manifest: &[u8]) -> Index {
        Index {
            format: INDEX_FORMAT,
            packs: vec![Entry {
                id: "blob".into(),
                name: "Blob".into(),
                description: String::new(),
                author: "Someone".into(),
                license: "CC0-1.0".into(),
                source: None,
                revision: "abc".into(),
                files: vec![FileRef {
                    name: "character.toml".into(),
                    bytes: manifest.len() as u64,
                    sha256: store::sha256(manifest),
                }],
                preview: None,
                added: None,
                popularity: 0,
                featured: None,
                more_files: Vec::new(),
                media_files: Vec::new(),
                habit_files: Vec::new(),
            }],
            skipped: Vec::new(),
        }
    }

    #[test]
    fn only_https_or_this_computer() {
        assert!(StoreClient::at("https://example.org/store/").is_ok());
        assert!(StoreClient::at("http://127.0.0.1:8000").is_ok());
        assert!(StoreClient::at("http://example.org/").is_err());
        assert!(StoreClient::at("file:///etc/").is_err());
        assert!(StoreClient::at("https://user:pw@example.org/").is_err());
    }

    #[tokio::test]
    async fn downloads_a_pack_that_matches() {
        let server = MockServer::start().await;
        let index = index_for(MANIFEST.as_bytes());
        Mock::given(method("GET"))
            .and(path("/index.json"))
            .respond_with(ResponseTemplate::new(200).set_body_string(index.to_json()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/packs/blob/character.toml"))
            .respond_with(ResponseTemplate::new(200).set_body_string(MANIFEST))
            .mount(&server)
            .await;
        let client = StoreClient::at(&server.uri()).expect("client");
        let index = client.index().await.expect("index");
        let entry = index.find("blob").expect("blob");
        let files = client.download(entry).await.expect("files");
        assert!(entry.verify(&files).is_ok());
    }

    #[tokio::test]
    async fn a_changed_file_is_refused() {
        let server = MockServer::start().await;
        let index = index_for(MANIFEST.as_bytes());
        let changed = MANIFEST.replace("Someone", "Sameone");
        Mock::given(method("GET"))
            .and(path("/packs/blob/character.toml"))
            .respond_with(ResponseTemplate::new(200).set_body_string(changed))
            .mount(&server)
            .await;
        let client = StoreClient::at(&server.uri()).expect("client");
        let error = client.download(&index.packs[0]).await.expect_err("changed");
        assert_eq!(error.trouble, Trouble::Mismatch, "{error}");
    }

    #[tokio::test]
    async fn oversized_and_redirected_downloads_are_refused() {
        let server = MockServer::start().await;
        let index = index_for(MANIFEST.as_bytes());
        Mock::given(method("GET"))
            .and(path("/packs/blob/character.toml"))
            .respond_with(ResponseTemplate::new(200).set_body_string(MANIFEST.repeat(3)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/index.json"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "https://elsewhere.example/"),
            )
            .mount(&server)
            .await;
        let client = StoreClient::at(&server.uri()).expect("client");
        let error = client.download(&index.packs[0]).await.expect_err("large");
        assert!(error.to_string().contains("larger"), "{error}");
        assert!(client.index().await.is_err());
    }

    /// A client that does not make the tests wait.
    fn quick(server: &MockServer) -> StoreClient {
        let mut client = StoreClient::at(&server.uri()).expect("client");
        client.pauses = [Duration::ZERO; 3];
        client
    }

    async fn serve(server: &MockServer, at: &str, answer: ResponseTemplate, times: Option<u64>) {
        let mock = Mock::given(method("GET"))
            .and(path(at))
            .respond_with(answer);
        match times {
            Some(times) => mock.up_to_n_times(times).mount(server).await,
            None => mock.mount(server).await,
        }
    }

    #[tokio::test]
    async fn a_busy_moment_is_waited_out() {
        let server = MockServer::start().await;
        let at = "/packs/blob/character.toml";
        serve(&server, at, ResponseTemplate::new(503), Some(2)).await;
        let good = ResponseTemplate::new(200).set_body_string(MANIFEST);
        serve(&server, at, good, None).await;
        let client = quick(&server);
        let entry = &index_for(MANIFEST.as_bytes()).packs[0];
        let files = client.download(entry).await.expect("files");
        assert!(entry.verify(&files).is_ok());
        assert_eq!(server.received_requests().await.expect("log").len(), 3);
        // Show, then Add: nothing is asked for twice.
        client.clone().download(entry).await.expect("kept");
        assert_eq!(server.received_requests().await.expect("log").len(), 3);
    }

    #[tokio::test]
    async fn a_store_that_stays_busy_says_so_plainly() {
        let server = MockServer::start().await;
        serve(&server, "/index.json", ResponseTemplate::new(503), None).await;
        let error = quick(&server).index().await.expect_err("busy");
        assert_eq!(error.trouble, Trouble::Away);
        assert_eq!(
            error.to_string(),
            "The character store is busy right now (503). Try again in a minute."
        );
        assert_eq!(server.received_requests().await.expect("log").len(), 4);
    }

    /// Without `extras.json` a pack would be added without its props and
    /// still look complete.
    #[tokio::test]
    async fn a_list_without_its_busy_extras_is_not_used() {
        let server = MockServer::start().await;
        let list = index_for(MANIFEST.as_bytes()).to_json();
        let good = ResponseTemplate::new(200).set_body_string(list);
        serve(&server, "/index.json", good, None).await;
        serve(&server, "/extras.json", ResponseTemplate::new(503), None).await;
        let error = quick(&server).index().await.expect_err("busy extras");
        assert_eq!(error.trouble, Trouble::Away);
    }
}
