//! The character store in the settings window: list what the store has,
//! show one moving before adding it, add it, remove it. Every download
//! happens here in Rust, only after the user clicked, and the page only
//! ever gets checked data (pictures as data: addresses).

use alwaysbot_brain::store::StoreClient;
use alwaysbot_core::character::{self, Spec};
use alwaysbot_core::store::{self, Entry};
use serde::Serialize;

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
    /// The preview picture as a data: address, when the pack has one.
    pub picture: Option<String>,
    /// "new", "added" or "update".
    pub state: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct StorePage {
    pub items: Vec<StoreItem>,
    /// Where people see the store in a browser and send in packs.
    pub page: &'static str,
}

fn client() -> Result<StoreClient, String> {
    StoreClient::new()
}

async fn entry(client: &StoreClient, id: &str) -> Result<Entry, String> {
    let index = client.index().await?;
    index
        .find(id)
        .cloned()
        .ok_or_else(|| format!("the store has no character called \"{id}\" any more"))
}

/// A PNG preview that passes the same picture check a pack's parts get.
fn picture(bytes: &[u8]) -> Option<String> {
    let mut problems = Vec::new();
    character::check_picture(store::PREVIEW, bytes, &mut problems);
    problems
        .is_empty()
        .then(|| format!("data:image/png;base64,{}", character::base64(bytes)))
}

/// Lists the store's packs, with their pictures.
#[tauri::command]
pub async fn store_list() -> Result<StorePage, String> {
    let (paths, _) = crate::load_config()?;
    let client = client()?;
    let index = client.index().await?;
    let added = store::installed(&paths);
    let mut items = Vec::new();
    for entry in &index.packs {
        let picture = client
            .preview(entry)
            .await
            .ok()
            .flatten()
            .and_then(|bytes| picture(&bytes));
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
            picture,
            state,
        });
    }
    Ok(StorePage {
        items,
        page: store::STORE_PAGE,
    })
}

/// Downloads and checks a pack without adding it, to show it moving in the
/// preview.
#[tauri::command]
pub async fn store_try(id: String) -> Result<Spec, String> {
    let client = client()?;
    let entry = entry(&client, &id).await?;
    let files = client.download(&entry).await?;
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
    let entry = entry(&client, &id).await?;
    let files = client.download(&entry).await?;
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
}
