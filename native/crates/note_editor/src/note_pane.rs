//! The note side of the prototype: a vault's Markdown files and an editor.
//!
//! The editor is the native live-preview editor (`editor`, prototype step 1).
//! Edits autosave like the Electron app (`src/workspace/autosave.ts`): 400 ms
//! after typing pauses, and at least every 2 s while typing continues.
//!
//! As the Electron note page does (`NoteDocument.tsx`), Live preview and
//! Reading view put only the body after valid frontmatter in the editor,
//! with the title and Properties above it (`crate::properties`); the pane
//! keeps the frontmatter text and joins the two to save. Invalid
//! frontmatter shows its warning over the whole note in source mode, and
//! Markdown source shows the whole note.

use crate::editor::{EditorEvent, NoteEditor, ViewMode};
use crate::properties::{NoteProperties, PropertiesEvent};
use gpui_kit::component::{
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};
use gpui_kit::*;
use note_model::frontmatter::{Frontmatter, inspect_frontmatter};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const SAVE_DEBOUNCE: Duration = Duration::from_millis(400);
const SAVE_MAX_WAIT: Duration = Duration::from_secs(2);

actions!(note_pane, [SaveNote]);

/// What the note pane asks the workspace to do.
pub enum NotePaneEvent {
    /// Open a web link in the browser pane.
    OpenUrl(String),
    /// Open a note (an absolute path): a followed link or mention. The
    /// workspace opens it in this pane's group, as the Electron app does;
    /// `offset` is a byte offset in the file to show, `fragment` a link's
    /// heading or `^id` block (`#` and all after it, `[[#Heading]]` naming
    /// this note).
    OpenNote { path: PathBuf, offset: Option<usize>, fragment: Option<String>, options: crate::host::LinkOptions },
    /// Go back (-1) or forward (1) in the pane group's history.
    Navigate(i32),
    /// Open where a followed link resolved to, as chat's links open
    /// (`PaneWorkspace::follow_destination`): a note, PDF, book or code
    /// file at the link's fragment, a page or picture in the browser, a
    /// sound, video or office file in the system's app.
    Follow { destination: vault_index::links::Destination, options: crate::host::LinkOptions },
    /// Show a vault path in Files (Reveal in Files, the note's or an applet's).
    Reveal(String),
    /// Reveal in Files or Finder the file a link in this note (`from`, its
    /// vault path) goes to (the link's right-click menu).
    /// A link's menu row, its target written in `from` (`file_actions::link_rows`).
    LinkAction { from: String, target: String, action: crate::file_actions::LinkAction },
    /// Delete note moved this vault path to the Trash: the workspace
    /// closes every tab showing it, as after Files' Move to Trash.
    Trashed(String),
    /// Committing the title renamed this note's file (vault paths, old to
    /// new): the workspace follows it as it follows a move in Files, so
    /// back and forward, other views of the note and hidden workspaces'
    /// tabs go to the new name.
    Renamed { from: String, to: String },
}

impl EventEmitter<NotePaneEvent> for NotePane {}

// What the Files explorer asks of the pane, beside its private state.
mod explorer_sync;

// What the pane workspace asks of it: shared drafts, positions, history.
mod workspace_bridge;

// Insert template (⌥⇧⌘T, `/template`), from the launcher's creation dialog.
mod template_insert;

// The Organize applets' edits to an open task note (`crate::organize::notes`).
mod organize_edit;

// Artboards and libraries shown in place of the editor (`crate::note_applet`).
mod applet_pane;

// Suggested title, tags and related notes (`crate::note_suggest`).
mod suggest_pane;
pub use workspace_bridge::{DraftState, NoteSnapshot};

/// The vault-relative paths of every note tab in a workspace, inactive tabs
/// too (`completionRanking`'s `open`): the workspace keeps it current, and
/// `[[` and `#` suggestions put these notes first.
pub type OpenNotes = std::rc::Rc<std::cell::RefCell<std::collections::HashSet<String>>>;

pub struct NotePane {
    focus_handle: FocusHandle,
    vault: PathBuf,
    /// The vault's index (`crate::index`): links, tags, the note catalog,
    /// mentions, and the changes on disk this pane follows.
    index: Entity<crate::index::IndexService>,
    open: Option<PathBuf>,
    editor: Entity<NoteEditor>,
    saved_text: String,
    status: SharedString,
    /// When the oldest unsaved edit was made, for the autosave's max wait.
    unsaved_since: Option<Instant>,
    save_task: Option<Task<()>>,
    /// The file's bytes as last read or written, to notice external edits.
    disk_text: String,
    /// The file uses CRLF line endings; the editor works in LF, and saves
    /// write CRLF back.
    crlf: bool,
    /// The file's new text can't be read (deleted, not UTF-8): saving stops
    /// until the user reloads or keeps their version. Every other change
    /// on disk merges into the draft (`crate::text_files`).
    unreadable: bool,
    /// The note's text CRDT, shared with every other view and writer of
    /// the file (`crate::text_files`).
    shared: Option<Entity<crate::text_files::TextFile>>,
    _shared: Option<Subscription>,
    /// "Keep my version" over an unreadable file: the next save writes
    /// without reading what's there.
    overwrite: bool,
    /// A rename running off the UI thread: saving waits for it.
    renaming: Option<Renaming>,
    /// The title and Properties, drawn above the editor's text.
    properties: Entity<NoteProperties>,
    /// The note's frontmatter (its text before the body, LF) while the
    /// editor holds only the body; empty when it holds the whole note.
    prefix: String,
    /// The view the actions menu chose (`mode` and `source`).
    view: ViewMode,
    /// Invalid frontmatter's message, while it shows.
    warning: Option<&'static str>,
    /// Linked and Unlinked mentions, drawn below the editor's text.
    mentions: crate::mentions::MentionsFeed,
    /// Whether the pane's group can go back and forward (`crate::workspace`).
    history: (bool, bool),
    /// The vault generation the pane was opened in (`crate::vaults`): once
    /// another vault opens, it neither saves nor follows changes.
    generation: u64,
    /// The applet showing an artboard or library note in place of the
    /// editor (`crate::note_applet`); the note's text is then its text.
    applet: Option<crate::note_applet::AppletBody>,
    _changes: Subscription,
}

impl NotePane {
    pub fn new(vault: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_at(vault, None, window, cx)
    }

