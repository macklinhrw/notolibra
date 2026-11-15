//! Any file attached to a message (docs/native-chat.md, October 28, 2026;
//! T3 Code `125b619`, behaviour only: `chat/composerAttachmentFiles.ts`,
//! `folderDrop.ts`, `ComposerAttachmentStrip.tsx`, the server's
//! `attachmentStore.ts`; PDFs to Claude as documents, `532023a24`).
//!
//! - **Dropping, pasting or picking** sorts what comes: pictures (PNG, JPEG,
//!   GIF, WebP) go to the images as before; vault notes, PDFs, books and
//!   code become chips as before; every other file, inside the vault or
//!   not (SVG, office files, text, archives…), is copied at once into the
//!   app's staging folder (`chat-draft-files/`, never the vault) and waits
//!   in the composer's strip; a folder is attached by its path, never
//!   copied (T3's folder drop names the folder's path).
//! - **Limits** (T3's): 50 MB a file, 20 files a message. A file refused
//!   says why under the strip; nothing dropped is ignored silently.
//! - **PDFs** have their pages counted when attached (CoreGraphics), so
//!   the engine can plan Claude's documents; office files (`.docx`, `.doc`,
//!   `.rtf`, `.odt`) get their text extracted beside them by macOS's
//!   `textutil`, off the UI thread, and the agent is told where it is.
//! - **Sending or queueing** copies the files into the chat's own folder
//!   (`<chat store>/files/<chat>/`, beside `images/<chat>/`), which agents
//!   may read (Claude `--add-dir`; Codex's sandbox reads everywhere).
//! - **Drafts** keep their files (`drafts.rs`): the staged copies stay
//!   until the message goes or the file is removed.
//! - A file's chip, in the composer or a sent message, opens it with the
//!   app's file opener (PDFs in the reader, others in their app); a
//!   folder opens in Finder.

use super::*;
use chat_model::attachments::{FILE_BYTES, FILE_COUNT, mime_for};
use std::path::Path;

/// A file waiting in the composer: its staged copy, or a folder's path.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileDraft {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub path: PathBuf,
    #[serde(default)]
    pub folder: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
}

impl FileDraft {
    /// The extracted text beside an office file, once `textutil` wrote it.
    fn text(&self) -> Option<PathBuf> {
        let text = PathBuf::from(format!("{}.txt", self.path.display()));
        (!self.folder && text.is_file()).then_some(text)
    }

    /// Takes a staged copy off the disk (a folder is never touched).
    fn discard(&self) {
        if !self.folder {
            let _ = std::fs::remove_file(&self.path);
            if let Some(text) = self.text() {
                let _ = std::fs::remove_file(text);
            }
        }
    }
}

/// Where attached files wait until their message goes.
pub fn staging_dir() -> PathBuf {
    super::super::store_root().join("chat-draft-files")
}

const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

fn extension(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub(super) fn is_picture(path: &Path) -> bool {
    IMAGE_EXTENSIONS.contains(&extension(path).as_str())
}

/// A name safe as a file name: no separators or control characters.
fn safe_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c == '/' || c == '\\' || c == ':' || c.is_control() { '-' } else { c }).collect();
    let trimmed = cleaned.trim_matches('.').trim();
    if trimmed.is_empty() { "file".into() } else { trimmed.chars().take(120).collect() }
}

/// `file://` for a path, as links to files outside the vault are written.
pub fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => url.push(byte as char),
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

/// A PDF's pages, counted by the reader's engine (`None`: not a readable PDF).
fn pdf_pages(path: &Path) -> Option<u32> {
    let bytes = crate::pdf::bytes::PdfBytes::load(path).ok()?;
    let document = crate::pdf::engine::open(std::sync::Arc::new(bytes)).ok()?;
    Some(document.page_count() as u32).filter(|p| *p > 0)
}

fn size_label(bytes: u64) -> String {
    match bytes {
        b if b >= 1024 * 1024 => format!("{:.1} MB", b as f64 / 1024. / 1024.),
        b if b >= 1024 => format!("{} KB", b / 1024),
        b => format!("{b} B"),
    }
}

/// The chip's icon for a file.
fn icon(file_name: &str, folder: bool) -> &'static str {
    if folder {
        return "folder";
    }
    match file_name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default().as_str() {
        "pdf" | "doc" | "docx" | "rtf" | "odt" | "txt" | "md" | "epub" => "file-text",
        "xls" | "xlsx" | "csv" | "tsv" | "ods" | "numbers" => "file-spreadsheet",
        "svg" | "heic" | "heif" | "tif" | "tiff" | "bmp" => "file-image",
        "zip" | "gz" | "tar" | "7z" => "file-archive",
        "mp3" | "wav" | "m4a" | "flac" => "file-audio",
        "mp4" | "mov" | "mkv" => "file-video",
        e if code_model::is_code_path(&format!("x.{e}")) => "file-code",
        _ => "file",
    }
}

