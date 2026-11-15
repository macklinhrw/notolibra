//! Importing an Eagle library (`Name.library/`) into a library
//! (`electron/eagle-import.ts`). The source is only read: each item's
//! original file is copied into `folder` in the vault, and its metadata
//! (folders, tags, rating, notes, source address, palette, trash) carries
//! over. Eagle's folder ids are kept. The format is the one Eagle 4.0
//! writes into a library folder (its `metadata.json` files).

use crate::files::{VaultError, copy_new, describe, free_name, safe_path};
use crate::fractional;
use crate::js;
use crate::model::{
    FolderColor, LibraryData, LibraryFolder, LibraryItem, Rule, RuleGroup, RuleNode, Shortcut, ShortcutKind, SmartFolder, TagGroup,
    valid_id,
};
use canvas_core::json::{self, Map, Value};
use std::path::Path;
use std::sync::Arc;

fn fail<T>(message: &str) -> Result<T, VaultError> {
    Err(VaultError::new(message, "IMPORT"))
}

fn read_json(file: &Path) -> Option<Map> {
    let text = std::fs::read_to_string(file).ok()?;
    match json::parse(&text).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

fn colour(value: Option<&Value>) -> Option<FolderColor> {
    value.and_then(Value::as_str).and_then(FolderColor::parse)
}

/// `hex(rgb)`: an `[r, g, b]` list as `rrggbb`.
fn hex(rgb: Option<&Value>) -> Option<String> {
    let list = rgb?.as_array()?;
    if list.len() < 3 || !list.iter().all(|v| v.as_f64().is_some()) {
        return None;
    }
    Some(list[..3].iter().map(|v| format!("{:02x}", js::round(v.as_f64().unwrap()).clamp(0., 255.) as u8)).collect())
}

fn time(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|v| v.is_finite())
}

/// What an import made.
#[derive(Clone, Debug, PartialEq)]
pub struct EagleImport {
    pub data: LibraryData,
    pub skipped: usize,
    /// The library's name (the folder's, without `.library`).
    pub name: String,
}

fn order_keys(count: usize) -> Vec<String> {
    fractional::keys_between(None, None, count).unwrap_or_default()
}

fn walk(list: &[Value], parent: Option<&str>, depth: usize, out: &mut Vec<LibraryFolder>) {
    if depth > 32 {
        return;
    }
    let keys = order_keys(list.len());
    for (index, value) in list.iter().enumerate() {
        let Some(record) = value.as_object() else { continue };
        let (Some(id), Some(name)) =
            (record.get("id").and_then(Value::as_str).filter(|id| valid_id(id)), record.get("name").and_then(Value::as_str))
        else {
            continue;
        };
        let name = js::slice(name, 200);
        out.push(LibraryFolder {
            id: id.into(),
            name: if name.is_empty() { "Folder".into() } else { name.into() },
            order: keys[index].clone(),
            parent: parent.map(str::to_owned),
            color: colour(record.get("iconColor")),
            description: record
                .get("description")
                .and_then(Value::as_str)
                .filter(|d| !js::trim(d).is_empty())
                .map(|d| js::slice(d, 2000).to_owned()),
            icon: None,
        });
        if let Some(children) = record.get("children").and_then(Value::as_array) {
            walk(children, Some(id), depth + 1, out);
        }
    }
}

fn smart(list: &[Value], parent: Option<&str>, depth: usize, out: &mut Vec<SmartFolder>) {
    if depth > 16 {
        return;
    }
    let keys = order_keys(list.len());
    for (index, value) in list.iter().enumerate() {
        let Some(record) = value.as_object() else { continue };
        let (Some(id), Some(name)) =
            (record.get("id").and_then(Value::as_str).filter(|id| valid_id(id)), record.get("name").and_then(Value::as_str))
        else {
            continue;
        };
        out.push(SmartFolder {
            id: id.into(),
            name: js::slice(name, 200).into(),
            order: keys[index].clone(),
            rules: eagle_rules(record.get("conditions")),
            parent: parent.map(str::to_owned),
            color: colour(record.get("iconColor")),
        });
        if let Some(children) = record.get("children").and_then(Value::as_array) {
            smart(children, Some(id), depth + 1, out);
        }
    }
}