    /// A pane opening `open` (an absolute path), or the vault's first note:
    /// each tab of the pane workspace (`crate::workspace`) is one.
    pub fn new_at(vault: PathBuf, open: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Redraw with a new theme or note font (`crate::appearance`).
        cx.observe_global::<crate::appearance::Appearance>(|_, cx| cx.notify()).detach();
        let index = crate::index::IndexService::of(&vault, cx);
        // External edits of the open note and changes to the vault's notes
        // arrive as the index's change events (until October 18, 2026 each
        // pane looked at the disk every 1.5 s).
        let changes = cx.subscribe(&index, |this, _, change: &Arc<vault_index::Change>, cx| this.index_changed(change, cx));
        let editor = cx.new(|cx| {
            let mut editor = NoteEditor::new(String::new(), cx);
            editor.record_text_edits();
            editor
        });
        cx.subscribe_in(&editor, window, |this, _, event: &EditorEvent, window, cx| match event {
            EditorEvent::Changed => {
                // Typing reaches the text CRDT as the editor's exact edits,
                // before anything lays the note out again.
                this.push_typing(cx);
                this.body_changed(cx);
                this.schedule_save(cx);
                // Views overlaying drafts on the index (Organize) look again.
                crate::index::DraftsChanged::bump(cx);
            }
            EditorEvent::OpenLink { target, .. } => this.follow_link(target, window, cx),
            // Notes draw no chips with buttons.
            EditorEvent::ChipAction { .. } => {}
            EditorEvent::LinkAction { target, action } => {
                let from = this.open.as_ref().map(|path| this.relative(path)).unwrap_or_default();
                cx.emit(NotePaneEvent::LinkAction { from, target: target.clone(), action: *action });
            }
            EditorEvent::Error(message) => {
                this.status = message.clone().into();
                cx.notify();
            }
            EditorEvent::NewDrawing { from, to } => this.new_drawing(*from, *to, cx),
            EditorEvent::NewScore { from, to } => this.new_score(*from, *to, cx),
            EditorEvent::NewArtboard { from, to } => this.new_artboard(*from, *to, cx),
        })
        .detach();
        let properties = cx.new(|cx| NoteProperties::new(window, cx));
        cx.subscribe_in(&properties, window, |this, _, event: &PropertiesEvent, window, cx| match event {
            PropertiesEvent::Change(header) => this.header_changed(header, cx),
            PropertiesEvent::Rename(title) => this.rename(title, window, cx),
            PropertiesEvent::ShowSource => this.set_view(ViewMode::Source, cx),
            PropertiesEvent::Follow(target) => this.follow_link(target, window, cx),
            PropertiesEvent::OpenUrl(url) => cx.emit(NotePaneEvent::OpenUrl(url.clone())),
            PropertiesEvent::Suggest => this.suggest(cx),
        })
        .detach();
        // The header draws inside the editor's element: a change to it alone
        // redraws through the editor.
        cx.observe(&properties, |this, _, cx| this.editor.update(cx, |_, cx| cx.notify())).detach();
        // The note's mentions, below its text (`crate::mentions`).
        let mentions = crate::mentions::MentionsFeed::new(vault.clone(), window, cx, |pane: &mut NotePane| &mut pane.mentions);
        cx.subscribe_in(&mentions.view, window, |this, _, event: &crate::mentions::MentionsEvent, window, cx| match event {
            crate::mentions::MentionsEvent::Open { path, offset, separate } => this.open_mention(path, *offset, *separate, window, cx),
        })
        .detach();
        cx.observe(&mentions.view, |this, _, cx| this.editor.update(cx, |editor, cx| editor.refresh_footer(cx))).detach();
        let generation = crate::vaults::generation();
        let mut this = Self {
            focus_handle: cx.focus_handle(),
            status: SharedString::default(),
            vault,
            index,
            open: None,
            editor,
            saved_text: String::new(),
            unsaved_since: None,
            save_task: None,
            disk_text: String::new(),
            crlf: false,
            unreadable: false,
            shared: None,
            _shared: None,
            overwrite: false,
            renaming: None,
            properties,
            prefix: String::new(),
            // `defaultMode`: the view a newly opened pane starts in.
            view: match crate::appearance::settings(cx).default_mode {
                note_model::settings::DefaultMode::Read => ViewMode::Reading,
                note_model::settings::DefaultMode::Write => ViewMode::Live,
            },
            warning: None,
            mentions,
            history: (false, false),
            generation,
            applet: None,
            _changes: changes,
        };
        // Vim mode: a second Escape leaves the text for the pane (§4.3).
        let focus = this.focus_handle.clone();
        this.editor.update(cx, |editor, _| editor.set_vim_escape_focus(focus));
        this.update_catalog(cx);
        // Opening a file indexes the tags itself.
        let first = || first_note(&this.vault, &this.index.read(cx).index.0);
        match open.or_else(first) {
            Some(first) => this.open_file(first, window, cx),
            None => this.index_tags(cx),
        }
        this
    }

