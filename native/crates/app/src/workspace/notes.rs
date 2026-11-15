//! Notes in the workspace: opening them (`openNote`, `follow`) at a
//! mention's offset, a link's fragment or a saved viewport, shared drafts
//! between views of one note (`use-workspace.ts`, `shared-draft.ts`), and
//! each group's back and forward history (`navigation.ts`).

use super::{PaneContent, PaneWorkspace};
use crate::note_pane::{DraftState, NotePane};
use gpui_kit::*;
use pane_layout::geometry::Edge;
use pane_layout::layout::PaneDescriptor;
use pane_layout::navigation::{Location, Viewport};
use std::collections::HashMap;
use std::path::Path;

/// Where a note opens: a byte offset in the file (a mention, a search hit:
/// `outlineLocation`), a link's fragment (a heading or `^id` block:
/// `location`), or the viewport it was left at (back and forward).
#[derive(Clone, Debug, PartialEq)]
pub enum NoteTarget {
    Offset(usize),
    Fragment(String),
    Viewport(Viewport),
}

/// Per note pane: a fragment or viewport waiting for its view (offsets
/// wait in `pending_offsets`), and the fragment it was last shown at
/// (`pane.state.location.fragment`), which its visits record.
#[derive(Default)]
pub(super) struct NoteLocations {
    pending: HashMap<String, NoteTarget>,
    fragments: HashMap<String, String>,
}

pub use crate::host::LinkOptions;

impl PaneWorkspace {
    /// `openNote`: a note opens in the origin's group (the pane `from`, else
    /// the active document group). An open view of it there is reused, else
    /// the group's clean preview shows it, else a new tab does; a side open
    /// splits beside the group and a background open adds a kept tab without
    /// showing it. `offset` is a byte offset in the file to show; `traversing`
    /// (back and forward) records no visit. Returns the pane shown.
    #[allow(clippy::too_many_arguments)]
    pub fn open_note(
        &mut self,
        path: &Path,
        from: Option<&str>,
        options: LinkOptions,
        offset: Option<usize>,
        traversing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.open_note_at(path, from, options, offset.map(NoteTarget::Offset), traversing, window, cx)
    }