/// `importEagleLibrary(root, source, folder, progress)`.
pub fn import_eagle_library(
    root: &Path,
    source: &Path,
    folder: &str,
    mut progress: impl FnMut(usize, usize),
) -> Result<EagleImport, VaultError> {
    if !source.is_absolute() {
        return fail("Choose an Eagle library folder.");
    }
    let Some(library) = read_json(&source.join("metadata.json")).filter(|m| m.get("folders").and_then(Value::as_array).is_some()) else {
        return fail("That folder is not an Eagle library (no metadata.json with folders).");
    };
    let tags = read_json(&source.join("tags.json"));
    let mut folders = Vec::new();
    walk(library.get("folders").and_then(Value::as_array).unwrap_or(&[]), None, 0, &mut folders);
    let mut smart_folders = Vec::new();
    if let Some(list) = library.get("smartFolders").and_then(Value::as_array) {
        smart(list, None, 0, &mut smart_folders);
    }
    let mut tag_groups = Vec::new();
    for value in library.get("tagsGroups").and_then(Value::as_array).unwrap_or(&[]) {
        let Some(r) = value.as_object() else { continue };
        let (Some(id), Some(name)) = (r.get("id").and_then(Value::as_str).filter(|id| valid_id(id)), r.get("name").and_then(Value::as_str))
        else {
            continue;
        };
        let tags = r
            .get("tags")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect())
            .unwrap_or_default();
        tag_groups.push(TagGroup { id: id.into(), name: js::slice(name, 200).into(), tags, color: colour(r.get("color")) });
    }
    let mut quick_access = Vec::new();
    for value in library.get("quickAccess").and_then(Value::as_array).unwrap_or(&[]) {
        let Some(r) = value.as_object() else { continue };
        let kind = match r.get("type").and_then(Value::as_str) {
            Some("folder") => ShortcutKind::Folder,
            Some("smartFolder") => ShortcutKind::Smart,
            Some("tag") => ShortcutKind::Tag,
            _ => continue,
        };
        if let Some(id) = r.get("id").and_then(Value::as_str) {
            quick_access.push(Shortcut { kind, id: id.into() });
        }
    }
    let starred_tags: Vec<String> = tags
        .as_ref()
        .and_then(|t| t.get("starredTags"))
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default();

    // Items: images/<ID>.info/{metadata.json, <name>.<ext>, <name>_thumbnail.png}.
    let mut infos: Vec<String> = std::fs::read_dir(source.join("images"))
        .map(|entries| {
            entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|name| name.ends_with(".info")).collect()
        })
        .unwrap_or_default();
    infos.sort_by(|a, b| js::compare_utf16(a, b));
    let target = folder.trim_matches('/');
    std::fs::create_dir_all(safe_path(root, target, true)?)?;
    let (mut skipped, mut done) = (0, 0);
    let mut items: Vec<LibraryItem> = Vec::new();
    for info in &infos {
        progress(done, infos.len());
        done += 1;
        let directory = source.join("images").join(info);
        let Some(meta) = read_json(&directory.join("metadata.json")) else {
            skipped += 1;
            continue;
        };
        let Some(id) = meta.get("id").and_then(Value::as_str).filter(|id| valid_id(id)) else {
            skipped += 1;
            continue;
        };
        let ext = meta.get("ext").and_then(Value::as_str).map(str::to_lowercase).unwrap_or_default();
        let name = meta.get("name").and_then(Value::as_str).unwrap_or(id).to_owned();
        // Directory order isn't fixed; sorted names keep imports repeatable.
        let mut files: Vec<String> = std::fs::read_dir(&directory)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|f| f != "metadata.json" && !f.starts_with('.'))
                    .collect()
            })
            .unwrap_or_default();
        files.sort_by(|a, b| js::compare_utf16(a, b));
        let thumbnail = |f: &str| f.to_lowercase().ends_with("_thumbnail.png");
        let exact = format!("{name}.{ext}");
        let original = files
            .iter()
            .find(|f| **f == exact)
            .or_else(|| files.iter().find(|f| !thumbnail(f) && f.to_lowercase().ends_with(&format!(".{ext}"))))
            .or_else(|| files.iter().find(|f| !thumbnail(f)));
        let Some(original) = original else {
            skipped += 1;
            continue;
        };
        let extension = match js::extname(original) {
            "" if !ext.is_empty() => format!(".{ext}"),
            found => found.to_owned(),
        };
        let relative = free_name(root, target, &format!("{name}{extension}"))?;
        copy_new(&directory.join(original), &safe_path(root, &relative, true)?)?;
        let file = describe(root, &relative)?;
        // Eagle's modificationTime is when the item was added; lastModified when its record last changed.
        let added = time(meta.get("modificationTime")).or(time(meta.get("btime"))).unwrap_or(file.modified);
        let mut item = LibraryItem::new(
            id,
            format!("[[{relative}]]"),
            js::slice(&name, 500),
            if ext.is_empty() { file.ext.clone() } else { ext.clone() },
            file.size,
            added,
        );
        item.modified = time(meta.get("lastModified")).or(time(meta.get("modificationTime"))).unwrap_or(file.modified);
        let mut tags: Vec<String> = Vec::new();
        for tag in meta.get("tags").and_then(Value::as_array).unwrap_or(&[]).iter().filter_map(Value::as_str) {
            if !js::trim(tag).is_empty() && !tags.iter().any(|own| own == tag) {
                tags.push(tag.to_owned());
            }
        }
        item.tags = tags;
        item.folders = meta
            .get("folders")
            .and_then(Value::as_array)
            .unwrap_or(&[])
            .iter()
            .filter_map(Value::as_str)
            .filter(|id| valid_id(id))
            .map(str::to_owned)
            .collect();
        let w = time(meta.get("width")).or(file.w);
        let h = time(meta.get("height")).or(file.h);
        if let (Some(w), Some(h)) = (w.filter(|w| *w != 0.), h.filter(|h| *h != 0.)) {
            item.w = Some(w);
            item.h = Some(h);
        }
        item.duration = time(meta.get("duration")).filter(|d| *d != 0.);
        if let Some(star) = time(meta.get("star")).filter(|s| *s != 0. && *s >= 1.) {
            item.rating = Some(js::round(star).min(5.) as u8);
        }
        item.url = meta.get("url").and_then(Value::as_str).map(js::trim).filter(|u| !u.is_empty()).map(str::to_owned);
        item.note = meta.get("annotation").and_then(Value::as_str).filter(|n| !js::trim(n).is_empty()).map(str::to_owned);
        if let Some(list) = meta.get("palettes").and_then(Value::as_array) {
            let palette: Vec<(String, f64)> = list
                .iter()
                .filter_map(|entry| {
                    let entry = entry.as_object()?;
                    Some((hex(entry.get("color"))?, entry.get("ratio")?.as_f64()?))
                })
                .take(12)
                .collect();
            item.palette = Some(palette);
        }
        if meta.get("isDeleted") == Some(&Value::Bool(true)) {
            item.deleted = Some(time(meta.get("deletedTime")).or(time(meta.get("modificationTime"))).unwrap_or_else(now));
        }
        items.push(item);
    }
    progress(infos.len(), infos.len());
    // Membership only in folders that exist.
    let known: std::collections::HashSet<&str> = folders.iter().map(|f| f.id.as_str()).collect();
    for item in &mut items {
        item.folders.retain(|id| known.contains(id.as_str()));
    }
    items.sort_by(|a, b| a.added.partial_cmp(&b.added).unwrap_or(std::cmp::Ordering::Equal));
    let base = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = if base.to_lowercase().ends_with(".library") { base[..base.len() - ".library".len()].to_owned() } else { base };
    let data = LibraryData {
        items: Arc::new(items.into_iter().map(Arc::new).collect()),
        folders: Arc::new(folders),
        smart_folders: Arc::new(smart_folders),
        tag_groups: Arc::new(tag_groups),
        quick_access: Arc::new(quick_access),
        starred_tags: Arc::new(starred_tags),
    };
    Ok(EagleImport { data, skipped, name })
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_millis() as f64)
}

