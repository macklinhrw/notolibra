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
//! An applet joins by implementing [`NoteApplet`] and registering its view
//! for its frontmatter kind ([`register`], from the app's startup), the kind
//! also known to [`kind_of`], and its record format
//! ([`register_record_format`]) and new note ([`register_template`]).
//! Markdown source shows the note in the editor as before; switching back
//! gives the applet the text again.

use gpui_kit::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::RwLock;

/// What an applet asks of the note pane hosting it.
#[derive(Clone, Debug)]
pub enum NoteAppletEvent {
    /// The whole note with the applet's edits (LF).
    Changed(String),
    /// "Open Markdown source" (an unreadable note, or asked for).
    ShowSource,
    /// Open a vault path (`brain-note:` targets) or a web address, as a link
    /// click would, with its options.
    Follow { target: String, options: crate::host::LinkOptions },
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
/// The applets register theirs ([`register_record_format`]): `drawing`,
/// `artboard`, `library`; `.ipynb` is the Code applet's notebooks, by cell.
pub fn record_format(kind: &str) -> Option<&'static dyn text_crdt::RecordFormat> {
    let formats = FORMATS.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    formats.iter().find(|(name, _)| *name == kind).map(|(_, format)| *format as &'static dyn text_crdt::RecordFormat)
}

/// The registered record formats, by applet kind or `.extension`. A static,
/// not a gpui global: writers merge on background threads
/// (`vault_ops`'s merge, [`merge3`]).
static FORMATS: RwLock<Vec<(&'static str, &'static (dyn text_crdt::RecordFormat + Sync))>> = RwLock::new(Vec::new());

/// Registers the record format of an applet's notes of `kind`, or of files
/// ending `.extension` (`".ipynb"`), at startup (an applet's `init`), so
/// `app_core` needn't depend on the applets' model crates.
pub fn register_record_format(kind: &'static str, format: &'static (dyn text_crdt::RecordFormat + Sync)) {
    let mut formats = FORMATS.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    formats.retain(|(name, _)| *name != kind);
    formats.push((kind, format));
}

/// What a new note of an applet's `kind` holds (`drawing`: an empty drawing),
/// registered by the applet ([`register_template`]); for the editor's
/// `/drawing` and `/artboard`.
pub fn template(kind: &str) -> Option<String> {
    let templates = TEMPLATES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    templates.iter().find(|(name, _)| *name == kind).map(|(_, make)| make())
}

static TEMPLATES: RwLock<Vec<(&'static str, fn() -> String)>> = RwLock::new(Vec::new());

/// Registers what a new `kind` note holds (an applet's `init`).
pub fn register_template(kind: &'static str, make: fn() -> String) {
    let mut templates = TEMPLATES.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    templates.retain(|(name, _)| *name != kind);
    templates.push((kind, make));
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
    fn wrap<V: NoteApplet>(kind: &'static str, text: &str, entity: Entity<V>, subscription: Subscription, cx: &mut App) -> Self {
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

/// How an applet kind makes its view, registered by the applet ([`register`]).
type Mount = Rc<dyn Fn(NoteLocation, &str, bool, Box<dyn Fn(&NoteAppletEvent, &mut App)>, &mut App) -> AppletBody>;

/// The registered applet kinds (frontmatter `kind`) and their views.
#[derive(Default)]
struct Applets(HashMap<&'static str, Mount>);

impl Global for Applets {}

/// Registers the applet showing notes of `kind` (an applet's `init`, at
/// startup): `new` makes its view for a note. The kind must also be one
/// [`kind_of`] and [`record_format`] know.
pub fn register<V: NoteApplet>(kind: &'static str, new: fn(NoteLocation, &mut Context<V>) -> V, cx: &mut App) {
    let mount: Mount = Rc::new(move |location, text, editable, on_event, cx| {
        let entity = cx.new(|cx| new(location, cx));
        let subscription = cx.subscribe(&entity, move |_, event: &NoteAppletEvent, cx| on_event(event, cx));
        entity.update(cx, |view, cx| {
            view.set_editable(editable, cx);
            view.load(text, cx);
        });
        AppletBody::wrap(kind, text, entity, subscription, cx)
    });
    cx.default_global::<Applets>().0.insert(kind, mount);
}

/// The applet view for `kind`, showing `text`, with its events going to
/// `on_event` on the host `P` (the note pane); none if no applet registered
/// the kind.
pub fn create<P: 'static>(
    kind: &'static str,
    location: NoteLocation,
    text: &str,
    editable: bool,
    on_event: impl Fn(&mut P, &NoteAppletEvent, &mut Context<P>) + 'static,
    cx: &mut Context<P>,
) -> Option<AppletBody> {
    let mount = cx.try_global::<Applets>()?.0.get(kind)?.clone();
    let host = cx.weak_entity();
    let forward = Box::new(move |event: &NoteAppletEvent, cx: &mut App| {
        let _ = host.update(cx, |host, cx| on_event(host, event, cx));
    });
    Some(mount(location, text, editable, forward, cx))
}
