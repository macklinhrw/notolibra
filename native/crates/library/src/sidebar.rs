//! The sidebar's content (`Sidebar` in `LibraryView.tsx`): views with counts,
//! quick access, smart folders and the folder tree in their fractional order,
//! tags by group with starred tags first, and the filter box; plus the names
//! the toolbar shows for a scope.

use crate::model::{LibraryData, LibraryFolder, SmartFolder};
use crate::query::Scope;
use std::collections::HashSet;

/// `scopeName(scope, data)`: the toolbar's title.
pub fn scope_name(scope: &Scope, data: &LibraryData) -> String {
    match scope {
        Scope::All => "All".into(),
        Scope::Uncategorized => "Uncategorized".into(),
        Scope::Untagged => "Untagged".into(),
        Scope::Recent => "Recently added".into(),
        Scope::Random => "Random".into(),
        Scope::Trash => "Trash".into(),
        Scope::Folder { id } => data.folder(id).map_or_else(|| "Folder".into(), |f| f.name.clone()),
        Scope::Smart { id } => data.smart_folders.iter().find(|f| f.id == *id).map_or_else(|| "Smart folder".into(), |f| f.name.clone()),
        Scope::Tag { tag } => format!("#{tag}"),
    }
}

/// The fixed views with their shortcuts (⌘1–⌘6), in order.
pub const VIEWS: [(&str, &str); 6] =
    [("All", "⌘1"), ("Uncategorized", "⌘2"), ("Untagged", "⌘3"), ("Recently added", "⌘4"), ("Random", "⌘5"), ("Trash", "⌘6")];

/// `matchesTree`: a folder matches the filter box when its name or a
/// subfolder's does.
pub fn matches_tree(data: &LibraryData, folder: &LibraryFolder, filter: &str) -> bool {
    matches_tree_at(data, folder, &filter.to_lowercase(), 0)
}

fn matches_tree_at(data: &LibraryData, folder: &LibraryFolder, filter: &str, depth: usize) -> bool {
    folder.name.to_lowercase().contains(filter)
        || (depth < 64
            && data
                .folders
                .iter()
                .any(|child| child.parent.as_deref() == Some(folder.id.as_str()) && matches_tree_at(data, child, filter, depth + 1)))
}

/// A row of the folder tree.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderRow<'a> {
    pub folder: &'a LibraryFolder,
    pub depth: usize,
    pub has_children: bool,
    pub open: bool,
}

/// The folder tree as rows: siblings in their order, children under open
/// folders (every folder opens while the filter box has text), only folders
/// matching the filter, at most 17 levels (`tree`).
pub fn folder_rows<'a>(data: &'a LibraryData, collapsed: &HashSet<String>, filter: &str) -> Vec<FolderRow<'a>> {
    let mut rows = Vec::new();
    folder_rows_at(data, collapsed, filter, None, 0, &mut rows);
    rows
}

fn sorted_children<'a>(data: &'a LibraryData, parent: Option<&str>) -> Vec<&'a LibraryFolder> {
    let mut children: Vec<&LibraryFolder> = data.folders.iter().filter(|f| f.parent.as_deref() == parent).collect();
    children.sort_by(|a, b| crate::js::compare_utf16(&a.order, &b.order));
    children
}

fn folder_rows_at<'a>(
    data: &'a LibraryData,
    collapsed: &HashSet<String>,
    filter: &str,
    parent: Option<&str>,
    depth: usize,
    rows: &mut Vec<FolderRow<'a>>,
) {
    for folder in sorted_children(data, parent) {
        if !filter.is_empty() && !matches_tree(data, folder, filter) {
            continue;
        }
        let has_children = data.folders.iter().any(|child| child.parent.as_deref() == Some(folder.id.as_str()));
        let open = !collapsed.contains(&folder.id) || !filter.is_empty();
        rows.push(FolderRow { folder, depth, has_children, open });
        if open && depth < 16 {
            folder_rows_at(data, collapsed, filter, Some(&folder.id), depth + 1, rows);
        }
    }
}

