//! Unsent drafts, one per chat and one for a new chat, kept beside the
//! chats (`chat-drafts.json`), so a half-written message survives switching
//! chats, closing the pane and restarting (T3 Code keeps a composer draft
//! per thread). The text keeps its chips: their records are saved with it.
//!
//! Images (D10; Electron's `storedImageBytes`): each chat's draft keeps its
//! images for the session, and the first 4 MB of them, in order, are kept
//! across restarts as files in `chat-draft-images/<chat>/`; images past
//! that come back only until the app quits, as Electron's did. A draft
//! sent, emptied or replaced takes its files with it.
//!
//! Other files (`attach`) are copied to the staging folder when attached,
//! so a draft lists them all, kept across restarts whatever their size.

use super::context::ImageDraft;
use super::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A draft image kept on disk: the file in the draft's folder.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct DraftImage {
    id: String,
    name: String,
    mime: String,
    file: String,
}

/// A chat's draft.
#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Draft {
    text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    records: Vec<ContextRecord>,
    /// The images kept across restarts (within [`STORED_IMAGE_BYTES`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    images: Vec<DraftImage>,
    /// Its other files: staged copies and folders (`attach`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<super::attach::FileDraft>,
}

/// Drafts changed and not yet written; a write merges them into the file,
/// so panes showing other chats keep theirs.
#[derive(Default)]
pub(super) struct Drafts {
    dirty: BTreeMap<String, Option<Draft>>,
    /// Each draft as this pane last wrote or read it: an unchanged draft
    /// isn't written again. The composer notifies on every cursor blink, so
    /// without this a pane rewrote the file every second, and a pane still
    /// alive after another took its chat put back a draft that was sent.
    saved: HashMap<String, Option<Draft>>,
    writing: Option<Task<()>>,
    /// Each draft's images this session, by draft key (those too large to
    /// keep on disk too).
    images: HashMap<String, Vec<ImageDraft>>,
    /// The next chat takes the composer's text as it is (a new chat being
    /// created for the message you're writing).
    pub carry: bool,
    /// The chat being left was deleted: nothing of it is kept.
    pub skip_leave: bool,
}

/// Writes wait this long after the last keystroke.
const WRITE_DELAY: Duration = Duration::from_millis(400);

/// A draft keeps this much of its images across restarts (D10; Electron's
/// `storedImageBytes`).
pub const STORED_IMAGE_BYTES: usize = 4 * 1024 * 1024;

fn file() -> PathBuf {
    super::super::store_root().join("chat-drafts.json")
}

/// Where draft `key`'s images are kept.
fn images_folder(key: &str) -> PathBuf {
    super::super::store_root().join("chat-draft-images").join(key)
}