    /// `/drawing`: a new drawing in the inbox, embedded in place of the command, opened beside
    /// (`NotePane.tsx`'s `createDrawing`).
    fn new_drawing(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let folder = crate::applet_notes::folder_setting(&crate::appearance::settings(cx).inbox, "");
        let now = chrono::Local::now().naive_local();
        let title = format!("Drawing {}", note_model::creation::moment::format(now, "YYYY-MM-DD HH.mm.ss"));
        match crate::applet_notes::create(&self.vault, &folder, &title, &crate::note_applet::template("drawing").unwrap_or_default(), now) {
            Ok(created) => {
                self.index.read(cx).index.touched([created.path.clone()]);
                let name = std::path::Path::new(&created.path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(title);
                self.editor.update(cx, |editor, cx| editor.replace_range(from, to, &format!("![[{name}]]"), cx));
                cx.emit(NotePaneEvent::OpenNote {
                    path: self.vault.join(&created.path),
                    offset: None,
                    fragment: None,
                    options: crate::host::LinkOptions { keep: true, background: false, side: true },
                });
            }
            Err(error) => {
                self.status = error.into();
                cx.notify();
            }
        }
    }

    /// `/music`: a new score in the Scores folder (docs/sheet-music.md),
    /// embedded in place of the command and edited there, in note input.
    fn new_score(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let now = chrono::Local::now().naive_local();
        let stem = format!("Score {}", note_model::creation::moment::format(now, "YYYY-MM-DD HH.mm.ss"));
        match score::files::create(&self.vault, &stem) {
            Ok(path) => {
                self.index.read(cx).index.touched([path.clone()]);
                // By its path: the index may not have the new file yet.
                self.editor.update(cx, |editor, cx| {
                    // On its own line, the caret below: the caret's line
                    // shows its source, and the score should show at once.
                    editor.replace_range(from, to, &format!("![[{path}]]\n"), cx);
                    editor.focus_live_score(&path, cx);
                });
            }
            Err(error) => {
                self.status = format!("Couldn't make a score: {error}").into();
                cx.notify();
            }
        }
    }

    /// `/artboard`: a new artboard in the Artboards folder, embedded in place
    /// of the command and opened beside (`createConfigured({ kind: 'artboard' })`).
    fn new_artboard(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let folder = crate::applet_notes::folder_setting(&crate::appearance::settings(cx).artboards_folder, "Artboards");
        let now = chrono::Local::now().naive_local();
        let title = crate::applet_notes::artboard_title(now);
        match crate::applet_notes::create(&self.vault, &folder, &title, &crate::note_applet::template("artboard").unwrap_or_default(), now)
        {
            Ok(created) => {
                self.index.read(cx).index.touched([created.path.clone()]);
                let name = std::path::Path::new(&created.path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(title);
                self.editor.update(cx, |editor, cx| editor.replace_range(from, to, &format!("![[{name}]]"), cx));
                cx.emit(NotePaneEvent::OpenNote {
                    path: self.vault.join(&created.path),
                    offset: None,
                    fragment: None,
                    options: crate::host::LinkOptions { keep: true, background: false, side: true },
                });
            }
            Err(error) => {
                self.status = error.into();
                cx.notify();
            }
        }
    }

    /// The tag catalog for `#` completion (the Electron app's
    /// `pageOptions`), from the vault index on a background thread.
    fn index_tags(&mut self, cx: &mut Context<Self>) {
        let index = self.index.read(cx).index.0.clone();
        let open = self.open.as_ref().map(|path| self.relative(path));
        let task = cx.background_executor().spawn(async move { index.page_options(open.as_deref()) });
        let (editor, properties) = (self.editor.clone(), self.properties.clone());
        cx.spawn(async move |_, cx| {
            let (tags, ranking) = task.await;
            let created = ranking.created.clone();
            let _ = cx.update(|cx| {
                properties.update(cx, |properties, _| properties.set_tags(tags.clone(), ranking));
                editor.update(cx, |editor, _| editor.set_tags(tags, created));
            });
        })
        .detach();
    }

    /// What the vault index reported: the open note changed on disk, the
    /// vault's notes changed (the catalog, tags and links follow).
    fn index_changed(&mut self, change: &vault_index::Change, cx: &mut Context<Self>) {
        if crate::vaults::generation() != self.generation {
            return;
        }
        if let Some(open) = &self.open {
            let relative = self.relative(open);
            if change.changed.contains(&relative) || change.removed.contains(&relative) {
                self.check_disk(cx);
            }
        }
        if change.initial || change.structure {
            self.update_catalog(cx);
        }
        if change.initial || change.resolver || !change.changed.is_empty() || !change.removed.is_empty() {
            self.index_tags(cx);
        }
    }

    /// The workspace's open notes, for ranking suggestions.
    pub fn set_open_notes(&mut self, open: OpenNotes, cx: &mut Context<Self>) {
        self.properties.update(cx, |properties, _| properties.set_open_notes(open.clone()));
        self.editor.update(cx, |editor, _| editor.set_open_notes(open));
    }

    /// Opens a note by path, for verification runs.
    pub fn open_for_test(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_file(path, window, cx);
    }

    fn open_file(&mut self, path: PathBuf, _window: &mut Window, cx: &mut Context<Self>) {
        self.save_now(cx);
        match std::fs::read_to_string(&path) {
            Ok(raw) => {
                self.crlf = raw.contains("\r\n");
                let text = raw.replace("\r\n", "\n");
                self.disk_text = raw;
                self.unreadable = false;
                let (vault, note) = (self.vault.clone(), self.relative(&path));
                self.editor.update(cx, |editor, _| editor.set_media_source(vault, note));
                self.status = SharedString::default();
                // Another view or writer may have the file open, with
                // unsaved edits: this view shows that draft, the disk's
                // text merged in.
                let shared = crate::text_files::TextFile::open(&path, &text, cx);
                let draft = shared.read(cx).text().to_owned();
                self.share(shared, cx);
                // Suggestions were for the note shown before.
                if self.open.as_ref() != Some(&path) {
                    self.properties.update(cx, |properties, cx| properties.clear_suggestions(cx));
                }
                self.open = Some(path);
                self.layout(&draft, true, cx);
                self.saved_text = text;
                if draft != self.saved_text {
                    self.schedule_save(cx);
                }
                self.index_tags(cx);
                let target = self.open.as_ref().map(|path| self.relative(path));
                self.mentions.open(target, _window, cx, |pane| &mut pane.mentions);
            }
            Err(error) => self.status = format!("Cannot open {}: {error}", path.display()).into(),
        }
        cx.notify();
    }

    fn save(&mut self, _: &SaveNote, _: &mut Window, cx: &mut Context<Self>) {
        self.save_now(cx);
    }

    /// Debounced autosave, as `autosave.ts`: 400 ms after the last edit, but
    /// no later than 2 s after the first unsaved one.
    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let since = *self.unsaved_since.get_or_insert(now);
        let delay = SAVE_DEBOUNCE.min(SAVE_MAX_WAIT.saturating_sub(now - since));
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| this.save_now(cx));
        }));
        cx.notify();
    }

    /// Writes the note if it has unsaved changes.
    fn save_now(&mut self, cx: &mut Context<Self>) {
        self.commit_applet(cx);
        self.save_task = None;
        self.unsaved_since = None;
        let Some(path) = self.open.clone() else {
            return;
        };
        let mut text = self.text(cx);
        self.check_shared(&text, cx);
        if text == self.saved_text || self.unreadable {
            return;
        }
        // Opened in a vault that has since been switched away from (its
        // edits were saved before the switch): write nothing more there.
        if self.generation != crate::vaults::generation() {
            log::warn!("note: not saving {}: another vault is open", path.display());
            return;
        }
        // A change made on disk since we last read or wrote merges into the
        // draft first, and the merged text is what's written: nothing on
        // either side is overwritten (docs/note-merging.md).
        if self.renaming.is_none() && !std::mem::take(&mut self.overwrite) {
            match read_text(&path) {
                Ok(raw) if raw != self.disk_text => {
                    self.merge_disk(raw, cx);
                    text = self.text(cx);
                    if text == self.saved_text {
                        return;
                    }
                }
                // Deleted: saving brings it back.
                Ok(_) | Err(Unreadable::Deleted) => {}
                Err(problem) => return self.mark_unreadable(problem, cx),
            }
        }
        let encoded = if self.crlf { text.replace('\n', "\r\n") } else { text.clone() };
        if let Some(renaming) = &mut self.renaming {
            // The file is moving: `finish_rename` saves to its new path.
            renaming.pending = Some(encoded);
            return;
        }
        let mark = self.shared.as_ref().map(|shared| shared.read(cx).mark());
        match std::fs::write(&path, &encoded) {
            Ok(()) => {
                self.disk_text = encoded;
                if let (Some(shared), Some(mark)) = (&self.shared, mark) {
                    shared.update(cx, |file, _| file.saved(mark, &text));
                }
                self.saved_text = text;
                crate::index::DraftsChanged::bump(cx);
                self.mentions.saved(self.relative(&path), self.disk_text.clone(), cx, |pane| &mut pane.mentions);
                self.status = SharedString::default();
            }
            Err(error) => self.status = format!("Cannot save: {error}").into(),
        }
        cx.notify();
    }

    /// "Delete note": asks as `editor:confirm-delete` does, then moves the
    /// note to the system Trash (`deleteNote`).
    fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.open.clone() else { return };
        let relative = self.relative(&path);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let pane = cx.entity();
        // Cancel is the default button (the explorer's dialog).
        let detail = format!("{relative}\n\nYou can restore this file from the system Trash.");
        crate::file_actions::trash_dialog(window, cx, format!("Move “{name}” to Trash?"), detail, move |_, cx| {
            pane.update(cx, |pane, cx| pane.delete_open(cx));
        });
    }

    /// "Copy path": the open note's vault-relative or absolute path.
    fn copy_path(&mut self, absolute: bool, cx: &mut Context<Self>) {
        let Some(path) = self.open.as_ref() else { return };
        let text = if absolute { path.to_string_lossy().into_owned() } else { self.relative(path) };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    /// "Reveal in Files": opens Files with the note selected.
    fn reveal_in_files(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.open.as_ref() else { return };
        cx.emit(NotePaneEvent::Reveal(self.relative(path)));
    }

    fn delete_open(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.open.clone() else { return };
        self.save_now(cx);
        if self.dirty(cx) {
            self.status = "This note could not be saved. Resolve the save error before deleting it.".into();
            cx.notify();
            return;
        }
        if let Err(error) = trash(&path) {
            self.status = format!("Cannot move to Trash: {error}").into();
            cx.notify();
            return;
        }
        let relative = self.relative(&path).replace('\\', "/");
        self.index.read(cx).index.touched([relative.clone()]);
        self.open = None;
        self.shared = None;
        self._shared = None;
        self.status = SharedString::default();
        self.saved_text.clear();
        self.disk_text.clear();
        self.editor.update(cx, |editor, cx| editor.set_text(String::new(), cx));
        // The workspace closes this tab and any other showing the note.
        // (Until October 22, 2026 the view opened the nearest note in path
        // order instead, one the user hadn't asked for.)
        cx.emit(NotePaneEvent::Trashed(relative));
        cx.notify();
    }

    /// Picks up a change on disk: it merges into the draft, unsaved edits
    /// and all (docs/note-merging.md). Only a file whose new text can't be
    /// read stops saving, with the banner.
    fn check_disk(&mut self, cx: &mut Context<Self>) {
        // A rename moves and rewrites the file; `finish_rename` reads it.
        if self.renaming.is_some() {
            return;
        }
        let Some(path) = self.open.clone() else { return };
        match read_text(&path) {
            Ok(raw) if raw != self.disk_text => {
                self.commit_applet(cx);
                self.merge_disk(raw, cx);
            }
            Ok(_) => {}
            // Files' change handling marks a deleted note (`files_changed`).
            Err(Unreadable::Deleted) => {}
            Err(problem) => self.mark_unreadable(problem, cx),
        }
    }

    /// The file now holds `raw`: its changes merge with the draft's unsaved
    /// edits in the note's text CRDT, every view shows the result (caret and
    /// undo kept), and a draft that still differs from the file saves as
    /// typing does.
    fn merge_disk(&mut self, raw: String, cx: &mut Context<Self>) {
        self.crlf = raw.contains("\r\n");
        let text = raw.replace("\r\n", "\n");
        let id = cx.entity_id();
        let draft = match &self.shared {
            // A drawing, artboard or library merges by record
            // (`TextFile::ingest`, docs/note-merging.md → Structured notes).
            Some(shared) => shared.update(cx, |file, cx| {
                file.ingest(&text, Some(id), cx);
                file.text().to_owned()
            }),
            None => text.clone(),
        };
        self.disk_text = raw;
        self.saved_text = text;
        if self.unreadable {
            self.unreadable = false;
            self.status = SharedString::default();
        }
        if !self.shows(&draft, cx) {
            self.layout(&draft, false, cx);
        }
        if draft != self.saved_text {
            self.schedule_save(cx);
        }
        crate::index::DraftsChanged::bump(cx);
        cx.notify();
    }

    /// The file's new text can't be read: the draft is kept, unsaved, and
    /// the banner says why.
    fn mark_unreadable(&mut self, problem: Unreadable, cx: &mut Context<Self>) {
        let name = self.open.as_ref().map(|path| self.relative(path)).unwrap_or_default();
        self.unreadable = true;
        self.status = problem.message(&name).into();
        cx.notify();
    }

    /// The banner's "Reload from disk": the draft becomes the file's text.
    fn resolve_reload(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.open.clone() else { return };
        let raw = match read_text(&path) {
            Ok(raw) => raw,
            Err(problem) => return self.mark_unreadable(problem, cx),
        };
        self.crlf = raw.contains("\r\n");
        let text = raw.replace("\r\n", "\n");
        if let Some(shared) = &self.shared {
            let id = cx.entity_id();
            shared.update(cx, |file, cx| file.force(&text, &text, Some(id), cx));
        }
        self.layout(&text, false, cx);
        self.saved_text = text;
        self.disk_text = raw;
        self.unreadable = false;
        self.status = SharedString::default();
        cx.notify();
    }

    /// The banner's "Keep my version": the draft is written over whatever
    /// is (or isn't) there.
    fn resolve_keep_mine(&mut self, cx: &mut Context<Self>) {
        self.unreadable = false;
        self.overwrite = true;
        self.status = SharedString::default();
        self.save_now(cx);
    }

    /// Follows a clicked link as the Electron app does (`vault.link`): the
    /// vault index resolves it (`resolveLink`'s rules: the page resolver
    /// for wiki links, then path candidates, unique suffixes and file
    /// names), and the workspace opens it as chat's links open
    /// (`follow_destination`): notes, PDFs, books and code files in their
    /// applets, web links, pages and pictures in the browser, sound, video
    /// and office files in the system's app. An unresolved
    /// wiki or tag link creates its page in the inbox (`createReferencedPage`);
    /// an ambiguous one says so. Before the index's first scan the answer
    /// waits for it (briefly) off the UI thread, so a link never creates a
    /// note that exists.
    fn follow_link(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.open.as_ref().map(|path| self.relative(path)).unwrap_or_default();
        let options = crate::host::LinkOptions::from_modifiers(window.modifiers());
        let index = self.index.read(cx).index.0.clone();
        let raw = target.to_owned();
        // Off the UI thread, which never waits on the index (resolution
        // itself takes microseconds).
        let task = cx.background_executor().spawn(async move { index.link(&from, &raw).map_err(|e| (e, raw)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(destination) => this.open_destination(Ok(destination), "", options, cx),
                Err((error, raw)) => this.open_destination(Err(error), &raw, options, cx),
            });
        })
        .detach();
    }

    fn open_destination(
        &mut self,
        result: Result<vault_index::links::Destination, vault_index::links::LinkError>,
        raw: &str,
        options: crate::host::LinkOptions,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(destination) => cx.emit(NotePaneEvent::Follow { destination, options }),
            Err(error) if error.code == "NOT_FOUND" && self.index.read(cx).ready() => {
                match crate::index::create_referenced_page(&self.vault, raw) {
                    Ok(Some(created)) => {
                        self.index.read(cx).index.touched([self.relative(&created)]);
                        cx.emit(NotePaneEvent::OpenNote {
                            path: created,
                            offset: None,
                            fragment: None,
                            options: crate::host::LinkOptions { keep: true, ..options },
                        });
                    }
                    Ok(None) => {
                        self.status = error.message.into();
                        cx.notify();
                    }
                    Err(message) => {
                        self.status = message.into();
                        cx.notify();
                    }
                }
            }
            Err(error) => {
                self.status = error.message.into();
                cx.notify();
            }
        }
    }

    /// Follows a link as a click does, for verification runs.
    pub fn follow_for_test(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_link(target, window, cx);
    }

    /// The status line (a link's error, a save's), for verification runs.
    pub fn status_for_test(&self) -> SharedString {
        self.status.clone()
    }

    /// The title and Properties, for verification runs.
    pub fn properties(&self) -> Entity<NoteProperties> {
        self.properties.clone()
    }

    /// Switches the view, as the actions menu does, for verification runs.
    pub fn set_view_for_test(&mut self, view: ViewMode, cx: &mut Context<Self>) {
        self.set_view(view, cx);
    }

    /// The open note's path, for verification runs.
    pub fn open_path(&self) -> Option<PathBuf> {
        self.open.clone()
    }

    /// The shared text (`text_crdt`) behind the note, for checks.
    pub fn shared_text_for_test(&self, cx: &App) -> Option<String> {
        self.shared.as_ref().map(|shared| shared.read(cx).text().to_owned())
    }

    /// The note editor, for verification runs.
    pub fn editor(&self) -> Entity<NoteEditor> {
        self.editor.clone()
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.vault).unwrap_or(path).display().to_string()
    }

    fn dirty(&self, cx: &App) -> bool {
        self.open.is_some() && self.text(cx) != self.saved_text
    }

    /// The whole note as edited (frontmatter and body) and whether it has
    /// unsaved edits, for chat's live references; `None` without a note.
    pub fn chat_text(&self, cx: &App) -> Option<(String, bool)> {
        self.open.as_ref()?;
        Some((self.text(cx), self.dirty(cx)))
    }

    /// The editor's selection as offsets in the whole note, with the note
    /// (for ⌘L); `None` when nothing is selected.
    pub fn chat_selection(&self, cx: &App) -> Option<(String, usize, usize)> {
        if self.applet.is_some() {
            return None;
        }
        let selection = self.editor.read(cx).selection();
        let (from, to) = (selection.anchor.min(selection.head) as usize, selection.anchor.max(selection.head) as usize);
        if from == to {
            return None;
        }
        let (text, _) = self.chat_text(cx)?;
        let offset = self.prefix.len();
        Some((text, from + offset, to + offset))
    }

    pub fn title(&self, cx: &App) -> SharedString {
        let name = self
            .open
            .as_ref()
            .and_then(|path| path.file_stem())
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| "Notes".to_string());
        if self.dirty(cx) { format!("{name} •").into() } else { name.into() }
    }
}