    /// [`Self::open_note`] at a [`NoteTarget`]. A fragment is shown in the
    /// view the note opens in, or in place in a view already showing it
    /// (no reload), and is part of the visit; a plain open of an open view
    /// leaves it where it is. Leaving a note view for another (not in the
    /// background or beside) saves its viewport in the group's history.
    #[allow(clippy::too_many_arguments)]
    pub fn open_note_at(
        &mut self,
        path: &Path,
        from: Option<&str>,
        options: LinkOptions,
        target: Option<NoteTarget>,
        traversing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        // A file outside the vault opens as its type opens (`open_other_file`).
        let Ok(relative) = path.strip_prefix(&self.vault).map(|r| r.to_string_lossy().replace('\\', "/")) else {
            return self.open_other_file(path, from, window, cx);
        };
        // Captured at departure, before a preview can show another note.
        if !options.background && !options.side {
            self.save_departing_viewport(from, cx);
        }
        let fragment = match &target {
            Some(NoteTarget::Fragment(fragment)) => Some(fragment.as_str()),
            _ => None,
        };
        // Books open in the reader (`kind === 'epub'`; `epub_host`).
        if relative.to_ascii_lowercase().ends_with(".epub") {
            return self.open_epub(&relative, from, options, fragment, window, cx);
        }
        // PDFs open in the PDF pane (`kind === 'pdf'`; `pdf_host`).
        if relative.to_ascii_lowercase().ends_with(".pdf") {
            return self.open_pdf(&relative, from, options, fragment, traversing, window, cx);
        }
        // Scores open in the Score applet (`score_host`).
        if super::score_host::is_score_path(&relative) {
            return self.open_score(&relative, from, options, traversing, window, cx);
        }
        // Code files open in the Code applet, or the system's app (`code_host`).
        if code_model::is_code_path(&relative) {
            return self.open_code_file(&relative, from, options, traversing, window, cx);
        }
        if !vault_ops::paths::is_markdown(&relative) {
            return self.open_other_file(path, from, window, cx);
        }
        let keep = options.keep || options.side;
        // A new tab's launcher turns into what it opens (`replaceable`).
        if !options.side
            && !options.background
            && let Some(launcher) = self.launcher_origin(from)
        {
            // Its visit is recorded as it turns into the note.
            self.set_location(&launcher, target.as_ref(), false, traversing);
            self.replace_pane(&launcher, PaneDescriptor::note(&relative, keep), window, cx);
            self.show_target(&launcher, target, window, cx);
            self.sync_history(cx);
            return Some(launcher);
        }
        let group = self.document_group(from);
        if !options.background
            && let Some(group) = &group
            && self.hidden_by_maximize(group)
        {
            self.maximized = None;
        }
        if !options.background
            && let Some(group) = &group
        {
            self.show_group(group, cx);
        }
        let same = |this: &Self, id: &String| {
            this.layout.panels.get(id).is_some_and(|p| p.kind == "note" && p.resource.as_deref() == Some(relative.as_str()))
        };
        let views = group.as_deref().and_then(|g| self.layout.group(g)).map(|g| g.views.clone()).unwrap_or_default();
        let mut reused = false;
        let shown = if let Some(existing) = views.iter().find(|id| !options.side && same(self, id)).cloned() {
            reused = true;
            if keep {
                self.keep(&existing, cx);
            }
            if !options.background {
                self.navigating = true;
                self.activate(&existing, false, window, cx);
                self.navigating = false;
            }
            existing
        } else if options.side || options.background || group.is_none() {
            let pane = PaneDescriptor::note(&relative, keep);
            let (target, edge) = match (&group, options.side) {
                (Some(group), true) => (Some(group.clone()), Some(Edge::Right)),
                (Some(group), false) => (Some(group.clone()), None),
                // No document group: beside the active (tool) group.
                (None, _) => {
                    let tools = self.active_group();
                    let edge = tools.as_ref().map(|_| Edge::Right);
                    (tools, edge)
                }
            };
            self.navigating = true;
            let id = self.add(pane, target.as_deref(), edge, options.background, window, cx);
            self.navigating = false;
            if edge.is_some() {
                let new_group = self.layout.group_of(&id).map(|g| g.id.clone());
                self.record_split(new_group, target.as_deref());
            }
            id
        } else {
            // The group's clean preview shows the note instead.
            let preview = views.iter().find(|id| {
                self.layout.panels.get(*id).is_some_and(PaneDescriptor::is_preview) && !self.titles.get(*id).is_some_and(|t| t.dirty)
            });
            match preview.cloned() {
                Some(preview) if matches!(self.contents.get(&preview), Some(PaneContent::Note(_))) => {
                    if let Some(PaneContent::Note(note)) = self.contents.get(&preview).map(clone_content) {
                        note.update(cx, |note, cx| note.open_from_explorer(path.to_owned(), window, cx));
                    }
                    if let Some(pane) = self.layout.panels.get_mut(&preview) {
                        pane.resource = Some(relative.clone());
                        if keep {
                            pane.keep();
                        }
                    }
                    self.navigating = true;
                    self.activate(&preview, false, window, cx);
                    self.navigating = false;
                    self.refresh_title(&preview, cx);
                    self.adopt_sibling_draft(&preview, cx);
                    // The tab didn't change, its file did: Files and the
                    // tools follow it.
                    self.sync_explorers(cx);
                    self.persist();
                    preview
                }
                _ => {
                    self.navigating = true;
                    let id = self.add(PaneDescriptor::note(&relative, keep), group.as_deref(), None, false, window, cx);
                    self.navigating = false;
                    id
                }
            }
        };
        self.set_location(&shown, target.as_ref(), reused, traversing);
        self.show_target(&shown, target, window, cx);
        if !options.background && !traversing {
            self.visit(&shown);
        }
        self.sync_history(cx);
        Some(shown)
    }

