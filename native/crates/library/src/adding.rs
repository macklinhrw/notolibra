//! Turning added files into items (`addFound`, `linkVaultFiles` and
//! `mergeImport` in `LibraryView.tsx`): new items go into the folder being
//! viewed and are selected; a notice counts the ones that may already be in
//! the library (Eagle's duplicate rule: same size, dimensions and type).

use crate::controller::{LibraryController, ViewPatch};
use crate::files::AddedFile;
use crate::model::{LibraryData, LibraryItem, item_path, new_id};
use crate::query::Scope;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

fn duplicate_key(size: f64, w: Option<f64>, h: Option<f64>, ext: &str) -> String {
    let n = |v: Option<f64>| canvas_core::json::number(v.unwrap_or(0.));
    format!("{}:{}x{}:{ext}", canvas_core::json::number(size), n(w), n(h))
}

/// Adds found files as new items (with `url` for a downloaded address);
/// returns the new ids and the notice to show.
pub fn add_found(controller: &mut LibraryController, found: &[AddedFile], url: Option<&str>) -> (Vec<String>, String) {
    let known: HashSet<String> = controller
        .data
        .items
        .iter()
        .filter(|item| item.deleted.is_none())
        .map(|item| duplicate_key(item.size, item.w, item.h, &item.ext))
        .collect();
    let now = controller.now();
    let folder = match &controller.view.scope {
        Scope::Folder { id } => Some(id.clone()),
        _ => None,
    };
    let mut duplicates = 0;
    let mut fresh = Vec::new();
    for (i, file) in found.iter().enumerate() {
        if known.contains(&duplicate_key(file.size, file.w, file.h, &file.ext)) {
            duplicates += 1;
        }
        let mut item =
            LibraryItem::new(new_id("i"), format!("[[{}]]", file.path), file.name.clone(), file.ext.clone(), file.size, now + i as f64);
        if let (Some(w), Some(h)) = (file.w.filter(|w| *w != 0.), file.h.filter(|h| *h != 0.)) {
            item.w = Some(w);
            item.h = Some(h);
        }
        item.folders = folder.iter().cloned().collect();
        item.url = url.map(str::to_owned).filter(|u| !u.is_empty());
        fresh.push(item);
    }
    let ids: Vec<String> = fresh.iter().map(|item| item.id.clone()).collect();
    controller.add_items(fresh);
    controller.set_selection(ids.clone());
    let count = if ids.len() == 1 { "Added 1 item".to_owned() } else { format!("Added {} items", ids.len()) };
    let notice = if duplicates > 0 { format!("{count} · {duplicates} may already be in the library") } else { count };
    (ids, notice)
}

/// Vault files dragged in from Files that can be linked: not notes, not in
/// the library already.
pub fn linkable(controller: &LibraryController, paths: &[String]) -> Vec<String> {
    let known: HashSet<String> = controller.data.items.iter().map(|item| item_path(&item.src)).collect();
    paths.iter().filter(|path| !path.to_lowercase().ends_with(".md") && !known.contains(*path)).cloned().collect()
}

/// When linking finds nothing new.
pub const ALREADY_THERE: &str = "Those files are already in the library.";

/// `mergeImport`: adds an imported library (an Eagle import); ids that
/// already exist get fresh ones, and references to them follow.
pub fn merge_import(controller: &mut LibraryController, imported: &LibraryData) -> bool {
    let data = &controller.data;
    let existing: HashSet<String> = data
        .items
        .iter()
        .map(|i| i.id.clone())
        .chain(data.folders.iter().map(|f| f.id.clone()))
        .chain(data.smart_folders.iter().map(|f| f.id.clone()))
        .chain(data.tag_groups.iter().map(|g| g.id.clone()))
        .collect();
    let mut remap: HashMap<String, String> = HashMap::new();
    let fresh = |id: &str, remap: &mut HashMap<String, String>| -> String {
        if !existing.contains(id) {
            return id.to_owned();
        }
        let next = new_id("l");
        remap.insert(id.to_owned(), next.clone());
        next
    };
    let mut folders: Vec<_> =
        imported.folders.iter().map(|folder| crate::model::LibraryFolder { id: fresh(&folder.id, &mut remap), ..folder.clone() }).collect();
    for folder in &mut folders {
        if let Some(parent) = &folder.parent {
            folder.parent = Some(remap.get(parent).cloned().unwrap_or_else(|| parent.clone()));
        }
    }
    let items: Vec<Arc<LibraryItem>> = imported
        .items
        .iter()
        .map(|item| {
            let mut next = (**item).clone();
            next.id = fresh(&item.id, &mut remap);
            next.folders = item.folders.iter().map(|id| remap.get(id).cloned().unwrap_or_else(|| id.clone())).collect();
            Arc::new(next)
        })
        .collect();
    let smart: Vec<_> = imported
        .smart_folders
        .iter()
        .map(|folder| {
            let mut next = folder.clone();
            next.id = fresh(&folder.id, &mut remap);
            next.parent = folder.parent.as_ref().map(|p| remap.get(p).cloned().unwrap_or_else(|| p.clone()));
            next
        })
        .collect();
    let groups: Vec<_> =
        imported.tag_groups.iter().map(|group| crate::model::TagGroup { id: fresh(&group.id, &mut remap), ..group.clone() }).collect();
    let quick: Vec<_> = imported
        .quick_access
        .iter()
        .map(|entry| crate::model::Shortcut { id: remap.get(&entry.id).cloned().unwrap_or_else(|| entry.id.clone()), ..entry.clone() })
        .collect();
    let starred = imported.starred_tags.clone();
    controller.edit("Import Eagle library", move |data| {
        data.folders = Arc::new(data.folders.iter().cloned().chain(folders).collect());
        data.smart_folders = Arc::new(data.smart_folders.iter().cloned().chain(smart).collect());
        data.tag_groups = Arc::new(data.tag_groups.iter().cloned().chain(groups).collect());
        data.quick_access = Arc::new(data.quick_access.iter().cloned().chain(quick).collect());
        let mut tags: Vec<String> = data.starred_tags.to_vec();
        for tag in starred.iter() {
            if !tags.contains(tag) {
                tags.push(tag.clone());
            }
        }
        data.starred_tags = Arc::new(tags);
        data.items = Arc::new(data.items.iter().cloned().chain(items).collect());
    })
}

/// The import's notice.
pub fn import_notice(count: usize, name: &str, skipped: usize) -> String {
    let skipped = if skipped > 0 { format!(" ({skipped} skipped)") } else { String::new() };
    format!("Imported {count} items from {name}{skipped}")
}

/// Opening an item in the viewer.
pub fn open_viewer(controller: &mut LibraryController, id: Option<&str>) {
    let target = id.map(str::to_owned).or_else(|| controller.view.selection.first().cloned());
    if let Some(target) = target {
        controller.set_view(ViewPatch { viewer: Some(Some(target)), ..Default::default() });
    }
}

/// The notice after trashing (`trashSelection`).
pub fn trash_notice(count: usize) -> String {
    if count == 1 { "Moved 1 item to the trash".into() } else { format!("Moved {count} items to the trash") }
}
