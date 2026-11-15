//! The vault's block index and the chooser's source edits: `BlockIndex`
//! (`src/blocks/index.ts`, as `electron/knowledge-worker.ts` keeps it for the
//! vault), `BlockRuntime.search` and the other-note half of
//! `BlockRuntime.reference` (`src/blocks/runtime.ts`).
//!
//! The pages are the vault index's (`vault_index::blocks`, built when the
//! index reads a note; until October 18, 2026 this module kept its own
//! cache and stated every note per search). The open note is searched from
//! the editor's live text instead of its file, as the runtime searches the
//! workspace's drafts before the disk index.
//!
//! Positions are into each note's body (after valid frontmatter), as
//! `note_model::blocks` gives them.

use note_model::blocks::{BlockRecord, ReferenceKind, block_at, block_markup, blocks_in, generated_block_id, identify_edit};
use note_model::frontmatter::inspect_frontmatter;
use std::path::Path;
use std::sync::Arc;

pub use vault_index::blocks::{Hit, LIMIT, Page, Snapshot, normalize};

/// The vault's pages as last built (the chooser builds them as it opens),
/// without waiting: called on the UI thread.
pub fn latest(root: &Path) -> Option<Arc<Snapshot>> {
    crate::index::of(root).blocks_built()
}

/// The vault's pages, waiting (briefly) for the index's first scan. Call
/// off the UI thread.
pub fn refresh(root: &Path) -> Arc<Snapshot> {
    let index = crate::index::of(root);
    index.wait_ready(std::time::Duration::from_secs(10));
    index.blocks()
}

// ----- Referencing a chosen block ---------------------------------------------

/// `reference`'s check that the chosen block is still there: by its id when
/// it had one, else the block at its position with the same text.
pub fn current_block<'a>(blocks: &'a [BlockRecord], hit: &BlockRecord) -> Result<&'a BlockRecord, &'static str> {
    if let Some(id) = &hit.id {
        let mut matches = blocks.iter().filter(|b| b.id.as_ref() == Some(id) || b.aliases.contains(id));
        return match (matches.next(), matches.next()) {
            (Some(block), None) => Ok(block),
            _ => Err("The block ID is missing or duplicated. Choose a unique source block."),
        };
    }
    match block_at(blocks, hit.from) {
        Some(block) if block.text == hit.text => Ok(block),
        _ => Err("The source passage changed. Search for it again."),
    }
}

/// What referencing the chosen block in `body` takes: its id, and the marker
/// edit (`identifyBlock` at the block's start) when it has none yet.
pub struct Identified {
    pub id: String,
    pub edit: Option<(usize, String)>,
    pub text: String,
}

/// `reference` on a body: finds the block again, checks a generated id is
/// unique in the vault (`label`), and names the marker to add.
pub fn identify(
    blocks: &[BlockRecord],
    body: &str,
    hit: &BlockRecord,
    id_count: impl Fn(&str) -> usize,
    new_id: impl FnOnce() -> String,
) -> Result<Identified, &'static str> {
    let current = current_block(blocks, hit)?;
    if let Some(id) = current.id.as_deref().filter(|id| generated_block_id(id))
        && id_count(id) != 1
    {
        return Err("Source missing or ambiguous");
    }
    let target = block_at(blocks, current.from).ok_or("Choose a paragraph, heading, list item, quote, table, or code block.")?;
    let text = current.text.clone();
    if let Some(id) = &target.id {
        return Ok(Identified { id: id.clone(), edit: None, text });
    }
    let id = new_id();
    let edit = identify_edit(body, target, &id);
    Ok(Identified { id, edit, text })
}

/// `reference` for a note other than the open one: reads it, adds the id
/// marker if the block has none, and writes it back only if the file is
/// unchanged since it was read. Returns the markup to insert.
pub fn reference_on_disk(
    root: &Path,
    hit: &Hit,
    kind: ReferenceKind,
    id_count: impl Fn(&str) -> usize,
    new_id: impl FnOnce() -> String,
) -> Result<String, String> {
    let file = root.join(hit.path());
    let raw = std::fs::read_to_string(&file).map_err(|_| "Source note could not be opened.".to_owned())?;
    let crlf = raw.contains("\r\n");
    let content = normalize(&raw);
    let start = inspect_frontmatter(&content).body_start().unwrap_or(0);
    let body = &content[start..];
    let blocks = blocks_in(body, &markdown::parse(body));
    let identified = identify(&blocks, body, hit.block(), id_count, new_id)?;
    if let Some((at, marker)) = &identified.edit {
        let mut next = String::with_capacity(content.len() + marker.len());
        next.push_str(&content[..start + at]);
        next.push_str(marker);
        next.push_str(&content[start + at..]);
        let encoded = if crlf { next.replace('\n', "\r\n") } else { next };
        write_if_unchanged(&file, &raw, &encoded)?;
    }
    Ok(block_markup(hit.path(), &identified.id, kind, &identified.text))
}