/// `VaultError` messages from `electron/vault-rename.ts`.
const RENAME_BUSY: &str = "This note is being renamed. Try again in a moment.";

/// A rename in progress (`NotePane::rename`).
struct Renaming {
    /// What saving asked to write while it ran (the file's text, encoded).
    pending: Option<String>,
}

/// A checked rename, run off the UI thread.
struct RenamePlan {
    root: PathBuf,
    index: vault_index::VaultIndex,
    from_path: PathBuf,
    to_path: PathBuf,
    /// Vault-relative.
    from: String,
    to: String,
    case_only: bool,
}

impl RenamePlan {
    /// Rewrites the links to the note, then moves it: the linking notes
    /// come from the vault index's link targets (only they are read),
    /// resolved as `moveFile` resolves them. Returns each rewritten note's
    /// path and text before and after.
    fn run(&self) -> Result<Vec<(String, String, String)>, String> {
        let RenamePlan { root, index, from_path, to_path, from, to, case_only } = self;
        let paths = std::collections::HashMap::from([(from.clone(), to.clone())]);
        let source = match index.rename_candidates(&paths) {
            Some(candidates) => vault_ops::links::LinkSource { resolver: index.rename_resolver(), candidates },
            None => vault_ops::links::scan_source(root, &paths),
        };
        let read = |note: &str| vault_ops::links::read_note(root, note);
        let mut changes: Vec<(String, String, String)> =
            vault_ops::links::plan_rewrites(root, &source, &read, &paths, false, vault_ops::links::Rebase::AcrossFolders)?
                .into_iter()
                .map(|r| (r.note, r.before, r.after))
                .collect();
        // Check the whole plan before changing any file. A note changed
        // since it was planned keeps that change: the link rewrite merges
        // into its new text (the text CRDT's rule, `text_crdt::merge3`).
        // Only one that can't be read any more stops the rename.
        for (file, before, after) in &mut changes {
            let Ok(current) = std::fs::read_to_string(root.join(&*file)) else { return Err(RENAME_CONFLICT.into()) };
            if current != *before {
                *after = text_crdt::merge3(before, after, &current);
                *before = current;
            }
        }
        let mut written: Vec<(String, String, String)> = Vec::new();
        let result = (|| -> Result<(), String> {
            for (file, before, after) in &changes {
                std::fs::write(root.join(file), after).map_err(|e| format!("Rename failed: {e}"))?;
                written.push((file.clone(), before.clone(), after.clone()));
            }
            if *case_only {
                std::fs::rename(from_path, to_path).map_err(|e| format!("Rename failed: {e}"))?;
            } else {
                // `link()` reserves the destination exclusively; `rename()`
                // alone could replace a file that appeared meanwhile.
                std::fs::hard_link(from_path, to_path).map_err(|error| {
                    if error.kind() == std::io::ErrorKind::AlreadyExists {
                        RENAME_EXISTS.to_owned()
                    } else {
                        format!("Rename failed: {error}")
                    }
                })?;
                if let Err(error) = std::fs::remove_file(from_path) {
                    let _ = std::fs::remove_file(to_path);
                    return Err(format!("Rename failed: {error}"));
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            // Restore the link rewrites, never overwriting a newer change.
            let mut failures = Vec::new();
            for (file, before, after) in written.iter().rev() {
                let path = root.join(file);
                if std::fs::read_to_string(&path).ok().as_deref() == Some(after.as_str()) {
                    if std::fs::write(&path, before).is_err() {
                        failures.push(file.clone());
                    }
                } else {
                    failures.push(file.clone());
                }
            }
            if !failures.is_empty() {
                return Err(format!(
                    "Rename failed. External changes prevented restoring links in: {}. Review these notes; no external content was overwritten.",
                    failures.join(", ")
                ));
            }
            return Err(error);
        }
        Ok(changes)
    }
}

const RENAME_EXISTS: &str = "A file with this name already exists in this folder. Choose another name.";
const RENAME_UNSAVED: &str = "This note couldn’t be saved, so it can’t be renamed yet. Your edits are still here.";
const RENAME_CONFLICT: &str = "A linking note can’t be read any more, so its links weren’t rewritten. Your edits are still here.";

impl NotePane {
    /// The whole note: the frontmatter the pane holds and the editor's text
    /// (or an applet's text, `crate::note_applet`).
    fn text(&self, cx: &App) -> String {
        if let Some(applet) = &self.applet {
            return applet.text.clone();
        }
        let body = self.editor.read(cx).text();
        if self.prefix.is_empty() { body.to_owned() } else { format!("{}{body}", self.prefix) }
    }

    fn title_text(&self) -> String {
        self.open.as_ref().and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default()
    }

    /// Puts `text` (the whole note, LF) into the editor and the header as
    /// `NoteDocument` shows it. `open` replaces the editor's text and
    /// history; otherwise the change applies as an external edit, which
    /// keeps the caret and undo history (a frontmatter-only change leaves
    /// the editor untouched).
    fn layout(&mut self, text: &str, open: bool, cx: &mut Context<Self>) {
        // Artboards and libraries show in their applet (`crate::note_applet`);
        // the editor then holds nothing, so source view starts afresh.
        if self.layout_applet(text, cx) {
            if open {
                self.editor.update(cx, |editor, cx| editor.set_text(String::new(), cx));
            }
            return;
        }
        let frontmatter = inspect_frontmatter(text);
        let (body_start, warning) = match (&frontmatter, self.view) {
            (_, ViewMode::Source) => (0, None),
            (Frontmatter::Invalid { message }, _) => (0, Some(*message)),
            (Frontmatter::Valid { body_start, .. }, _) => (*body_start, None),
            (Frontmatter::None, _) => (0, None),
        };
        // `source && mode === 'write'` and invalid frontmatter both edit the
        // whole note as source.
        let mode = if warning.is_some() { ViewMode::Source } else { self.view };
        self.prefix = text[..body_start].to_owned();
        self.warning = warning;
        let body = text[body_start..].to_owned();
        let header = (self.view != ViewMode::Source).then(|| AnyView::from(self.properties.clone()));
        let footer = self.open.is_some().then(|| AnyView::from(self.mentions.view.clone()));
        // Vim's `:e`, `:r` and global marks: the file, and its lines before
        // the editor's text.
        let (vim_file, lines_before) = (self.open.clone(), self.prefix.matches('\n').count());
        self.editor.update(cx, |editor, cx| {
            editor.set_vim_file(vim_file, lines_before);
            if open {
                editor.set_text(body, cx);
            } else if editor.text() != body {
                editor.apply_external(&body, cx);
            }
            editor.set_mode(mode, cx);
            editor.set_title(None, cx);
            editor.set_header(header, cx);
            editor.set_footer(footer, cx);
        });
        let (title, prefix) = (self.title_text(), self.prefix.clone());
        let editable = mode == ViewMode::Live;
        self.properties.update(cx, |properties, cx| properties.set_note(&title, &prefix, editable, warning, cx));
        // The editor now shows `text` whole; its caller tells the shared
        // text about it (or it came from there).
        self.editor.update(cx, |editor, _| {
            editor.take_text_edits();
        });
        cx.notify();
    }

    /// Holds the file's shared text and follows its changes.
    fn share(&mut self, shared: Entity<crate::text_files::TextFile>, cx: &mut Context<Self>) {
        if self.shared.as_ref() == Some(&shared) {
            return;
        }
        self._shared = Some(
            cx.subscribe(&shared, |this, shared, event: &crate::text_files::TextFileChanged, cx| this.shared_changed(shared, event, cx)),
        );
        self.shared = Some(shared);
    }

    /// Another view's typing, a code document's, or a writer's change to
    /// the open draft: this view shows it, outside its undo history with
    /// the caret kept. A writer's change saves as typing does (another
    /// view's typing is saved by that view).
    fn shared_changed(
        &mut self,
        shared: Entity<crate::text_files::TextFile>,
        event: &crate::text_files::TextFileChanged,
        cx: &mut Context<Self>,
    ) {
        if event.from == Some(cx.entity_id()) || self.shared.as_ref() != Some(&shared) {
            return;
        }
        let draft = shared.read(cx).text().to_owned();
        if self.shows(&draft, cx) {
            return;
        }
        self.layout(&draft, false, cx);
        if event.from.is_none() && draft != self.saved_text {
            self.schedule_save(cx);
        }
        crate::index::DraftsChanged::bump(cx);
    }

    /// Whether the view's text is `text`, without building it.
    fn shows(&self, text: &str, cx: &App) -> bool {
        if let Some(applet) = &self.applet {
            return applet.text == text;
        }
        let body = self.editor.read(cx).text();
        text.len() == self.prefix.len() + body.len() && text.starts_with(self.prefix.as_str()) && &text[self.prefix.len()..] == body
    }

    /// Typing: the editor's exact edits go to the shared text, offset by
    /// the frontmatter the pane holds, each with its undo history step: an
    /// undo or redo flips the ops of the steps it takes back (the CRDT's own
    /// undo) instead of making new ones. When the edits can't be known, or
    /// don't add up to the view's text, the text is diffed instead. A flip
    /// that comes out differently from the editor's own undo (another view
    /// typed inside the text it takes back) is shown as the CRDT has it,
    /// outside the undo history.
    fn push_typing(&mut self, cx: &mut Context<Self>) {
        let edits = self.editor.update(cx, |editor, _| editor.take_text_edits());
        let Some(shared) = self.shared.clone() else { return };
        if self.applet.is_some() {
            return;
        }
        let id = cx.entity_id();
        let offset = self.prefix.len();
        let expected = offset + self.editor.read(cx).text().len();
        if let crate::editor::model::TextEdits::On(groups) = edits {
            let undoing = groups.iter().any(|g| matches!(g.step, editor_core::HistoryStep::Undo(_) | editor_core::HistoryStep::Redo(_)));
            let groups: Vec<crate::text_files::StepEdit> = groups
                .into_iter()
                .map(|group| crate::text_files::StepEdit {
                    edits: group
                        .edits
                        .into_iter()
                        .map(|e| text_crdt::Edit { start: e.start + offset, end: e.end + offset, text: e.text })
                        .collect(),
                    step: group.step,
                })
                .collect();
            let fits = shared.update(cx, |file, cx| {
                if !groups.is_empty() {
                    file.edit_steps(groups, id, cx);
                }
                file.text().len() == expected
            });
            if undoing {
                let text = shared.read(cx).text().to_owned();
                if !self.shows(&text, cx) {
                    self.layout(&text, false, cx);
                }
                return;
            }
            if fits {
                return;
            }
            log::warn!("note: the editor's edits didn't add up to its text; diffing instead");
        }
        self.push_text(cx);
    }

    /// The view's whole text changed outside typing (Properties, an applet,
    /// an Organize or agent edit): the shared text takes it, diffed.
    fn push_text(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, _| {
            editor.take_text_edits();
        });
        let Some(shared) = self.shared.clone() else { return };
        let text = self.text(cx);
        let id = cx.entity_id();
        shared.update(cx, |file, cx| {
            if file.text() != text {
                file.edit_text(&text, Some(id), cx);
            }
        });
    }

    /// Before saving: the shared text must be this view's. A difference is
    /// a missed edit, repaired by diffing.
    fn check_shared(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(shared) = self.shared.clone()
            && shared.read(cx).text() != text
        {
            log::warn!("note: the shared text missed an edit; diffing it in");
            let id = cx.entity_id();
            shared.update(cx, |file, cx| file.edit_text(text, Some(id), cx));
        }
    }

    /// The editor's text changed: frontmatter typed at the top of the note,
    /// or a fix to invalid frontmatter, changes what the editor shows.
    fn body_changed(&mut self, cx: &mut Context<Self>) {
        let reconsider = self.warning.is_some()
            || (self.view != ViewMode::Source && self.prefix.is_empty() && self.editor.read(cx).text().starts_with("---"))
            || (self.view != ViewMode::Source && self.editor.read(cx).text().starts_with("\u{FEFF}---"));
        if reconsider {
            let text = self.text(cx);
            let changes = match inspect_frontmatter(&text) {
                Frontmatter::None => self.warning.is_some(),
                Frontmatter::Invalid { message } => self.warning != Some(message),
                Frontmatter::Valid { .. } => true,
            };
            if changes {
                self.layout(&text, false, cx);
            }
        }
    }

    /// A property edit: the new frontmatter, before the unchanged body.
    fn header_changed(&mut self, header: &str, cx: &mut Context<Self>) {
        let body = self.editor.read(cx).text().to_owned();
        let text = format!("{header}{body}");
        self.layout(&text, false, cx);
        self.push_text(cx);
        self.schedule_save(cx);
        crate::index::DraftsChanged::bump(cx);
    }

    /// The actions menu's View choice, or "Edit properties in source".
    fn set_view(&mut self, view: ViewMode, cx: &mut Context<Self>) {
        if self.view == view {
            return;
        }
        self.commit_applet(cx);
        let text = self.text(cx);
        self.view = view;
        self.layout(&text, false, cx);
    }

    /// The vault's notes, for `[[` completion, embeds and Properties.
    /// Built off the UI thread from the vault index, once per catalog and
    /// shared by every pane (`crate::index::note_catalog`).
    fn update_catalog(&mut self, cx: &mut Context<Self>) {
        let index = self.index.read(cx).index.0.clone();
        let task = cx.background_executor().spawn(async move { crate::index::note_catalog(&index) });
        let (editor, properties) = (self.editor.clone(), self.properties.clone());
        cx.spawn(async move |_, cx| {
            let crate::index::NoteCatalog { paths, lookup, wiki } = task.await;
            let _ = cx.update(|cx| {
                properties.update(cx, |properties, _| properties.set_wiki_files(wiki.clone()));
                editor.update(cx, |editor, _| {
                    editor.set_shared_media_paths(paths, lookup);
                    editor.set_wiki_files(wiki);
                });
            });
        })
        .detach();
    }

    /// Renames the open note's file and rewrites the links to it across the
    /// vault, as `renameNote` and `moveFile` (`electron/vault-rename.ts`)
    /// do: the plan is checked before any file changes, link rewrites are
    /// written before the move, and a failure restores what was written.
    ///
    /// The title commits when the field loses focus, usually to a click in
    /// the text, so the user is typing while it runs: finding the linking
    /// notes, planning and writing run off the UI thread (October 28, 2026;
    /// on the UI thread a note with 303 backlinks froze typing for 70 ms).
    /// Until it finishes the pane neither saves to nor reloads from the old
    /// path; edits made meanwhile are saved to the new one.
    fn rename(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        let plan = match self.prepare_rename(title, cx) {
            Ok(Some(plan)) => plan,
            Ok(None) => return self.properties.update(cx, |properties, cx| properties.reset_title(cx)),
            Err(message) => return self.properties.update(cx, |properties, cx| properties.rename_failed(message, cx)),
        };
        self.renaming = Some(Renaming { pending: None });
        let task = cx.background_executor().spawn(async move {
            let started = Instant::now();
            let result = plan.run();
            (plan, result, started.elapsed())
        });
        cx.spawn_in(window, async move |this, cx| {
            let (plan, result, took) = task.await;
            let _ = this.update_in(cx, |this, window, cx| this.finish_rename(plan, result, took, window, cx));
        })
        .detach();
    }

    /// Renames as committing the title field does (verification runs).
    pub fn rename_for_test(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.rename(title, window, cx);
    }

    /// Whether a rename is still running (verification runs).
    pub fn renaming_for_test(&self) -> bool {
        self.renaming.is_some()
    }

    /// The checks that need the pane, on the UI thread: the name, unsaved
    /// edits saved first, and the destination free.
    fn prepare_rename(&mut self, title: &str, cx: &mut Context<Self>) -> Result<Option<RenamePlan>, String> {
        use note_model::rename::rename_title;
        if self.renaming.is_some() {
            return Err(RENAME_BUSY.into());
        }
        let Some(from_path) = self.open.clone() else { return Err("No note is open.".into()) };
        let name = rename_title(title)?;
        let extension = from_path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "md".into());
        let to_path = from_path.with_file_name(format!("{name}.{extension}"));
        if to_path == from_path {
            return Ok(None);
        }
        // Unsaved edits are saved first (`requireDraft`); a file that can't
        // be read or written stops it.
        self.save_now(cx);
        if self.unreadable || self.text(cx) != self.saved_text {
            return Err(RENAME_UNSAVED.into());
        }
        let root = self.vault.clone();
        let relative = |path: &Path| path.strip_prefix(&root).unwrap_or(path).to_string_lossy().replace('\\', "/");
        let (from, to) = (relative(&from_path), relative(&to_path));
        // Permit a spelling-only rename on case-insensitive volumes, never
        // replace another file.
        let case_only = from.to_lowercase() == to.to_lowercase();
        if let Ok(target) = std::fs::symlink_metadata(&to_path) {
            let same = std::fs::metadata(&from_path).is_ok_and(|source| {
                use std::os::unix::fs::MetadataExt as _;
                source.ino() == target.ino() && source.dev() == target.dev()
            });
            let listed = std::fs::read_dir(to_path.parent().unwrap_or(&root))
                .map(|entries| entries.flatten().any(|e| e.file_name().to_string_lossy() == format!("{name}.{extension}")))
                .unwrap_or(false);
            if !(same && case_only && !listed) {
                return Err(RENAME_EXISTS.into());
            }
        }
        let index = self.index.read(cx).index.0.clone();
        Ok(Some(RenamePlan { root, index, from_path, to_path, from, to, case_only }))
    }

    /// The rename is done (or failed): the index follows the move and the
    /// rewritten notes, and the pane follows the file if it still shows it.
    fn finish_rename(
        &mut self,
        plan: RenamePlan,
        result: Result<Vec<(String, String, String)>, String>,
        took: std::time::Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = self.renaming.take().and_then(|renaming| renaming.pending);
        let changes = match result {
            Ok(changes) => changes,
            Err(message) => {
                self.properties.update(cx, |properties, cx| properties.rename_failed(message, cx));
                // Edits made meanwhile go to the file that's still there.
                if pending.is_some() || self.open.as_ref() == Some(&plan.from_path) {
                    self.save_now(cx);
                }
                return;
            }
        };
        let RenamePlan { index, from, to, to_path, from_path, .. } = plan;
        log::info!(
            "note: renamed {from} to {to}, {} links rewritten, in {:.1} ms (off the UI thread)",
            changes.len(),
            took.as_secs_f64() * 1000.
        );
        index.moved(&[(from.clone(), to.clone())]);
        crate::text_files::TextFile::moved(&from_path, &to_path, cx);
        index.touched(changes.iter().map(|(file, _, _)| if *file == from { to.clone() } else { file.clone() }));
        cx.emit(NotePaneEvent::Renamed { from: from.clone(), to: to.clone() });
        if self.open.as_ref() != Some(&from_path) {
            // The pane moved on meanwhile: what it saved for this note goes
            // to its new file, unless that changed since the move.
            if let Some(text) = pending {
                let expected = changes.iter().find(|(file, _, _)| *file == from).map(|(_, _, after)| after.clone());
                let disk = std::fs::read_to_string(&to_path).ok();
                if expected.is_none() || disk == expected {
                    if let Err(error) = std::fs::write(&to_path, text) {
                        log::warn!("note: cannot save the edits made while renaming to {to}: {error}");
                    }
                    index.touched([to.clone()]);
                } else {
                    log::warn!("note: {to} changed during the rename; the edits made meanwhile were not saved");
                }
            }
            return;
        }
        self.open = Some(to_path.clone());
        // The title field shows the new name, however the rename was asked for.
        let title = self.title_text();
        self.properties.update(cx, |properties, cx| properties.renamed(&title, cx));
        let (vault, note) = (self.vault.clone(), self.relative(&to_path));
        self.editor.update(cx, |editor, _| editor.set_media_source(vault, note));
        self.applet_moved(cx);
        self.update_catalog(cx);
        // Its own links were rewritten: that merges with what was typed meanwhile.
        if let Ok(raw) = std::fs::read_to_string(&to_path)
            && raw != self.disk_text
        {
            self.merge_disk(raw, cx);
        }
        self.index_tags(cx);
        self.status = SharedString::default();
        // Edits made while it ran.
        if self.text(cx) != self.saved_text {
            self.save_now(cx);
        }
        cx.notify();
        self.mentions.open(Some(self.relative(&to_path)), window, cx, |pane| &mut pane.mentions);
    }
}

impl NotePane {
    /// Opens a mention's source at its offset, as `openMention` does: the
    /// note in this pane (it has no tabs, so ⌘-click opens here too), with
    /// that position at the top of the view and the caret there. ⌘-click
    /// (`separate`) asks for a new tab; the pane has none, so it opens here.
    fn open_mention(&mut self, path: &str, offset: usize, separate: bool, window: &mut Window, cx: &mut Context<Self>) {
        // The workspace opens it in this pane's group, or a new tab for a
        // modified click (`openMention`), then shows the offset.
        let options = if separate {
            crate::host::LinkOptions { keep: true, background: true, side: false }
        } else {
            crate::host::LinkOptions::from_modifiers(window.modifiers())
        };
        cx.emit(NotePaneEvent::OpenNote { path: self.vault.join(path), offset: Some(offset), fragment: None, options });
    }

