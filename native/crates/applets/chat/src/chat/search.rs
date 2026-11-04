//! Searching every chat's messages (docs/native-chat.md, October 28, 2026,
//! "Search across chats"; T3 Code's thread search at `125b619`, behaviour
//! only). The index itself is `chat_store::search`: one per vault, on a
//! thread of its own, made the first time the chat list, the palette or a
//! link asks, and kept up to date by the vault's chat service once its hub
//! exists (`ChatService::set_search`).

use chat_store::ThreadStore;
use chat_store::search::SearchIndex;
use gpui_kit::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Default)]
struct Indexes(HashMap<PathBuf, SearchIndex>);

impl Global for Indexes {}

/// The vault's chat search index (made, and the store read, on first use).
pub fn index(vault: &Path, cx: &mut App) -> Option<SearchIndex> {
    if !cx.has_global::<Indexes>() {
        cx.set_global(Indexes::default());
    }
    if let Some(index) = cx.global::<Indexes>().0.get(vault) {
        return Some(index.clone());
    }
    // The store's key is the vault as the chat service names it.
    let name = vault.to_string_lossy().trim_end_matches('/').to_owned();
    let store = match ThreadStore::open(&super::store_root(), &name) {
        Ok(store) => Arc::new(store),
        Err(error) => {
            log::warn!("chat search: cannot open the chat store: {error}");
            return None;
        }
    };
    let index = SearchIndex::open(store);
    cx.global_mut::<Indexes>().0.insert(vault.to_owned(), index.clone());
    Some(index)
}