/// `eagleRules(conditions)`: Eagle's smart-folder conditions as a rule group.
/// Conditions are ANDed; each matches AND or OR and may be negated
/// (`boolean: FALSE`). Rules whose property or method doesn't map are dropped.
pub fn eagle_rules(conditions: Option<&Value>) -> RuleGroup {
    let mut groups = Vec::new();
    for condition in conditions.and_then(Value::as_array).unwrap_or(&[]) {
        let condition = condition.as_object();
        let mut rules = Vec::new();
        for rule in condition.and_then(|c| c.get("rules")).and_then(Value::as_array).unwrap_or(&[]) {
            if let Some(mapped) = rule.as_object().and_then(eagle_rule) {
                rules.push(RuleNode::Rule(mapped));
            }
        }
        let upper =
            |key: &str| condition.and_then(|c| c.get(key)).map(|v| js::string(v).to_uppercase()).unwrap_or_else(|| "UNDEFINED".into());
        groups.push(RuleGroup { all: upper("match") != "OR", not: upper("boolean") == "FALSE", rules });
    }
    if groups.len() == 1 && !groups[0].not {
        return groups.remove(0);
    }
    RuleGroup { all: true, not: false, rules: groups.into_iter().map(RuleNode::Group).collect() }
}

fn eagle_rule(rule: &Map) -> Option<Rule> {
    let property = rule.get("property").map(js::string).unwrap_or_default();
    let method = rule.get("method").map(js::string).unwrap_or_default();
    let field = match property.as_str() {
        "name" => "name",
        "folderName" => "folderName",
        "url" => "url",
        "annotation" => "note",
        "width" => "width",
        "height" => "height",
        "fileSize" => "size",
        "duration" => "duration",
        "createTime" => "added",
        "mtime" => "modified",
        "tags" => "tags",
        "folders" => "folders",
        "rating" => "rating",
        "type" => "type",
        "shape" => "shape",
        "color" => "color",
        _ => return None,
    };
    let mut op = match method.as_str() {
        "equal" => "is",
        "unequal" => "is-not",
        "startWith" => "starts",
        "endWith" => "ends",
        "contain" => "contains",
        "uncontain" => "not-contains",
        "empty" => "empty",
        "not-empty" => "not-empty",
        "regex" => "regex",
        "intersection" => "all",
        "union" => "any",
        "identity" => "none",
        "=" => "eq",
        ">=" => "gte",
        "<=" => "lte",
        ">" => "gt",
        "<" => "lt",
        "between" => "between",
        "on" => "on",
        "before" => "before",
        "after" => "after",
        "within" => "within",
        "similar" => "similar",
        "accuracy" => "accurate",
        "grayscale" => "grayscale",
        _ => return None,
    };
    // Sets: Eagle's `equal` means exactly this set; rating's `contain` means one of these.
    if (field == "tags" || field == "folders") && op == "is" {
        op = "exactly";
    }
    if field == "rating" && method == "contain" {
        op = "in";
    }
    let mut value = rule.get("value").cloned();
    if field == "shape" && value == Some(Value::from("panoramic")) {
        value = Some(Value::from("panoramic-landscape"));
    }
    let unit = rule.get("unit").and_then(Value::as_str).filter(|u| ["kb", "mb", "s", "m", "h"].contains(u)).map(str::to_owned);
    Some(Rule { field: field.into(), op: op.into(), value, unit })
}
