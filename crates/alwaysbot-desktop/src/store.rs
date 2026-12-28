//! The character store in the settings window: list what the store has,
//! show one moving before adding it, add it, remove it. Every download
//! happens here in Rust, only after the user clicked, and the page only
//! ever gets checked data (pictures as data: addresses).

use alwaysbot_brain::store::{StoreClient, StoreError, Trouble};
use alwaysbot_core::character::{self, Spec};
use alwaysbot_core::store::{self, Entry, Index};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::settings::CharacterList;

/// One pack as the store's list in the settings window shows it.
#[derive(Debug, Clone, Serialize)]
pub struct StoreItem {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub license: String,
    pub size: String,
    /// The day it joined the store (YYYY-MM-DD), when the store says.
    pub added: Option<String>,
    /// Votes the store counted for it (0 when it has none or the store's
    /// list is older than votes).
    pub popularity: u64,
    /// The maintainers' hand-picked rank, 1 first.
    pub featured: Option<u32>,
    /// Its place in the "popular" order, 0 first, worked out here so the
    /// page and the command line sort alike.
    pub popular: usize,
    /// Whether the store has a preview picture for it; the page asks for
    /// each one with `store_picture` as it comes into view.
    pub has_picture: bool,
    /// "new", "added" or "update".
    pub state: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct StorePage {
    pub items: Vec<StoreItem>,
    /// Where people see the store in a browser and send in packs.
    pub page: &'static str,
    /// How many of the store's packs this AlwaysBot could not read and
    /// left out of the list.
    pub skipped: usize,
    /// The store could not be reached and this is its list from earlier.
    pub earlier: bool,
}

/// One client for as long as the program runs, so pictures and packs share
/// connections and what was downloaded for Show is there for Add.
fn client() -> Result<StoreClient, String> {
    static CLIENT: OnceLock<StoreClient> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = StoreClient::new()?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

/// The index from the last listing, so pictures asked for while the list
/// is open don't fetch it again each time.
static LAST_INDEX: Mutex<Option<(Instant, Index)>> = Mutex::new(None);
const INDEX_KEPT: Duration = Duration::from_secs(10 * 60);

fn remember(index: &Index) {
    if let Ok(mut last) = LAST_INDEX.lock() {
        *last = Some((Instant::now(), index.clone()));
    }
}

/// The list last read, if it is no older than `age`.
fn kept_index(age: Duration) -> Option<Index> {
    let last = LAST_INDEX.lock().ok()?;
    let (at, index) = last.as_ref()?;
    (at.elapsed() < age).then(|| index.clone())
}

async fn fresh_index(client: &StoreClient) -> Result<Index, StoreError> {
    let index = client.index().await?;
    remember(&index);
    Ok(index)
}

async fn recent_index(client: &StoreClient) -> Result<Index, StoreError> {
    match kept_index(INDEX_KEPT) {
        Some(index) => Ok(index),
        None => fresh_index(client).await,
    }
}

fn find(index: &Index, id: &str) -> Result<Entry, String> {
    index
        .find(id)
        .cloned()
        .ok_or_else(|| format!("The store has no character called \"{id}\" any more."))
}

/// A pack's entry and its files, going by the list already on screen. If
/// the store changed since, the list is read again, once.
async fn fetch(
    client: &StoreClient,
    id: &str,
) -> Result<(Entry, BTreeMap<String, Vec<u8>>), String> {
    let entry = find(&recent_index(client).await?, id)?;
    match client.download(&entry).await {
        Ok(files) => Ok((entry, files)),
        Err(error) if matches!(error.trouble, Trouble::Mismatch | Trouble::Missing) => {
            let entry = find(&fresh_index(client).await?, id)?;
            let files = client.download(&entry).await?;
            Ok((entry, files))
        }
        Err(error) => Err(error.into()),
    }
}

/// A PNG preview that passes the same picture check a pack's parts get.
fn picture(bytes: &[u8]) -> Option<String> {
    let mut problems = Vec::new();
    character::check_picture(store::PREVIEW, bytes, &mut problems);
    problems
        .is_empty()
        .then(|| format!("data:image/png;base64,{}", character::base64(bytes)))
}

/// Lists the store's packs, without their pictures (see `store_picture`).
#[tauri::command]
pub async fn store_list() -> Result<StorePage, String> {
    let (paths, _) = crate::load_config()?;
    let client = client()?;
    let (index, earlier) = match fresh_index(&client).await {
        Ok(index) => (index, false),
        Err(error) => match kept_index(Duration::MAX) {
            Some(index) if error.trouble == Trouble::Away => (index, true),
            _ => return Err(error.into()),
        },
    };
    let added = store::installed(&paths);
    for problem in &index.skipped {
        eprintln!("character store: left out of the list: {problem}");
    }
    Ok(StorePage {
        items: items(&index, &added),
        page: store::STORE_PAGE,
        skipped: index.skipped.len(),
        earlier,
    })
}

/// The list's items, in the store's order, each knowing its place in the
/// popular order.
fn items(index: &Index, added: &BTreeMap<String, String>) -> Vec<StoreItem> {
    let mut popular = index.packs.clone();
    store::sort(&mut popular, store::Order::Popular);
    let mut items = Vec::new();
    for entry in &index.packs {
        let state = match added.get(&entry.id) {
            Some(revision) if *revision == entry.revision => "added",
            Some(_) => "update",
            None => "new",
        };
        items.push(StoreItem {
            id: entry.id.clone(),
            name: entry.name.clone(),
            description: entry.description.clone(),
            author: entry.author.clone(),
            license: entry.license.clone(),
            size: format!("{} KB", entry.bytes().div_ceil(1024).max(1)),
            added: entry.added.clone(),
            popularity: entry.popularity,
            featured: entry.featured,
            popular: popular
                .iter()
                .position(|other| other.id == entry.id)
                .unwrap_or(usize::MAX),
            has_picture: entry.preview.is_some(),
            state,
        });
    }
    items
}

/// One pack's preview picture as a data: address, or nothing when it has
/// none or it does not pass the picture check.
#[tauri::command]
pub async fn store_picture(id: String) -> Result<Option<String>, String> {
    let client = client()?;
    let index = recent_index(&client).await?;
    let Some(entry) = index.find(&id) else {
        return Ok(None);
    };
    Ok(client
        .preview(entry)
        .await?
        .and_then(|bytes| picture(&bytes)))
}

/// Downloads and checks a pack without adding it, to show it moving in the
/// preview.
#[tauri::command]
pub async fn store_try(id: String) -> Result<Spec, String> {
    let client = client()?;
    let (entry, files) = fetch(&client, &id).await?;
    let pack = entry
        .verify(&files)
        .map_err(|problems| format!("{id} did not pass its checks: {problems}"))?;
    Ok(pack.spec())
}

/// Adds (or updates) a pack from the store and returns the picker's new
/// lists. It is not chosen; the user picks it in the list.
#[tauri::command]
pub async fn store_add(id: String) -> Result<CharacterList, String> {
    let (paths, config) = crate::load_config()?;
    let client = client()?;
    let (entry, files) = fetch(&client, &id).await?;
    store::install(&paths, &entry, &files).map_err(|error| error.to_string())?;
    Ok(CharacterList::gather(&paths, &config.bot.character))
}

/// Removes a pack that came from the store.
#[tauri::command]
pub fn store_remove(id: String) -> Result<CharacterList, String> {
    let (paths, config) = crate::load_config()?;
    store::remove(&paths, &id).map_err(|error| error.to_string())?;
    Ok(CharacterList::gather(&paths, &config.bot.character))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_png_previews_become_pictures() {
        let preview = include_bytes!("../../../characters/cat/preview.png");
        assert!(picture(preview).is_some());
        assert!(picture(b"\x89PNG\r\n\x1a\nshort").is_none());
        assert!(picture(b"<svg onload=alert(1)>").is_none());
    }

    #[test]
    fn each_item_knows_its_place_in_the_popular_order() {
        let text = r#"{"format": 1, "packs": [
            {"id": "ant", "name": "Ant", "author": "A", "license": "MIT", "revision": "1",
             "files": [{"name": "character.toml", "bytes": 1, "sha256": "SHA"}],
             "popularity": 2},
            {"id": "bee", "name": "Bee", "author": "B", "license": "MIT", "revision": "2",
             "files": [{"name": "character.toml", "bytes": 1, "sha256": "SHA"}],
             "popularity": 9},
            {"id": "cow", "name": "Cow", "author": "C", "license": "MIT", "revision": "3",
             "files": [{"name": "character.toml", "bytes": 1, "sha256": "SHA"}],
             "featured": 1},
            {"id": "dog", "name": "Dog", "author": "D", "license": "MIT", "revision": "4",
             "files": [{"name": "character.toml", "bytes": 1, "sha256": "SHA"}]}
        ]}"#
        .replace("SHA", &"0".repeat(64));
        let index = Index::parse(text.as_bytes()).expect("index");
        let added = [("dog".to_string(), "4".to_string())].into_iter().collect();
        let items = items(&index, &added);
        let places: Vec<_> = items
            .iter()
            .map(|item| (item.id.as_str(), item.popular))
            .collect();
        assert_eq!(places, [("ant", 2), ("bee", 1), ("cow", 0), ("dog", 3)]);
        assert_eq!(items[1].popularity, 9);
        assert_eq!(items[2].featured, Some(1));
        assert_eq!(items[3].state, "added");
    }
}