    /// A file that isn't a note, PDF, book or code file, as
    /// `vault_index::links::file_opener` says: a web page or picture in a
    /// browser tab, a sound, video or office document in the system's app.
    /// A folder shows in Files (in the vault) or Finder. Returns the browser
    /// pane a page opened in.
    pub(super) fn open_other_file(
        &mut self,
        path: &Path,
        from: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        use vault_index::links::FileOpener;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if path.is_dir() {
            self.reveal_path(path, crate::file_actions::RevealIn::Files, window, cx);
            return None;
        }
        match vault_index::links::file_opener(&name) {
            Some(FileOpener::Browser) => Some(self.open_page(&vault_index::links::file_url(path, "", ""), from, window, cx)),
            Some(FileOpener::System) => {
                log::info!("files: {name} opens in the system's app");
                if let Err(error) = crate::file_actions::open_with_system(path) {
                    self.show_status(format!("Could not open {name}: {error}"), cx);
                }
                None
            }
            None => {
                self.show_status(format!("{name}: this file type doesn't open from the app (Reveal in Finder shows it)"), cx);
                None
            }
        }
    }

    /// Opens where a link resolved to (`vault_index::links::Destination`):
    /// notes' links, chat's and the tools' all come here, so a file opens
    /// the same way from each. Returns the pane shown, if any.
    pub fn follow_destination(
        &mut self,
        destination: vault_index::links::Destination,
        from: Option<&str>,
        options: super::LinkOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        use vault_index::links::Destination;
        match destination {
            Destination::External { url } => {
                self.open_url(&url, from, window, cx);
                None
            }
            Destination::File { path, .. } => self.open_note_at(&path, from, options, None, false, window, cx),
            // A lesson, an atom or a test opens in Learn, as Learn shows it.
            Destination::Note { path, .. }
                if path.starts_with(&format!("{}/", learn::FOLDER))
                    && std::fs::read_to_string(self.vault.join(&path)).is_ok_and(|text| learn::is_learn_note(&text)) =>
            {
                // The Learn pane the link was clicked in (the tutor's chat), else the first.
                let id = match from.filter(|f| self.learn_view(f).is_some()) {
                    Some(own) => own.to_owned(),
                    None => self.open_tool("learn", serde_json::Map::new(), from, window, cx)?,
                };
                let view = self.learn_view(&id)?;
                view.update(cx, |learn, cx| learn.open_learn_note(&path, window, cx));
                Some(id)
            }
            Destination::Note { path, fragment }
            | Destination::Pdf { path, fragment }
            | Destination::Epub { path, fragment }
            | Destination::Code { path, fragment } => {
                let target = Some(fragment).filter(|f| !f.is_empty()).map(NoteTarget::Fragment);
                self.open_note_at(&self.vault.join(path), from, options, target, false, window, cx)
            }
        }
    }

    /// Shows a file in Files (a vault file) or Finder.
    pub fn reveal_path(&mut self, path: &Path, place: crate::file_actions::RevealIn, window: &mut Window, cx: &mut Context<Self>) {
        let relative = path.strip_prefix(&self.vault).ok().map(|r| r.to_string_lossy().replace('\\', "/"));
        match (place, relative) {
            (crate::file_actions::RevealIn::Files, Some(relative)) => self.reveal_in_files(&relative, window, cx),
            (crate::file_actions::RevealIn::Files, None) => {
                self.show_status(format!("{} is outside the vault, so it isn't in Files", path.display()), cx)
            }
            (crate::file_actions::RevealIn::Finder, _) => {
                if let Err(error) = crate::file_actions::reveal_in_finder(path) {
                    self.show_status(format!("Could not reveal in Finder: {error}"), cx);
                }
            }
        }
    }

    /// Reveals the file a link written in `from` (vault path; empty for the
    /// vault's root) goes to, resolved as following it would.
    pub fn reveal_link(
        &mut self,
        from: &str,
        target: &str,
        place: crate::file_actions::RevealIn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_link_path(from, target, "reveal", window, cx, move |this, path, window, cx| this.reveal_path(&path, place, window, cx));
    }