impl ChatPane {
    /// Files dropped, pasted or picked: each goes where it belongs, and
    /// whatever can't be attached says why.
    pub fn attach_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let mut pictures = Vec::new();
        let mut chips = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        let mut room = FILE_COUNT.saturating_sub(self.composing.files.len());
        let mut over = false;
        for path in paths {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
            let Ok(meta) = std::fs::metadata(path) else {
                errors.push(format!("{name} couldn’t be read."));
                continue;
            };
            if !meta.is_dir() && is_picture(path) {
                pictures.push(path.clone());
                continue;
            }
            // Notes, PDFs, books and code in the vault become chips, as before.
            if let Some(relative) = path.strip_prefix(&vault).ok().map(|p| p.to_string_lossy().replace('\\', "/"))
                && !meta.is_dir()
                && super::super::records::mentionable(&relative)
            {
                chips.push(super::super::records::file_mention(&relative));
                continue;
            }
            if room == 0 {
                over = true;
                continue;
            }
            if meta.is_dir() {
                room -= 1;
                self.composing.files.push(FileDraft {
                    id: uuid::Uuid::new_v4().to_string(),
                    name,
                    mime: "inode/directory".into(),
                    size: 0,
                    path: path.clone(),
                    folder: true,
                    pages: None,
                });
                continue;
            }
            if meta.len() > FILE_BYTES {
                errors.push(format!("{name} is larger than {} MB.", FILE_BYTES / 1024 / 1024));
                continue;
            }
            match self.stage(path, &name, meta.len(), cx) {
                Ok(draft) => {
                    room -= 1;
                    self.composing.files.push(draft);
                }
                Err(error) => errors.push(error),
            }
        }
        if over {
            errors.push(format!("Attach up to {FILE_COUNT} files to a message."));
        }
        if !chips.is_empty() {
            let links: Vec<String> = chips
                .iter()
                .take(20)
                .map(|r| chat_model::context::context_link(&r.kind, &r.id, &chat_model::context::record_label(r)))
                .collect();
            self.add_records(chips);
            self.composer.update(cx, |editor, cx| {
                let at = editor.text().len();
                editor.replace_range(at, at, &format!("{} ", links.join(" ")), cx);
            });
        }
        // Pictures report their own refusals; ours follow.
        let mut messages = Vec::new();
        if !pictures.is_empty() {
            self.add_image_files(&pictures, cx);
            messages.extend(self.composing.image_error.take());
        }
        messages.extend(errors);
        self.composing.image_error = (!messages.is_empty()).then(|| messages.join(" "));
        self.draft_changed(cx);
        cx.notify();
    }

    /// Copies a file into the staging folder; a PDF's pages are counted and
    /// an office file's text extracted in the background.
    fn stage(&mut self, path: &Path, name: &str, size: u64, cx: &mut Context<Self>) -> Result<FileDraft, String> {
        let id = uuid::Uuid::new_v4().to_string();
        let folder = staging_dir();
        std::fs::create_dir_all(&folder).map_err(|e| format!("{name} couldn’t be attached: {e}"))?;
        let staged = folder.join(format!("{}-{}", &id[..8], safe_name(name)));
        std::fs::copy(path, &staged).map_err(|e| format!("{name} couldn’t be copied: {e}"))?;
        let mime = mime_for(name).to_owned();
        let pages = (mime == "application/pdf").then(|| pdf_pages(&staged)).flatten();
        if chat_model::attachments::EXTRACTED.contains(&extension(path).as_str()) {
            let (from, to) = (staged.clone(), PathBuf::from(format!("{}.txt", staged.display())));
            cx.background_executor()
                .spawn(async move {
                    let done =
                        std::process::Command::new("/usr/bin/textutil").args(["-convert", "txt", "-output"]).arg(&to).arg(&from).output();
                    if done.as_ref().map_or(true, |o| !o.status.success()) {
                        log::info!(
                            "chat: no text from {}: {:?}",
                            from.display(),
                            done.map(|o| String::from_utf8_lossy(&o.stderr).into_owned())
                        );
                    }
                })
                .detach();
        }
        Ok(FileDraft { id, name: name.to_owned(), mime, size, path: staged, folder: false, pages })
    }

    /// The composer's files, copied into chat `thread`'s folder for its
    /// message (the staged copies go once it is sent: `clear_files`).
    pub(super) fn take_files(&mut self, thread: &str, cx: &mut Context<Self>) -> Result<Vec<ChatFile>, String> {
        let folder = self.hub.read(cx).service.store().files_dir(thread);
        let mut files = Vec::new();
        for draft in &self.composing.files {
            if draft.folder {
                files.push(ChatFile {
                    id: draft.id.clone(),
                    name: draft.name.clone(),
                    mime: draft.mime.clone(),
                    folder: Some(draft.path.to_string_lossy().into_owned()),
                    ..Default::default()
                });
                continue;
            }
            std::fs::create_dir_all(&folder).map_err(|e| format!("The files could not be saved: {e}"))?;
            let file = draft.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| draft.id.clone());
            std::fs::copy(&draft.path, folder.join(&file)).map_err(|e| format!("{} could not be saved: {e}", draft.name))?;
            let text = draft.text().and_then(|text| {
                let name = format!("{file}.txt");
                std::fs::copy(text, folder.join(&name)).ok().map(|_| name)
            });
            files.push(ChatFile {
                id: draft.id.clone(),
                name: draft.name.clone(),
                mime: draft.mime.clone(),
                size: draft.size as i64,
                file,
                pages: draft.pages,
                text,
                ..Default::default()
            });
        }
        Ok(files)
    }

    /// The message went: its staged copies are done with.
    pub(super) fn clear_files(&mut self) {
        for draft in std::mem::take(&mut self.composing.files) {
            draft.discard();
        }
    }

    /// A queued message's files back in the composer, staged again.
    pub(super) fn restore_files(&mut self, files: &[ChatFile], cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let folder = self.hub.read(cx).service.store().files_dir(&thread);
        let paths: Vec<PathBuf> =
            files.iter().map(|f| f.folder.as_ref().map(PathBuf::from).unwrap_or_else(|| folder.join(&f.file))).collect();
        // Staged under their own names again.
        for (file, path) in files.iter().zip(&paths) {
            if file.folder.is_some() {
                self.composing.files.push(FileDraft {
                    id: file.id.clone(),
                    name: file.name.clone(),
                    mime: file.mime.clone(),
                    size: 0,
                    path: path.clone(),
                    folder: true,
                    pages: None,
                });
            } else if let Ok(draft) = self.stage(path, &file.name, file.size.max(0) as u64, cx) {
                self.composing.files.push(draft);
            }
        }
        self.draft_changed(cx);
        cx.notify();
    }

    /// Takes a file out of the composer.
    fn remove_file(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(at) = self.composing.files.iter().position(|f| f.id == id) {
            self.composing.files.remove(at).discard();
        }
        self.composing.image_error = None;
        self.draft_changed(cx);
        cx.notify();
    }

    /// The composer's files (for the checks): name, staged path, pages.
    /// Where a chip was last drawn (for the checks): a file's key, or "permissions".
    /// The draft's chips, images and files go (for the checks).
    pub fn clear_attachments_for_test(&mut self, cx: &mut Context<Self>) {
        self.clear_context();
        cx.notify();
    }

    /// The files waiting to go with the message, by name (for the checks).
    pub fn attached_files_for_test(&self) -> Vec<(String, u64)> {
        self.composing.files.iter().map(|f| (f.name.clone(), f.size)).collect()
    }

    pub fn placed_for_test(&self, key: &str) -> Option<Bounds<Pixels>> {
        self.composing.placed.borrow().get(key).copied()
    }

    pub fn draft_file_ids(&self) -> Vec<String> {
        self.composing.files.iter().map(|f| f.id.clone()).collect()
    }

    pub fn draft_files(&self) -> Vec<(String, PathBuf, Option<u32>)> {
        self.composing.files.iter().map(|f| (f.name.clone(), f.path.clone(), f.pages)).collect()
    }

    /// Opens a file with the app's file opener; a folder in Finder.
    fn open_attached(&mut self, path: PathBuf, folder: bool, cx: &mut Context<Self>) {
        if folder {
            let _ = crate::file_actions::open_with_system(&path);
            return;
        }
        cx.emit(ChatEvent::OpenLink { target: file_url(&path), options: crate::host::LinkOptions { keep: true, ..Default::default() } });
    }

    /// One file's chip: its icon, name and size or pages; × in the composer.
    fn attached_chip(
        &self,
        key: String,
        name: &str,
        detail: String,
        path: PathBuf,
        folder: bool,
        removable: Option<String>,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group = SharedString::from(format!("chat-file-{key}"));
        let tip = path.display().to_string();
        let placed = self.composing.placed.clone();
        let place = key.clone();
        div()
            .id(SharedString::from(format!("chat-file-{key}")))
            .relative()
            .child(
                canvas(
                    move |bounds, _, _| {
                        placed.borrow_mut().insert(place.clone(), bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .group(group.clone())
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(34.))
            .max_w(px(240.))
            .pl(px(8.))
            .pr(px(if removable.is_some() { 4. } else { 10. }))
            .rounded(px(9.))
            .border_1()
            .border_color(pal.input)
            .bg(pal.surface)
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(pal.hover))
            .tooltip(move |window, cx| ::ui::Tip::new(tip.clone()).build(window, cx))
            .child(::ui::Icon::new(icon(name, folder)).size(::ui::IconSize::Sm).color(pal.document_muted))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(15.))
                            .text_color(pal.document_foreground)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(name.to_owned()),
                    )
                    .child(div().text_size(px(11.)).line_height(px(13.)).text_color(pal.document_muted).whitespace_nowrap().child(detail)),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_attached(path.clone(), folder, cx)))
            .when_some(removable, |d, id| {
                d.child(
                    div()
                        .id(SharedString::from(format!("chat-file-remove-{key}")))
                        .flex_none()
                        .size(px(18.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.selected))
                        .child(::ui::Icon::new("x").size(::ui::IconSize::Xs).color(pal.document_muted))
                        .tooltip(|window, cx| ::ui::Tip::new("Remove").build(window, cx))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.remove_file(&id, cx);
                        })),
                )
            })
            .into_any_element()
    }

    fn detail(name: &str, size: u64, pages: Option<u32>, folder: bool) -> String {
        if folder {
            return "Folder".into();
        }
        let kind = name.rsplit_once('.').map(|(_, e)| e.to_ascii_uppercase()).unwrap_or_else(|| "File".into());
        match pages {
            Some(1) => format!("{kind} · 1 page"),
            Some(n) => format!("{kind} · {n} pages"),
            None => format!("{kind} · {}", size_label(size)),
        }
    }

    /// The composer's files, beside its images (T3's attachment strip).
    pub(super) fn draft_files_strip(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.composing.files.is_empty() {
            return None;
        }
        let mut strip = div().id("chat-draft-files").flex().flex_wrap().gap(px(6.)).px(px(12.)).pt(px(10.));
        for file in &self.composing.files {
            let detail = Self::detail(&file.name, file.size, file.pages, file.folder);
            strip = strip.child(self.attached_chip(
                file.id.clone(),
                &file.name,
                detail,
                file.path.clone(),
                file.folder,
                Some(file.id.clone()),
                pal,
                cx,
            ));
        }
        Some(strip.into_any_element())
    }

    /// A sent message's files, openable from the chat's folder.
    pub(super) fn message_files(&self, message: &ChatMessage, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let files = message.files.as_ref().filter(|f| !f.is_empty())?;
        let thread = self.thread.as_ref()?;
        let folder = self.hub.read(cx).service.store().files_dir(thread);
        let mut strip = div().flex().flex_wrap().justify_end().gap(px(6.)).mb(px(6.));
        for file in files {
            let path = file.folder.as_ref().map(PathBuf::from).unwrap_or_else(|| folder.join(&file.file));
            let detail = Self::detail(&file.name, file.size.max(0) as u64, file.pages, file.folder.is_some());
            strip = strip.child(self.attached_chip(
                format!("{}-{}", message.id, file.id),
                &file.name,
                detail,
                path,
                file.folder.is_some(),
                None,
                pal,
                cx,
            ));
        }
        Some(strip.into_any_element())
    }

    /// A message of files alone: each a `ui::FileCard` (T3 `1da41f949`),
    /// opening as its chip does.
    pub(super) fn message_file_cards(&self, message: &ChatMessage, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let files = message.files.as_ref().filter(|f| !f.is_empty())?;
        let thread = self.thread.as_ref()?;
        let folder = self.hub.read(cx).service.store().files_dir(thread);
        let mut cards = div().flex().flex_col().items_end().gap(px(6.));
        for file in files {
            let path = file.folder.as_ref().map(PathBuf::from).unwrap_or_else(|| folder.join(&file.file));
            let is_folder = file.folder.is_some();
            let detail = Self::detail(&file.name, file.size.max(0) as u64, file.pages, is_folder);
            let icon = if is_folder {
                "folder"
            } else if file.name.to_ascii_lowercase().ends_with(".pdf") {
                "file-text"
            } else {
                "file"
            };
            cards = cards.child(
                ::ui::FileCard::new(SharedString::from(format!("chat-file-card-{}-{}", message.id, file.id)), file.name.clone())
                    .detail(detail)
                    .icon(icon)
                    .fill(super::bubble(&pal))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_attached(path.clone(), is_folder, cx))),
            );
        }
        Some(cards.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{file_url, safe_name};
    use std::path::Path;

    #[test]
    fn names_and_urls() {
        assert_eq!(safe_name("a/b:c.pdf"), "a-b-c.pdf");
        assert_eq!(safe_name(".."), "file");
        assert_eq!(file_url(Path::new("/tmp/My Paper (v2).pdf")), "file:///tmp/My%20Paper%20%28v2%29.pdf");
    }
}
