//! Notes an applet shows in place of the editor, as `NotePane.tsx` shows a
//! library, an artboard or a drawing (`isLibrary`, `isArtboard`,
//! `isDrawing`) unless the pane is in Markdown source.
//!
//! The note pane keeps everything a note has: its file, the shared draft
//! (its text CRDT, which merges disk changes, `crate::text_files`),
//! autosave, close protection, history, the toolbar and its View menu. The applet owns its own model and writes Markdown back when its
//! edits settle (`registerCommit`/`onChange` in the Electron views):
//!
//! - [`NoteApplet::load`] gives it the note's text whenever it changed
//!   outside the applet (opening, another view's edit, a reload); the
//!   applet ignores text it wrote itself.
//! - A change on disk under unsaved applet edits merges by record
//!   ([`record_format`], through the note's `TextFile`), never as text.
//! - It emits [`NoteAppletEvent::Changed`] with the whole note after edits
//!   settle; the pane takes that as the draft and saves as for typing.
//! - [`NoteApplet::commit`] writes pending edits at once and returns the
//!   note (saving with ⌘S, switching to source, a view hidden), and
//!   [`NoteApplet::pending`] says whether there are any, so such a view is
//!   never unloaded.
//!
//! The Drawing applet can join by implementing [`NoteApplet`] and adding its
//! frontmatter kind to [`create`]. Markdown source shows the note in the
//! editor as before; switching back gives the applet the text again.

use gpui_kit::*;
use std::path::{Path, PathBuf};

/// What an applet asks of the note pane hosting it.
#[derive(Clone, Debug)]
pub enum NoteAppletEvent {
    /// The whole note with the applet's edits (LF).
    Changed(String),
    /// "Open Markdown source" (an unreadable note, or asked for).
    ShowSource,
    /// Open a vault path (`brain-note:` targets) or a web address, as a link
    /// click would, with its options.
    Follow { target: String, options: crate::workspace::LinkOptions },
    /// Reveal a vault path in Files.
    Reveal(String),
}

/// An applet view showing a note (see the module comment).
pub trait NoteApplet: Render + EventEmitter<NoteAppletEvent> + Focusable + Sized + 'static {
    /// The note's text changed outside the applet (or the note opened).
    fn load(&mut self, text: &str, cx: &mut Context<Self>);
    /// Writes pending edits now: the whole note, if there were any.
    fn commit(&mut self, cx: &mut Context<Self>) -> Option<String>;
    /// Whether edits are waiting to be written.
    fn pending(&self) -> bool;
    /// View only (`mode === 'read'`) or not editable while the vault is busy.
    fn set_editable(&mut self, editable: bool, cx: &mut Context<Self>);
    /// The note moved (a rename): the applet's paths follow.
    fn set_path(&mut self, note: &str, cx: &mut Context<Self>);
    /// The view is about to be released or hidden (unloading, closing).
    fn release(&mut self, _cx: &mut Context<Self>) {}
}

/// The applet kinds this app shows, by frontmatter (`applet_kind`).
pub fn kind_of(text: &str) -> Option<&'static str> {
    note_model::rename::applet_kind(text).filter(|kind| matches!(*kind, "artboard" | "library" | "drawing"))
}

/// The record format of a `kind` applet's note, for merging its versions
/// by record instead of as text (docs/note-merging.md, Native app →
/// Structured notes): shapes, items, folders by id; the header's bounds
/// recomputed from the merged records.
pub fn record_format(kind: &str) -> Option<&'static dyn text_crdt::RecordFormat> {
    match kind {
        "drawing" => Some(&drawing::merge::DrawingFormat),
        "artboard" => Some(&artboard::merge::ArtboardFormat),
        "library" => Some(&library::merge::LibraryFormat),
        _ => None,
    }
}

/// The record format for a note whose text is `text`, if it is an applet's.
pub fn record_format_of(text: &str) -> Option<&'static dyn text_crdt::RecordFormat> {
    kind_of(text).and_then(record_format)
}

/// A three-way merge for writers (`crate::text_files::write_merged`): by
/// record when `ours` is an applet note and all three read, else as text.
pub fn merge3(base: &str, ours: &str, theirs: &str) -> String {
    match record_format_of(ours).or_else(|| record_format_of(theirs)) {
        Some(format) => text_crdt::merge3_structured(format, base, ours, theirs),
        None => text_crdt::merge3(base, ours, theirs),
    }
}