    /// The mentions below the note, for verification runs.
    pub fn mentions_for_test(&self) -> Entity<crate::mentions::MentionsView> {
        self.mentions.view.clone()
    }
}

impl Focusable for NotePane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// The width of each side of the note toolbar, around the centred path.
pub const NAV_WIDTH: f32 = 56.;

impl NotePane {
    /// The note toolbar (`.editor-toolbar`): the note's path, and the
    /// actions menu with the View choices.
    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let path = self.open.as_ref().map(|path| self.relative(path)).unwrap_or_default();
        let mode = self.view;
        let unreadable = self.unreadable;
        let dirty = self.dirty(cx);
        let failed = self.status.starts_with("Cannot save");
        let has_note = self.open.is_some();
        // `NoteActionItems`: an applet note's views are Edit and View only.
        let applet = self.applet_kind();
        let pane = cx.entity();
        h_flex()
            .h(px(36.))
            .flex_shrink_0()
            .w_full()
            .px(px(16.))
            .justify_between()
            .items_center()
            // `.editor-toolbar` on the note surface; `.note-breadcrumb` in `--muted`.
            .bg(::ui::colors(cx).document)
            // `.note-navigation`, the centred `.note-breadcrumb` (11px,
            // `--muted`) and `.editor-actions`, in `.pane-content`'s
            // 116px | 1fr | 116px grid, here as wide as the back and forward
            // buttons so the path keeps its room in a narrow pane.
            .child(self.render_history(cx))
            // The path truncates at its end; centred and cut at both ends it
            // showed only its middle in a narrow pane ("om" for Welcome.md).
            .child(
                div().flex_1().min_w_0().px(px(8.)).flex().justify_center().child(
                    div()
                        .id("note-path")
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(11.))
                        .text_color(::ui::colors(cx).muted_foreground)
                        .child(path.clone())
                        .tooltip(move |window, cx| ::ui::Tip::new(path.clone()).build(window, cx)),
                ),
            )
            .child(div().w(px(NAV_WIDTH)).flex_none().flex().justify_end().child(
                // `.editor-actions`: a 26px button with the 15px pane icon.
                ::ui::Button::new("note-actions").icon("ellipsis").quiet().dropdown_menu(move |menu, window, cx| {
                    // `NoteActionItems`: the views in a submenu, saving,
                    // and deleting apart.
                    use gpui_kit::component::Icon;
                    let views = pane.clone();
                    let view_icon = match mode {
                        ViewMode::Reading => "icons/book-open.svg",
                        ViewMode::Source => "icons/code-xml.svg",
                        ViewMode::Live => "icons/pencil-line.svg",
                    };
                    let menu = menu.submenu_with_icon(Some(Icon::empty().path(view_icon)), "View", window, cx, move |menu, _, _| {
                        let item = |label: &'static str, icon: &'static str, view: ViewMode| {
                            let pane = views.clone();
                            PopupMenuItem::new(label).icon(Icon::empty().path(icon)).checked(mode == view).on_click(move |_, _, cx| {
                                pane.update(cx, |pane, cx| pane.set_view(view, cx));
                            })
                        };
                        let (edit, read) = match applet {
                            Some("artboard") => ("Edit artboard", "View only"),
                            Some("library") => ("Edit library", "View only"),
                            _ => ("Live preview", "Reading view"),
                        };
                        menu.item(item(edit, "icons/pencil-line.svg", ViewMode::Live))
                            .item(item(read, "icons/book-open.svg", ViewMode::Reading))
                            .item(item("Markdown source", "icons/code-xml.svg", ViewMode::Source))
                    });
                    let suggest = pane.clone();
                    let menu = menu.item(
                        PopupMenuItem::new("Suggest title, tags and related notes")
                            .icon(::ui::menu::icon("sparkles"))
                            .disabled(!has_note || applet.is_some() || unreadable)
                            .on_click(move |_, _, cx| suggest.update(cx, |pane, cx| pane.suggest(cx))),
                    );
                    let save = pane.clone();
                    let label = if failed {
                        "Retry saving note"
                    } else if dirty {
                        "Save now"
                    } else {
                        "All changes saved"
                    };
                    let menu = menu.item(
                        PopupMenuItem::new(label)
                            .icon(Icon::empty().path("icons/save.svg"))
                            .disabled(!dirty)
                            .on_click(move |_, _, cx| save.update(cx, |pane, cx| pane.save_now(cx))),
                    );
                    // Files' Copy path and Reveal, for the open note.
                    let (copy, reveal) = (pane.clone(), pane.clone());
                    let menu = menu
                        .separator()
                        .submenu_with_icon(Some(::ui::menu::icon("copy")), "Copy path", window, cx, move |menu, _, _| {
                            let (relative, absolute) = (copy.clone(), copy.clone());
                            menu.item(PopupMenuItem::new("Vault-relative path").disabled(!has_note).on_click(move |_, _, cx| {
                                relative.update(cx, |pane, cx| pane.copy_path(false, cx));
                            }))
                            .item(PopupMenuItem::new("Absolute path").disabled(!has_note).on_click(
                                move |_, _, cx| {
                                    absolute.update(cx, |pane, cx| pane.copy_path(true, cx));
                                },
                            ))
                        })
                        .item(
                            PopupMenuItem::new("Reveal in Files")
                                .icon(::ui::menu::icon("folder-open"))
                                .disabled(!has_note)
                                .on_click(move |_, _, cx| reveal.update(cx, |pane, cx| pane.reveal_in_files(cx))),
                        );
                    let delete = pane.clone();
                    let menu = menu.separator().item(
                        PopupMenuItem::new("Delete note")
                            .icon(Icon::empty().path("icons/trash.svg"))
                            .disabled(!has_note)
                            .on_click(move |_, window, cx| delete.update(cx, |pane, cx| pane.confirm_delete(window, cx))),
                    );
                    // The banner's choices, while the file's text can't be read.
                    if !unreadable {
                        return menu;
                    }
                    let (reload, keep) = (pane.clone(), pane.clone());
                    menu.separator()
                        .item(PopupMenuItem::new("Reload from disk").on_click(move |_, _, cx| {
                            reload.update(cx, |pane, cx| pane.resolve_reload(cx));
                        }))
                        .item(PopupMenuItem::new("Keep my version").on_click(move |_, _, cx| {
                            keep.update(cx, |pane, cx| pane.resolve_keep_mine(cx));
                        }))
                }),
            ))
    }
}

