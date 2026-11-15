//! Highlighting into the PDF's highlights note (`super::highlights_note`):
//! the selection bar's colours make a highlight, a highlight's editor
//! recolours, copies, opens or removes it. Edits are line splices on the
//! note's file, applied one at a time off the UI thread, as the ebook
//! reader applies its book note's (`crate::epub::notes`); the first creates
//! the note in the Books folder. The vault index is told of each write, so
//! the highlight paints as soon as the note is read back.

use super::highlights_note;
use super::links::{self, Location};
use super::{PdfPane, PdfPaneEvent};
use gpui_kit::*;
use std::path::Path;

/// One edit of the highlights note: its text in, its text out.
pub type NoteEdit = Box<dyn FnOnce(&str) -> String + Send>;

/// What applying an edit did: the note's path and whether it was created.
struct Written {
    path: String,
    created: bool,
}

/// Applies `change` to the note at `existing` (read, changed, written back
/// through a temporary file), or creates the note from the template in
/// `<Books folder>/<title>/<title>.md` when there is none yet.
fn apply(root: &Path, pdf: &str, existing: Option<&str>, change: NoteEdit) -> Result<Option<Written>, String> {
    if let Some(target) = existing {
        let absolute = vault_ops::paths::safe_path(root, target, false)?;
        if absolute.is_file() {
            let current = std::fs::read_to_string(&absolute).map_err(|e| e.to_string())?;
            let crlf = current.contains("\r\n");
            let text = current.replace("\r\n", "\n");
            let next = change(&text);
            if next == text {
                return Ok(None);
            }
            let out = if crlf { next.replace('\n', "\r\n") } else { next };
            let temporary = absolute.with_extension(format!("md.tmp-{}", std::process::id()));
            std::fs::write(&temporary, out).map_err(|e| e.to_string())?;
            std::fs::rename(&temporary, &absolute).map_err(|e| e.to_string())?;
            return Ok(Some(Written { path: target.to_owned(), created: false }));
        }
    }
    let title = epub::book_note::book_note_title(&links::title(pdf));
    let books = epub::notes_folder::reading_notes_folder(root).trim_matches('/').to_owned();
    let content = change(&highlights_note::template(pdf));
    let now = chrono::Local::now().naive_local();
    let path = epub::notes_folder::create_book_note(root, &books, &title, &title, &content, now)?;
    Ok(Some(Written { path, created: true }))
}

impl PdfPane {
    /// The highlights note, if there is one yet.
    pub fn highlights_note(&self) -> Option<&str> {
        self.highlights_note.as_deref().or(self.created_note.as_deref())
    }

    pub(super) fn set_highlights_note(&mut self, note: Option<String>, cx: &mut Context<Self>) {
        if note.is_some() && note == self.created_note {
            self.created_note = None;
        }
        if note != self.highlights_note {
            self.highlights_note = note;
            cx.notify();
        }
    }