    /// Runs `then` with the file on disk a link written in `from` goes to,
    /// resolved as following it would; says why when there's none (`what`
    /// names the action: "reveal", "open", "copy").
    fn with_link_path(
        &mut self,
        from: &str,
        target: &str,
        what: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, std::path::PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let index = crate::index::of(&self.vault);
        let (from, raw) = (from.to_owned(), target.to_owned());
        let task = cx.background_executor().spawn(async move { index.link(&from, &raw) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                use vault_index::links::Destination;
                match result {
                    Ok(Destination::File { path, .. }) => then(this, path, window, cx),
                    Ok(Destination::External { .. }) => this.show_status(format!("A web address has no file to {what}"), cx),
                    Ok(destination) => {
                        let path = this.vault.join(destination.vault_path().unwrap_or_default());
                        then(this, path, window, cx);
                    }
                    Err(error) => this.show_status(error.message, cx),
                }
            });
        })
        .detach();
    }

    /// A link's right-click menu row (`file_actions::link_rows`), for a link
    /// written in `from` and drawn in the pane `origin`.
    pub fn link_action(
        &mut self,
        from: &str,
        target: &str,
        action: crate::file_actions::LinkAction,
        origin: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::file_actions::LinkAction;
        let web = crate::file_actions::is_web_link(target);
        match action {
            LinkAction::Open => self.open_link(from, target, LinkOptions::default(), origin, window, cx),
            LinkAction::OpenBeside => self.open_link_separately(from, target, true, origin, window, cx),
            LinkAction::OpenInNewTab => self.open_link_separately(from, target, false, origin, window, cx),
            LinkAction::Reveal(place) => self.reveal_link(from, target, place, window, cx),
            LinkAction::OpenWithSystem if web => {
                if let Err(error) = crate::file_actions::open_url_with_system(target) {
                    self.show_status(format!("Could not open it: {error}"), cx);
                }
            }
            LinkAction::OpenWithSystem => self.with_link_path(from, target, "open", window, cx, |this, path, _, cx| {
                if let Err(error) = crate::file_actions::open_with_system(&path) {
                    this.show_status(format!("Could not open it: {error}"), cx);
                }
            }),
            LinkAction::CopyPath if web => crate::app_clipboard::write_text(target.to_owned(), cx),
            LinkAction::CopyPath => self.with_link_path(from, target, "copy", window, cx, |this, path, _, cx| {
                crate::app_clipboard::write_text(path.to_string_lossy().into_owned(), cx);
                this.show_status(format!("Copied {}", path.display()), cx);
            }),
            LinkAction::CopyLink => crate::app_clipboard::write_text(target.to_owned(), cx),
        }
    }

    /// The fragment a pane now shows, for its visits: a new or reused view
    /// takes the open's; a view already showing the note keeps its own
    /// unless the open names one, or goes back or forward (`patch(…, {
    /// location })` only `if (fragment || traversing)`).
    fn set_location(&mut self, id: &str, target: Option<&NoteTarget>, reused: bool, traversing: bool) {
        let fragment = match target {
            Some(NoteTarget::Fragment(fragment)) if !fragment.is_empty() => Some(fragment.clone()),
            _ => None,
        };
        let named = matches!(target, Some(NoteTarget::Fragment(_)));
        if reused && !named && !traversing {
            return;
        }
        match fragment {
            Some(fragment) => self.note_locations.fragments.insert(id.to_owned(), fragment),
            None => self.note_locations.fragments.remove(id),
        };
    }

    /// Shows a target in a pane now, or once it has its view. An offset
    /// replaces a waiting fragment or viewport and the other way round, as
    /// `location` and `outlineLocation` replace each other.
    fn show_target(&mut self, id: &str, target: Option<NoteTarget>, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            None => return,
            Some(NoteTarget::Offset(offset)) => {
                self.note_locations.pending.remove(id);
                self.pending_offsets.insert(id.to_owned(), offset);
            }
            Some(target) => {
                self.pending_offsets.remove(id);
                self.note_locations.pending.insert(id.to_owned(), target);
            }
        }
        self.apply_offset(id, window, cx);
    }

    /// Shows a pending mention offset, link fragment or viewport once the
    /// pane has its view.
    pub(super) fn apply_offset(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(PaneContent::Note(note)) = self.contents.get(id).map(clone_content) else { return };
        if let Some(offset) = self.pending_offsets.remove(id) {
            note.update(cx, |note, cx| note.go_to_offset(offset, window, cx));
            log::info!("mentions: opened {} at offset {offset}", self.pane(id).and_then(|p| p.resource.clone()).unwrap_or_default());
        }
        match self.note_locations.pending.remove(id) {
            Some(NoteTarget::Fragment(fragment)) => {
                let started = std::time::Instant::now();
                let found = note.update(cx, |note, cx| note.go_to_fragment(&fragment, cx));
                let ms = started.elapsed().as_secs_f64() * 1000.;
                log::info!(
                    "links: opened {} at #{fragment} (found: {found}, {ms:.1} ms)",
                    self.pane(id).and_then(|p| p.resource.clone()).unwrap_or_default()
                );
            }
            Some(NoteTarget::Viewport(viewport)) => note.update(cx, |note, cx| note.restore_viewport(&viewport, cx)),
            _ => {}
        }
    }

    /// `saveViewport`: the note view the origin's group shows, as it is
    /// left, in that group's current history entry.
    fn save_departing_viewport(&mut self, from: Option<&str>, cx: &mut Context<Self>) {
        let Some(group) = self.document_group(from) else { return };
        let Some(departing) = self.layout.group(&group).and_then(|g| g.active_view.clone()) else { return };
        let Some(resource) = self.layout.panels.get(&departing).filter(|p| p.kind == "note").and_then(|p| p.resource.clone()) else {
            return;
        };
        if let Some(PaneContent::Note(note)) = self.contents.get(&departing)
            && note.read(cx).is_loaded()
        {
            let viewport = note.read(cx).viewport(cx);
            self.navigation.save_viewport(&group, &resource, viewport);
        }
    }

    /// A visit to a note pane, in its group's history, with the fragment it
    /// shows.
    pub(super) fn visit(&mut self, id: &str) {
        let Some(pane) = self.layout.panels.get(id) else { return };
        if !pane.is_file() {
            return;
        }
        let path = pane.resource.clone().unwrap_or_default();
        let fragment = self.note_locations.fragments.get(id).map(String::as_str);
        if let Some(group) = self.layout.group_of(id).map(|g| g.id.clone()) {
            self.navigation.record(&group, Location::at(&path, fragment));
        }
    }

    /// Each group's active note starts its history (`restore`'s visits).
    pub(super) fn record_active_visits(&mut self) {
        let active: Vec<String> = self.layout.groups().iter().filter_map(|g| g.active_view.clone()).collect();
        for id in active {
            self.visit(&id);
        }
    }

    /// Go back or forward in a pane's group (`navigate`, ⌘[ and ⌘]).
    pub fn navigate(&mut self, id: &str, direction: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.layout.group_of(id).map(|g| g.id.clone()) else { return };
        let Some(location) = self.navigation.target(&group, direction).cloned() else { return };
        let path = self.vault.join(&location.path);
        // The viewport it was left at, else its fragment (the start when none).
        let target = match location.viewport {
            Some(viewport) => NoteTarget::Viewport(viewport),
            None => NoteTarget::Fragment(location.fragment.unwrap_or_default()),
        };
        if self.open_note_at(&path, Some(id), LinkOptions::default(), Some(target), true, window, cx).is_some() {
            self.navigation.moved(&group, direction);
        }
        self.sync_history(cx);
    }

    /// Tells each note pane whether its group can go back and forward.
    pub(super) fn sync_history(&mut self, cx: &mut Context<Self>) {
        let panes: Vec<(String, Entity<NotePane>)> = self
            .contents
            .iter()
            .filter_map(|(id, content)| match content {
                PaneContent::Note(note) => Some((id.clone(), note.clone())),
                _ => None,
            })
            .collect();
        for (id, note) in panes {
            let Some(group) = self.layout.group_of(&id).map(|g| g.id.clone()) else { continue };
            let (back, forward) = (self.navigation.can_go(&group, -1), self.navigation.can_go(&group, 1));
            note.update(cx, |note, cx| note.set_history(back, forward, cx));
        }
        self.sync_pdf_history(cx);
    }

    /// The other mounted views of a note pane's file.
    fn siblings(&self, id: &str) -> Vec<Entity<NotePane>> {
        let Some(resource) = self.layout.panels.get(id).and_then(|p| p.resource.clone()) else { return Vec::new() };
        self.contents
            .iter()
            .filter(|(other, content)| {
                *other != id
                    && matches!(content, PaneContent::Note(_))
                    && self.layout.panels.get(*other).is_some_and(|p| p.kind == "note" && p.resource.as_deref() == Some(resource.as_str()))
            })
            .filter_map(|(_, content)| match content {
                PaneContent::Note(note) => Some(note.clone()),
                _ => None,
            })
            .collect()
    }

    /// A view's draft changed: the note's other views take it at once, as
    /// remote changes, with its save state. Only a view whose
    /// draft differs from the one last shared sends it, so a view notified
    /// for another reason never pushes a stale draft.
    pub(super) fn sync_drafts(&mut self, id: &str, cx: &mut Context<Self>) {
        let siblings = self.siblings(id);
        let Some(resource) = self.layout.panels.get(id).and_then(|p| p.resource.clone()) else { return };
        if siblings.is_empty() {
            self.drafts.remove(&resource);
            return;
        }
        let Some(PaneContent::Note(source)) = self.contents.get(id).map(clone_content) else { return };
        let draft = source.read(cx).draft_state(cx);
        if self.drafts.get(&resource) == Some(&draft) {
            return;
        }
        self.drafts.insert(resource, draft.clone());
        for sibling in siblings {
            sibling.update(cx, |note, cx| note.adopt_draft(&draft, cx));
        }
    }

    /// A newly shown view of a note already open elsewhere starts from that
    /// view's draft, unsaved edits included.
    pub(super) fn adopt_sibling_draft(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(sibling) = self.siblings(id).into_iter().next() else { return };
        let Some(PaneContent::Note(note)) = self.contents.get(id).map(clone_content) else { return };
        let draft = sibling.read(cx).draft_state(cx);
        if let Some(resource) = self.layout.panels.get(id).and_then(|p| p.resource.clone()) {
            self.drafts.insert(resource, draft.clone());
        }
        note.update(cx, |note, cx| note.adopt_draft(&draft, cx));
    }

    /// Marks the note panes whose draft another mounted view shares, so
    /// their edits are passed on.
    pub(super) fn update_shared(&mut self) {
        let ids: Vec<String> = self.shared.keys().cloned().collect();
        for id in ids {
            let shared = !self.siblings(&id).is_empty();
            if let Some(flag) = self.shared.get(&id) {
                flag.set(shared);
            }
        }
    }

    /// Whether another view holds this pane's draft (closing it keeps the
    /// draft there).
    pub(super) fn draft_kept_elsewhere(&self, id: &str) -> bool {
        !self.siblings(id).is_empty()
    }
}