impl NotePane {
    /// A problem worth reporting (`status`: a failed save, a file that
    /// can't be read, a link
    /// that leads nowhere), as the Electron app's `.error-banner`: the
    /// warning colour on its tinted surface, the alert icon, the message and
    /// a dismiss button. Successes say nothing, so there is no status bar.
    fn render_problem(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.status.is_empty() {
            return None;
        }
        let colors = ::ui::colors(cx);
        let (warning, surface, hover) = (colors.warning, colors.warning_surface, colors.hover);
        Some(
            h_flex()
                .flex_shrink_0()
                .gap(px(10.))
                .px(px(18.))
                .py(px(12.))
                .bg(surface)
                .text_color(warning)
                .text_size(px(12.))
                .child(::ui::Icon::new("circle-alert").color(warning))
                .child(div().flex_1().min_w_0().child(self.status.clone()))
                .child(
                    div()
                        .id("dismiss-problem")
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .size(px(crate::icons::boxes::ICON_BUTTON))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .child(::ui::Icon::new("x").color(warning))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.status = SharedString::default();
                            cx.notify();
                        })),
                ),
        )
    }
}

impl Render for NotePane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .key_context("NotePane")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::save))
            // Vim mode: `i` or `a` from the pane back into the note.
            .on_action(cx.listener(|this, _: &crate::vim_layer::EnterText, window, cx| {
                let focus = this.editor.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }))
            .size_full()
            .child(self.render_toolbar(cx))
            .children(self.render_problem(cx))
            .child(match &self.applet {
                Some(applet) => div().flex_1().min_h_0().child(applet.view.clone()),
                None => div().flex_1().min_h_0().child(self.editor.clone()),
            })
    }
}