    /// Highlights the selection (or the area) in `color`, a palette name,
    /// in the highlights note; the selection ends.
    pub fn highlight(&mut self, color: &str, cx: &mut Context<Self>) {
        if self.web.is_some() {
            return;
        }
        let path = self.path.clone();
        let mut entries: Vec<(Location, String)> = Vec::new();
        if let Some(area) = self.area.clone().filter(|area| area.rect.is_some()) {
            let location = Location { color: Some(color.to_owned()), ..area };
            let label = self.label(location.page);
            entries.push((location.clone(), highlights_note::entry(&path, &location, "", label.as_deref())));
        } else {
            for passage in self.passages.clone() {
                let location =
                    Location { page: passage.page, selection: Some(passage.selection), rect: None, color: Some(color.to_owned()) };
                let label = self.label(location.page);
                entries.push((location.clone(), highlights_note::entry(&path, &location, &passage.text, label.as_deref())));
            }
        }
        if entries.is_empty() {
            return;
        }
        self.remember_color(color, cx);
        self.edit_note(
            Box::new(move |markdown: &str| {
                entries.iter().fold(markdown.to_owned(), |text, (location, entry)| highlights_note::add(&text, &path, location, entry))
            }),
            cx,
        );
        self.bar = false;
        self.area = None;
        self.rect_mode = false;
        self.source = None;
        self.set_selection(None, cx);
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    /// Queues an edit of the highlights note.
    pub(super) fn edit_note(&mut self, change: NoteEdit, cx: &mut Context<Self>) {
        self.note_edits.push_back(change);
        self.run_note_edits(cx);
    }

    fn run_note_edits(&mut self, cx: &mut Context<Self>) {
        if self.editing_note {
            return;
        }
        let Some(change) = self.note_edits.pop_front() else { return };
        self.editing_note = true;
        let (root, pdf) = (self.vault.clone(), self.path.clone());
        let existing = self.highlights_note().map(str::to_owned);
        let task = cx.background_executor().spawn(async move {
            let result = apply(&root, &pdf, existing.as_deref(), change);
            // The index reads the note now, so it paints at once.
            if let Ok(Some(written)) = &result {
                let index = crate::index::of(&root);
                index.touched([written.path.clone()]);
                index.flush();
            }
            let found = super::annotations::scan(&root, &pdf);
            (result, found)
        });
        cx.spawn(async move |this, cx| {
            let (result, (found, note)) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.editing_note = false;
                match result {
                    Ok(Some(written)) if written.created => {
                        let name = written.path.rsplit('/').next().unwrap_or(&written.path).trim_end_matches(".md").to_owned();
                        this.created_note = Some(written.path);
                        this.show_feedback(&format!("Highlights are kept in “{name}”"), cx);
                    }
                    Ok(_) => {}
                    Err(message) => {
                        log::error!("pdf: highlights note: {message}");
                        this.show_feedback(&format!("Couldn’t save the highlight: {message}"), cx);
                    }
                }
                this.set_highlights_note(note, cx);
                this.set_annotations(found, cx);
                this.run_note_edits(cx);
            });
        })
        .detach();
    }

    /// The note-backed annotations at a highlight's location: the
    /// highlights note's first, then other notes'.
    fn annotations_at(&self, location: &Location) -> Vec<links::Annotation> {
        let key = links::location_key(location);
        let note = self.highlights_note();
        let mut found: Vec<links::Annotation> =
            self.annotations.iter().filter(|a| links::location_key(&a.location) == key).cloned().collect();
        found.sort_by_key(|a| Some(a.path.as_str()) != note);
        found
    }

    /// The edited highlight as the highlights note has it (its colour), if
    /// it's there; else a note elsewhere that refers to the passage.
    pub(super) fn edited(&self) -> Option<(links::Annotation, bool)> {
        let location = self.editor.as_ref()?;
        let first = self.annotations_at(location).into_iter().next()?;
        let own = Some(first.path.as_str()) == self.highlights_note();
        Some((first, own))
    }

    /// Opens the editor of the highlight at `location`.
    pub(super) fn open_editor(&mut self, location: Location, cx: &mut Context<Self>) {
        self.bar = false;
        self.editor = Some(location);
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    pub(super) fn close_editor(&mut self, cx: &mut Context<Self>) {
        if self.editor.take().is_some() {
            cx.notify();
        }
    }

    /// Recolours the edited highlight in the highlights note.
    pub fn recolor(&mut self, color: &str, cx: &mut Context<Self>) {
        let Some((annotation, true)) = self.edited() else { return };
        self.remember_color(color, cx);
        let (path, location, color) = (self.path.clone(), annotation.location.clone(), color.to_owned());
        self.edit_note(Box::new(move |markdown: &str| highlights_note::set_color(markdown, &path, &location, Some(&color))), cx);
    }

    /// Removes the edited highlight from the highlights note.
    pub fn remove_highlight(&mut self, cx: &mut Context<Self>) {
        let Some((annotation, true)) = self.edited() else { return };
        let (path, location) = (self.path.clone(), annotation.location.clone());
        self.edit_note(Box::new(move |markdown: &str| highlights_note::remove(markdown, &path, &location)), cx);
        self.close_editor(cx);
    }

    /// Copies the edited highlight's text alone.
    pub fn copy_highlight(&mut self, cx: &mut Context<Self>) {
        let Some(location) = self.editor.clone() else { return };
        let text = location
            .selection
            .and_then(|selection| {
                self.texts.get(&(location.page as usize - 1)).map(|text| super::text::passage_text(&text.items, selection))
            })
            .unwrap_or_default();
        if text.is_empty() {
            return;
        }
        super::copy_text(highlights_note::one_line(&text), cx);
        self.show_feedback("Copied", cx);
        self.close_editor(cx);
    }

    /// Opens the note holding the edited highlight, at it.
    pub fn open_highlight_note(&mut self, cx: &mut Context<Self>) {
        let Some((annotation, _)) = self.edited() else { return };
        cx.emit(PdfPaneEvent::OpenNote { path: self.vault.join(&annotation.path), offset: annotation.position });
        self.close_editor(cx);
    }

    /// Opens the highlights note (from the toolbar).
    pub fn open_highlights_note(&mut self, cx: &mut Context<Self>) {
        let Some(note) = self.highlights_note().map(str::to_owned) else { return };
        cx.emit(PdfPaneEvent::OpenNote { path: self.vault.join(note), offset: 0 });
    }

    /// The zoom balloon shows the new zoom for a moment.
    pub(super) fn show_zoom(&mut self, cx: &mut Context<Self>) {
        let now = std::time::Instant::now();
        self.zoom_shown = Some(now);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1200)).await;
            let _ = this.update(cx, |this, cx| {
                if this.zoom_shown == Some(now) {
                    this.zoom_shown = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Where the view is: its page and the PDF point at its top-left.
    pub(super) fn here(&self) -> Option<Spot> {
        Some(Spot { page: self.page, point: self.location_point()? })
    }

    /// A jump left `from`: it goes on the Back stack (a new jump clears
    /// Forward) and the balloon shows. Nothing is kept before the PDF has
    /// shown its first page (opening at a link isn't a jump), nor for a
    /// jump that didn't move (a passage already in view).
    pub(super) fn record_jump(&mut self, from: Option<Spot>, cx: &mut Context<Self>) {
        let (Some(from), Some(to)) = (from, self.here()) else { return };
        if self.timing.first_page.is_none() || from.near(&to) || self.nav_back.last().is_some_and(|last| last.near(&from)) {
            return;
        }
        self.nav_back.push(from);
        if self.nav_back.len() > 100 {
            self.nav_back.remove(0);
        }
        self.nav_forward.clear();
        self.nav_shown = true;
        cx.notify();
    }

    /// Goes to page `number` as a jump (thumbnails, the page balloon, the
    /// first and last page): Back returns.
    pub fn jump_to_page(&mut self, number: usize, cx: &mut Context<Self>) {
        let from = self.here();
        self.go(number, cx);
        self.record_jump(from, cx);
    }

    /// Back to where the last jump left from.
    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        let Some(spot) = self.nav_back.pop() else { return };
        if let Some(here) = self.here() {
            self.nav_forward.push(here);
        }
        self.show_spot(spot, cx);
    }

    /// Forward again, after going back.
    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        let Some(spot) = self.nav_forward.pop() else { return };
        if let Some(here) = self.here() {
            self.nav_back.push(here);
        }
        self.show_spot(spot, cx);
    }

    fn show_spot(&mut self, spot: Spot, cx: &mut Context<Self>) {
        let (index, x, y) = spot.point;
        self.scroll_to_point(index, x, y, true);
        self.update_current_page(cx);
        self.nav_shown = true;
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
    }
}

/// A place in the document, kept by the PDF's own coordinates so it
/// survives zooming: the page shown and the PDF point at the view's
/// top-left (`location_point`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub page: usize,
    pub point: (usize, f64, f64),
}

impl Spot {
    /// The same place, near enough (a page's other spots are kept).
    fn near(&self, other: &Spot) -> bool {
        self.point.0 == other.point.0 && (self.point.2 - other.point.2).abs() < 30.
    }
}