fn clone_content(content: &PaneContent) -> PaneContent {
    match content {
        PaneContent::Note(note) => PaneContent::Note(note.clone()),
        PaneContent::Browser(browser) => PaneContent::Browser(browser.clone()),
        PaneContent::Files(explorer) => PaneContent::Files(explorer.clone()),
        PaneContent::Launcher(launcher) => PaneContent::Launcher(launcher.clone()),
        PaneContent::Epub(reader) => PaneContent::Epub(reader.clone()),
        PaneContent::Books(books) => PaneContent::Books(books.clone()),
        PaneContent::Pdf(pdf) => PaneContent::Pdf(pdf.clone()),
        PaneContent::Code(code) => PaneContent::Code(code.clone()),
        PaneContent::Terminal(terminal) => PaneContent::Terminal(terminal.clone()),
        PaneContent::Tool(tool) => PaneContent::Tool(tool.clone()),
        PaneContent::Organize(view) => PaneContent::Organize(view.clone()),
        PaneContent::Feeds(view) => PaneContent::Feeds(view.clone()),
        PaneContent::Chat(view) => PaneContent::Chat(view.clone()),
        PaneContent::Piano(view) => PaneContent::Piano(view.clone()),
        PaneContent::Score(view) => PaneContent::Score(view.clone()),
        PaneContent::Learn(view) => PaneContent::Learn(view.clone()),
        PaneContent::Tutor(view) => PaneContent::Tutor(view.clone()),
        PaneContent::Design(view) => PaneContent::Design(view.clone()),
        PaneContent::AgentTools(view) => PaneContent::AgentTools(view.clone()),
        PaneContent::Missing => PaneContent::Missing,
        PaneContent::Unavailable => PaneContent::Unavailable,
    }
}

/// The draft type, for the workspace's record of the last one shared.
pub type SharedDraft = DraftState;