/// Why a note's file can't be read: the one case that still shows a banner
/// (every readable change merges).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    Deleted,
    NotText,
    Failed,
}

impl Unreadable {
    fn message(self, name: &str) -> String {
        match self {
            Unreadable::Deleted => format!(
                "{name} was deleted outside this editor. Its text is kept here: keep your version from the ⋯ menu to save it again."
            ),
            Unreadable::NotText => {
                format!("{name} no longer holds UTF-8 text on disk. Your text is kept here: reload or keep your version from the ⋯ menu.")
            }
            Unreadable::Failed => {
                format!("{name} can't be read from disk. Your text is kept here: reload or keep your version from the ⋯ menu.")
            }
        }
    }
}

/// A note's file as text.
pub fn read_text(path: &Path) -> Result<String, Unreadable> {
    std::fs::read_to_string(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => Unreadable::Deleted,
        std::io::ErrorKind::InvalidData => Unreadable::NotText,
        _ => Unreadable::Failed,
    })
}

/// Moves a file to the system Trash (`shell.trashItem`).
#[cfg(target_os = "macos")]
pub fn trash(path: &Path) -> Result<(), String> {
    use objc2::{class, msg_send, runtime::AnyObject};
    let text = path.to_str().ok_or("the path isn't valid Unicode")?;
    // SAFETY: Foundation calls with a live string; the error out-parameter
    // is only read when the call fails.
    unsafe {
        let manager: *mut AnyObject = msg_send![class!(NSFileManager), defaultManager];
        let string = objc2_foundation::NSString::from_str(text);
        let url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: &*string];
        let mut error: *mut AnyObject = std::ptr::null_mut();
        let ok: bool = msg_send![manager, trashItemAtURL: url, resultingItemURL: std::ptr::null_mut::<*mut AnyObject>(), error: &mut error];
        if ok {
            return Ok(());
        }
        if error.is_null() {
            return Err("the file could not be moved".into());
        }
        let description: *mut objc2_foundation::NSString = msg_send![error, localizedDescription];
        Err((*description).to_string())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn trash(_path: &Path) -> Result<(), String> {
    Err("moving to Trash isn't available on this platform yet".into())
}

/// The vault's first note in path order, for a pane opened without one:
/// from the index once it has scanned, else from a walk.
fn first_note(vault: &Path, index: &vault_index::VaultIndex) -> Option<PathBuf> {
    let catalog = index.catalog_now().filter(|_| index.ready());
    let first = if let Some(catalog) = catalog {
        catalog.notes().map(|e| e.path.clone()).find(|p| vault.join(p).is_file())
    } else {
        vault_index::catalog::walk(vault, "").into_iter().find(vault_index::catalog::FileEntry::is_note).map(|e| e.path)
    };
    first.map(|path| vault.join(path))
}
