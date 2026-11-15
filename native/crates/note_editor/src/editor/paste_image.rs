//! Pasting images into a note (Macklin, October 22, 2026: "mark ->
//! clipboard -> note"): each image is saved in the vault's attachment
//! folder (Obsidian's `attachmentFolderPath`, as drawings' images go,
//! `artboard::io::save_image`) as `Pasted image <YYYYMMDDHHMMSS>.<ext>`, and
//! embedded at the caret as `![[name]]`, as Obsidian pastes one. An area
//! copied from a web page (`browser_pane::annotate`) is saved as
//! `Marked area <…>.png` at its on-screen width (`![[name|240]]`; the
//! picture has the display's pixels) with a line linking the page under it.
//! Writing happens off the UI thread; the embed goes in once it is saved.

use super::view::NoteEditor;
use crate::pasted_marks::MarkOrigin;
use gpui_kit::*;

/// The embed for a saved image, and the page it was marked on.
fn embed(path: &str, source: Option<&MarkOrigin>) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let Some(source) = source else { return format!("![[{name}]]") };
    let title = source.title.replace(['[', ']', '\n', '\r'], " ");
    let title = if title.trim().is_empty() { source.url.as_str() } else { title.trim() };
    let width = if source.width > 0 { format!("|{}", source.width) } else { String::new() };
    format!("![[{name}{width}]]\nFrom [{title}](<{}>)", source.url)
}

impl NoteEditor {
    /// Saves and embeds pasted images; false when this editor has no note
    /// to save them beside.
    pub(super) fn paste_images(&mut self, images: Vec<(String, Vec<u8>)>, cx: &mut Context<Self>) -> bool {
        let (Some(vault), note) = (self.vault_root().map(std::path::Path::to_owned), self.note_path().to_owned()) else { return false };
        if note.is_empty() || images.is_empty() {
            return false;
        }
        let stamp = chrono::Local::now().format("%Y%m%d%H%M%S").to_string();
        let jobs: Vec<(String, Vec<u8>, Option<MarkOrigin>)> = images
            .into_iter()
            .enumerate()
            .map(|(index, (name, bytes))| {
                let source = crate::pasted_marks::mark_source(&bytes);
                let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_else(|| "png".into());
                let base = if source.is_some() { "Marked area" } else { "Pasted image" };
                let number = if index > 0 { format!(" {}", index + 1) } else { String::new() };
                (format!("{base} {stamp}{number}.{extension}"), bytes, source)
            })
            .collect();
        let task = cx.background_spawn(async move {
            jobs.into_iter()
                .filter_map(|(name, bytes, source)| match crate::attachments::save_image(&vault, &note, &name, &bytes) {
                    Ok(path) => Some(embed(&path, source.as_ref())),
                    Err(error) => {
                        log::warn!("paste: {name} couldn't be saved: {error}");
                        None
                    }
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this: WeakEntity<NoteEditor>, cx: &mut AsyncApp| {
            let embeds = task.await;
            if embeds.is_empty() {
                return;
            }
            let _ = this.update(cx, |this, cx| this.insert_pasted(&embeds.join("\n"), cx));
        })
        .detach();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn embeds_with_the_marked_page() {
        assert_eq!(embed("Attachments/Pasted image 1.png", None), "![[Pasted image 1.png]]");
        let source = MarkOrigin { url: "https://example.com/a b".into(), title: "A [great] page".into(), width: 240 };
        assert_eq!(
            embed("Marked area 2.png", Some(&source)),
            "![[Marked area 2.png|240]]\nFrom [A  great  page](<https://example.com/a b>)"
        );
    }
}