/// An applet view held by a note pane, behind closures so the pane needn't
/// know its type.
pub struct AppletBody {
    pub kind: &'static str,
    pub view: AnyView,
    pub focus: FocusHandle,
    /// The note's text as the applet last wrote it, or as last given to it.
    pub text: String,
    load: Box<dyn Fn(&str, &mut App)>,
    commit: Box<dyn Fn(&mut App) -> Option<String>>,
    pending: Box<dyn Fn(&App) -> bool>,
    set_editable: Box<dyn Fn(bool, &mut App)>,
    set_path: Box<dyn Fn(&str, &mut App)>,
    release: Box<dyn Fn(&mut App)>,
    _subscription: Subscription,
}

impl AppletBody {
    fn wrap<V: NoteApplet, P: 'static>(kind: &'static str, text: &str, entity: Entity<V>, subscription: Subscription, cx: &mut Context<P>) -> Self {
        let focus = entity.read(cx).focus_handle(cx);
        let (a, b, c, d, e, f) = (entity.clone(), entity.clone(), entity.clone(), entity.clone(), entity.clone(), entity.clone());
        AppletBody {
            kind,
            view: entity.into(),
            focus,
            text: text.to_owned(),
            load: Box::new(move |text, cx| a.update(cx, |v, cx| v.load(text, cx))),
            commit: Box::new(move |cx| b.update(cx, |v, cx| v.commit(cx))),
            pending: Box::new(move |cx| c.read(cx).pending()),
            set_editable: Box::new(move |editable, cx| d.update(cx, |v, cx| v.set_editable(editable, cx))),
            set_path: Box::new(move |note, cx| e.update(cx, |v, cx| v.set_path(note, cx))),
            release: Box::new(move |cx| f.update(cx, |v, cx| v.release(cx))),
            _subscription: subscription,
        }
    }

    /// Gives the applet `text` if it isn't what the applet already shows.
    pub fn load(&mut self, text: &str, cx: &mut App) {
        if self.text != text {
            self.text = text.to_owned();
            (self.load)(text, cx);
        }
    }

    /// Writes pending edits now; returns whether the text changed.
    pub fn commit(&mut self, cx: &mut App) -> bool {
        match (self.commit)(cx) {
            Some(text) if text != self.text => {
                self.text = text;
                true
            }
            _ => false,
        }
    }

    pub fn pending(&self, cx: &App) -> bool {
        (self.pending)(cx)
    }

    pub fn set_editable(&self, editable: bool, cx: &mut App) {
        (self.set_editable)(editable, cx)
    }

    pub fn set_path(&self, note: &str, cx: &mut App) {
        (self.set_path)(note, cx)
    }

    pub fn release(&self, cx: &mut App) {
        (self.release)(cx)
    }
}

/// Where an applet note lives: the vault and the note's vault path.
#[derive(Clone, Debug)]
pub struct NoteLocation {
    pub vault: PathBuf,
    pub note: String,
}

impl NoteLocation {
    pub fn absolute(&self) -> PathBuf {
        self.vault.join(&self.note)
    }
    /// The note's title (its file name without `.md`).
    pub fn title(&self) -> String {
        Path::new(&self.note).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// The applet view for `kind`, showing `text`, with its events going to
/// `on_event` on the host `P` (the note pane).
pub fn create<P: 'static>(
    kind: &'static str,
    location: NoteLocation,
    text: &str,
    editable: bool,
    on_event: impl Fn(&mut P, &NoteAppletEvent, &mut Context<P>) + 'static,
    cx: &mut Context<P>,
) -> Option<AppletBody> {
    fn mount<V: NoteApplet, P: 'static>(
        kind: &'static str,
        text: &str,
        editable: bool,
        entity: Entity<V>,
        on_event: impl Fn(&mut P, &NoteAppletEvent, &mut Context<P>) + 'static,
        cx: &mut Context<P>,
    ) -> AppletBody {
        let subscription = cx.subscribe(&entity, move |host, _, event: &NoteAppletEvent, cx| on_event(host, event, cx));
        entity.update(cx, |view, cx| {
            view.set_editable(editable, cx);
            view.load(text, cx);
        });
        AppletBody::wrap(kind, text, entity, subscription, cx)
    }
    match kind {
        "artboard" => {
            let entity = cx.new(|cx| crate::artboard::ArtboardView::new(location, cx));
            Some(mount(kind, text, editable, entity, on_event, cx))
        }
        "library" => {
            let entity = cx.new(|cx| crate::library::LibraryView::new(location, cx));
            Some(mount(kind, text, editable, entity, on_event, cx))
        }
        "drawing" => {
            let entity = cx.new(|cx| crate::drawing::DrawingView::new(location, cx));
            Some(mount(kind, text, editable, entity, on_event, cx))
        }
        _ => None,
    }
}
