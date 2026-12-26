//! Downloads from the character store, only ever when the user asks.
//!
//! Everything comes from one place: the store's repository over HTTPS
//! (`alwaysbot_core::store::STORE_BASE`). Redirects are not followed, every
//! download has a size limit set before it starts, and files are checked
//! against the index by `alwaysbot_core::store` before anything is written.
//! The index itself is signed; cosign checks that where it is installed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::time::Duration;

use alwaysbot_core::store::{self, Entry, FileRef, Index, MAX_INDEX_BYTES};
use alwaysbot_core::update::store_cosign_args;
use futures_util::StreamExt;

use crate::update::{cosign, Cosign};

/// Points the store somewhere else, for trying a store locally. Only
/// HTTPS addresses, or plain HTTP on this computer, are taken.
pub const STORE_ENV: &str = "ALWAYSBOT_CHARACTER_STORE";

/// Talks to the character store.
#[derive(Debug, Clone)]
pub struct StoreClient {
    base: String,
    http: reqwest::Client,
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
        Ok(Self { base, http })
    }

    /// Where the store is.
    pub fn base(&self) -> &str {
        &self.base
    }

    async fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, String> {
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|error| format!("could not reach the character store: {error}"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("the character store answered {status} for {url}"));
        }
        if response
            .content_length()
            .is_some_and(|length| length > limit)
        {
            return Err(format!("{url} is larger than expected"));
        }
        let mut body = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| format!("download of {url} broke off: {error}"))?;
            if (body.len() + chunk.len()) as u64 > limit {
                return Err(format!("{url} is larger than expected"));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    /// The store's list of packs, checked, with what `extras.json` adds
    /// when the store has it and it can be read. Where cosign is installed,
    /// the official store's list must carry the signature of the store's
    /// own workflow.
    pub async fn index(&self) -> Result<Index, String> {
        let url = format!("{}{}", self.base, store::INDEX);
        let bytes = self.get(&url, MAX_INDEX_BYTES).await?;
        self.check_signature(store::INDEX, &bytes).await?;
        let mut index = Index::parse(&bytes).map_err(|problems| problems.to_string())?;
        let extras = format!("{}{}", self.base, store::EXTRAS);
        if let Ok(bytes) = self.get(&extras, MAX_INDEX_BYTES).await {
            match self.check_signature(store::EXTRAS, &bytes).await {
                Ok(()) => index.apply_extras(&bytes),
                Err(why) => eprintln!("character store: {why}"),
            }
        }
        Ok(index)
    }

    /// Checks the signature of one of the store's lists with cosign. Fine
    /// without a check for another store, or when cosign is not installed.
    /// What passed is not checked again while the program runs.
    async fn check_signature(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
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
            Cosign::Failed(why) => Err(format!(
                "the signature of the store's {name} did not check out; if the store just \
                 changed, try again in a few minutes ({why})"
            )),
        }
    }

    async fn file(&self, entry: &Entry, file: &FileRef) -> Result<Vec<u8>, String> {
        let bytes = self.get(&entry.url(&self.base, file), file.bytes).await?;
        if store::sha256(&bytes) != file.sha256 {
            return Err(format!(
                "{} from the store does not match its checksum; nothing was added",
                file.name
            ));
        }
        Ok(bytes)
    }

    /// Downloads a pack's files. They still go through
    /// `alwaysbot_core::store::install`, which checks them again as a pack.
    pub async fn download(&self, entry: &Entry) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut files = BTreeMap::new();
        for file in &entry.files {
            files.insert(file.name.clone(), self.file(entry, file).await?);
        }
        Ok(files)
    }

    /// A pack's preview picture, if it has one.
    pub async fn preview(&self, entry: &Entry) -> Result<Option<Vec<u8>>, String> {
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
        assert!(error.contains("checksum"), "{error}");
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
        assert!(error.contains("larger"), "{error}");
        assert!(client.index().await.is_err());
    }
}