/// Smart folders as rows (`smartTree`): nine levels, in order, with depth.
pub fn smart_rows(data: &LibraryData) -> Vec<(&SmartFolder, usize)> {
    let mut rows = Vec::new();
    smart_rows_at(data, None, 0, &mut rows);
    rows
}

fn smart_rows_at<'a>(data: &'a LibraryData, parent: Option<&str>, depth: usize, rows: &mut Vec<(&'a SmartFolder, usize)>) {
    let mut children: Vec<&SmartFolder> = data.smart_folders.iter().filter(|f| f.parent.as_deref() == parent).collect();
    children.sort_by(|a, b| crate::js::compare_utf16(&a.order, &b.order));
    for folder in children {
        rows.push((folder, depth));
        if depth < 8 {
            smart_rows_at(data, Some(&folder.id), depth + 1, rows);
        }
    }
}

/// `folderPicker`: every folder, depth-first in order, at most nine levels
/// deep (the "Add to folder" menu).
pub fn folder_picker(data: &LibraryData) -> Vec<(&LibraryFolder, usize)> {
    let mut rows = Vec::new();
    picker_at(data, None, 0, &mut rows);
    rows
}

fn picker_at<'a>(data: &'a LibraryData, parent: Option<&str>, depth: usize, rows: &mut Vec<(&'a LibraryFolder, usize)>) {
    for folder in sorted_children(data, parent) {
        rows.push((folder, depth));
        if depth < 8 {
            picker_at(data, Some(&folder.id), depth + 1, rows);
        }
    }
}

/// A tag group with its tags that pass the filter.
pub type TagSection<'a> = (&'a crate::model::TagGroup, Vec<&'a (String, usize)>);

/// The tags section: each tag group with its tags that pass the filter (in
/// the tags' order), then the tags in no group. `tags` is the controller's
/// [`crate::LibraryController::tags`] (starred first).
pub fn tag_sections<'a>(
    data: &'a LibraryData,
    tags: &'a [(String, usize)],
    filter: &str,
) -> (Vec<TagSection<'a>>, Vec<&'a (String, usize)>) {
    let filter = filter.to_lowercase();
    let shown: Vec<&(String, usize)> = tags.iter().filter(|(tag, _)| filter.is_empty() || tag.to_lowercase().contains(&filter)).collect();
    let mut grouped: HashSet<String> = HashSet::new();
    for group in data.tag_groups.iter() {
        grouped.extend(group.tags.iter().map(|t| t.to_lowercase()));
    }
    let groups = data
        .tag_groups
        .iter()
        .map(|group| {
            (
                group,
                shown
                    .iter()
                    .copied()
                    .filter(|(tag, _)| group.tags.iter().any(|own| own.to_lowercase() == tag.to_lowercase()))
                    .collect::<Vec<_>>(),
            )
        })
        .filter(|(_, members)| !members.is_empty())
        .collect();
    let rest = shown.into_iter().filter(|(tag, _)| !grouped.contains(&tag.to_lowercase())).collect();
    (groups, rest)
}

/// Items dropped on a folder: moved out of the folder being viewed, or only
/// added with ⌥ (or from a view that isn't a folder). Returns
/// `(move_out, from)` for [`crate::LibraryController::file`].
pub fn folder_drop(scope: &Scope, alt: bool) -> (bool, Option<String>) {
    let from = match scope {
        Scope::Folder { id } => Some(id.clone()),
        _ => None,
    };
    (!alt && from.is_some(), from)
}

/// Quick access entries that still name a folder or smart folder, with the
/// scope each opens (tag entries are kept in the data but not shown).
pub fn quick_access(data: &LibraryData) -> Vec<(Scope, &str, Option<crate::model::FolderColor>)> {
    use crate::model::ShortcutKind;
    data.quick_access
        .iter()
        .filter_map(|entry| match entry.kind {
            ShortcutKind::Folder => data.folder(&entry.id).map(|f| (Scope::Folder { id: f.id.clone() }, f.name.as_str(), f.color)),
            ShortcutKind::Smart => {
                data.smart_folders.iter().find(|f| f.id == entry.id).map(|f| (Scope::Smart { id: f.id.clone() }, f.name.as_str(), None))
            }
            ShortcutKind::Tag => None,
        })
        .collect()
}