/// Replaces `file` with `next` if it still holds `expected`, through a
/// temporary file in the same folder, so a failed write leaves it intact.
fn write_if_unchanged(file: &Path, expected: &str, next: &str) -> Result<(), String> {
    const SAVE: &str = "The source ID could not be saved. Resolve its save error before creating a reference.";
    if std::fs::read_to_string(file).ok().as_deref() != Some(expected) {
        return Err("The source note changed on disk. Choose the block again.".to_owned());
    }
    let name = file.file_name().and_then(|n| n.to_str()).ok_or(SAVE)?;
    let temporary = file.with_file_name(format!(".{name}.notolibra-{}.tmp", std::process::id()));
    let written = std::fs::write(&temporary, next).and_then(|()| {
        if let Ok(meta) = std::fs::metadata(file) {
            let _ = std::fs::set_permissions(&temporary, meta.permissions());
        }
        // Checked again just before the swap.
        if std::fs::read_to_string(file).ok().as_deref() != Some(expected) {
            return Err(std::io::Error::other("changed"));
        }
        std::fs::rename(&temporary, file)
    });
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(if error.to_string() == "changed" {
            "The source note changed on disk. Choose the block again.".to_owned()
        } else {
            SAVE.to_owned()
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_and_rechecks_the_block() {
        let body = "Para one\n\n- item ^sb-0123456789abcdef0123456789abcdef\n";
        let blocks = blocks_in(body, &markdown::parse(body));
        let id = |_: &str| 1;
        let new = || "sb-ffffffffffffffffffffffffffffffff".to_owned();
        let made = identify(&blocks, body, &blocks[0], id, new).unwrap();
        assert_eq!(made.id, "sb-ffffffffffffffffffffffffffffffff");
        assert_eq!(made.edit, Some((8, " ^sb-ffffffffffffffffffffffffffffffff".into())));
        let kept = identify(&blocks, body, &blocks[1], id, new).unwrap();
        assert!(kept.edit.is_none());
        assert_eq!(identify(&blocks, body, &blocks[1], |_| 2, new).err(), Some("Source missing or ambiguous"));
        let mut moved = blocks[0].clone();
        moved.text = "Para two".into();
        assert_eq!(identify(&blocks, body, &moved, id, new).err(), Some("The source passage changed. Search for it again."));
    }

    #[test]
    fn writes_the_source_only_when_unchanged() {
        let dir = std::env::temp_dir().join(format!("notolibra-block-index-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = "---\r\na: 1\r\n---\r\nA passage here.\r\n";
        std::fs::write(dir.join("Source.md"), text).unwrap();
        let snapshot = Snapshot::new(vec![Arc::new(Page::from_file("Source.md", text))]);
        let hit = snapshot.search(None, "passage", None, LIMIT).remove(0);
        let new = || "sb-00000000000000000000000000000001".to_owned();
        let markup = reference_on_disk(&dir, &hit, ReferenceKind::Reference, |_| 1, new).unwrap();
        assert_eq!(markup, "[[/Source#^sb-00000000000000000000000000000001]]");
        let written = std::fs::read_to_string(dir.join("Source.md")).unwrap();
        assert_eq!(written, "---\r\na: 1\r\n---\r\nA passage here. ^sb-00000000000000000000000000000001\r\n");
        // The stale hit's block now has an id it didn't: its text still matches, so it is referenced again by position.
        let again = reference_on_disk(&dir, &hit, ReferenceKind::Embed, |_| 1, || unreachable!()).unwrap();
        assert_eq!(again, "![[/Source#^sb-00000000000000000000000000000001]]");
        assert_eq!(Page::from_file("Source.md", &written).blocks[0].id.as_deref(), Some("sb-00000000000000000000000000000001"));
        assert_eq!(
            write_if_unchanged(&dir.join("Source.md"), "other", "x").err().as_deref(),
            Some("The source note changed on disk. Choose the block again.")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