fn read_all() -> BTreeMap<String, Draft> {
    std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The images a draft keeps on disk: the first, in order, within the budget.
fn stored_images(images: &[ImageDraft]) -> Vec<DraftImage> {
    let mut budget = STORED_IMAGE_BYTES;
    let mut kept = Vec::new();
    for image in images {
        if image.bytes.len() > budget {
            break;
        }
        budget -= image.bytes.len();
        let ext = super::context::image_type(&image.bytes).map_or("png", |(_, ext, _)| ext);
        kept.push(DraftImage {
            id: image.id.clone(),
            name: image.name.clone(),
            mime: image.mime.to_owned(),
            file: format!("{}.{ext}", image.id),
        });
    }
    kept
}

/// A stored draft's images, read back.
fn read_images(key: &str, images: &[DraftImage]) -> Vec<ImageDraft> {
    let folder = images_folder(key);
    images
        .iter()
        .filter_map(|image| {
            let bytes = std::fs::read(folder.join(&image.file)).ok()?;
            let (mime, _, format) = super::context::image_type(&bytes)?;
            let picture = Arc::new(gpui_kit::Image::from_bytes(format, bytes.clone()));
            Some(ImageDraft { id: image.id.clone(), name: image.name.clone(), mime, bytes: Arc::new(bytes), image: picture })
        })
        .collect()
}

/// The new chat's draft key.
const NEW_CHAT: &str = "new";

impl ChatPane {
    /// Whether chat `id` has an unsent draft this pane knows of (written or
    /// read here): the chat list tints its row.
    pub(super) fn has_draft(&self, id: &str) -> bool {
        self.drafts.dirty.get(id).or_else(|| self.drafts.saved.get(id)).and_then(|d| d.as_ref()).is_some_and(|d| !d.text.trim().is_empty())
    }

    fn draft_key(&self) -> String {
        self.thread.clone().unwrap_or_else(|| NEW_CHAT.to_owned())
    }

    /// The composer's text and the records behind its chips; while a
    /// question waits, the draft put aside. Its images are noted for the
    /// session.
    fn current_draft(&mut self, cx: &App) -> Draft {
        let text = self.answering_stash().unwrap_or_else(|| self.composer.read(cx).text().to_owned());
        let records = self.records_for(&text);
        // Kept app-wide too, for a paste into another chat's composer (`chip_paste`).
        super::chip_paste::remember(&records);
        let key = self.draft_key();
        if self.composing.images.is_empty() {
            self.drafts.images.remove(&key);
        } else {
            self.drafts.images.insert(key, self.composing.images.clone());
        }
        Draft { text, records, images: stored_images(&self.composing.images), files: self.composing.files.clone() }
    }

    /// The composer or its images changed: its draft is kept.
    pub(super) fn draft_changed(&mut self, cx: &mut Context<Self>) {
        // While the composer holds an answer or a queued message's edit, the draft is put aside.
        if self.answering() || self.queue_editing() {
            return;
        }
        let draft = self.current_draft(cx);
        self.keep_draft(self.draft_key(), draft, cx);
    }

    fn keep_draft(&mut self, key: String, draft: Draft, cx: &mut Context<Self>) {
        let value = (!draft.text.trim().is_empty() || !draft.images.is_empty() || !draft.files.is_empty()).then_some(draft);
        let known = self.drafts.dirty.get(&key).or_else(|| self.drafts.saved.get(&key));
        if known == Some(&value) {
            return;
        }
        self.drafts.dirty.insert(key, value);
        self.drafts.writing = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(WRITE_DELAY).await;
            let _ = this.update(cx, |this, _| this.write_drafts());
        }));
    }

    /// Writes the changed drafts now, with their images' files.
    pub fn write_drafts(&mut self) {
        self.drafts.writing = None;
        if self.drafts.dirty.is_empty() {
            return;
        }
        let mut all = read_all();
        for (key, draft) in std::mem::take(&mut self.drafts.dirty) {
            self.write_images(&key, draft.as_ref().map_or(&[][..], |d| &d.images));
            match &draft {
                Some(draft) => all.insert(key.clone(), draft.clone()),
                None => all.remove(&key),
            };
            self.drafts.saved.insert(key, draft);
        }
        let file = file();
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
        let _ = std::fs::write(&file, serde_json::to_vec_pretty(&all).unwrap_or_default());
    }

    /// Draft `key`'s folder holds exactly `images`: new ones written (from
    /// the session's bytes), others removed; no images, no folder.
    fn write_images(&self, key: &str, images: &[DraftImage]) {
        let folder = images_folder(key);
        if images.is_empty() {
            let _ = std::fs::remove_dir_all(&folder);
            return;
        }
        let _ = std::fs::create_dir_all(&folder);
        let session = self.drafts.images.get(key);
        for image in images {
            let path = folder.join(&image.file);
            if path.exists() {
                continue;
            }
            if let Some(draft) = session.and_then(|list| list.iter().find(|d| d.id == image.id)) {
                let _ = std::fs::write(&path, &*draft.bytes);
            }
        }
        if let Ok(entries) = std::fs::read_dir(&folder) {
            for entry in entries.flatten() {
                if !images.iter().any(|i| entry.file_name().to_str() == Some(i.file.as_str())) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }

    /// A deleted chat's draft and its pictures go (T3 `1c0cc439f`).
    pub(super) fn forget_draft(&mut self, id: &str, cx: &mut Context<Self>) {
        self.drafts.images.remove(id);
        self.keep_draft(id.to_owned(), Draft::default(), cx);
    }

    /// Leaving the chat shown: its draft is kept.
    pub(super) fn leave_draft(&mut self, cx: &mut Context<Self>) {
        let draft = self.current_draft(cx);
        self.keep_draft(self.draft_key(), draft, cx);
    }

    /// The chat now shown gets its draft back, images included; a new chat
    /// made for the message being written keeps the composer as it is.
    pub(super) fn load_draft(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.drafts.carry) {
            self.drafts.images.remove(NEW_CHAT);
            self.keep_draft(NEW_CHAT.to_owned(), Draft::default(), cx);
            return self.draft_changed(cx);
        }
        let key = self.draft_key();
        let draft = match self.drafts.dirty.get(&key) {
            Some(draft) => draft.clone(),
            None => {
                let stored = read_all().remove(&key);
                self.drafts.saved.insert(key.clone(), stored.clone());
                stored
            }
        }
        .unwrap_or_default();
        self.add_records(draft.records);
        self.composing.images = match self.drafts.images.get(&key) {
            Some(images) => images.clone(),
            None => read_images(&key, &draft.images),
        };
        self.composing.image_error = None;
        // Staged copies gone meanwhile are dropped; folders stay by path.
        self.composing.files = draft.files.into_iter().filter(|f| f.folder || f.path.is_file()).collect();
        if self.composer.read(cx).text() != draft.text {
            self.composer.update(cx, |editor, cx| editor.set_text(draft.text, cx));
        }
    }

    pub fn set_composer_text_for_test(&mut self, text: String, cx: &mut Context<Self>) {
        self.composer.update(cx, |editor, cx| editor.set_text(text, cx));
    }
}
