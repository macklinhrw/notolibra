//! The Library applet (docs/library.md): an Eagle-inspired asset manager
//! kept as a Markdown note (`library: v1`) with its files in a folder beside
//! it; the native counterpart of `src/library/LibraryView.tsx`.
//!
//! - **Model** (`crates/library`, no gpui): the format byte for byte as
//!   Electron writes it, the controller with its view and undo, queries,
//!   layouts, palettes, adding files and the Eagle import.
//! - **[`LibraryModel`]**: the open library (controller, location, the files
//!   folder) and the work behind it: adding files, links and addresses off
//!   the UI thread, palettes from thumbnails two at a time, notices.
//!   Its views hear what changed ([`ModelEvent`]) and redraw only then.
//! - **Views**: the sidebar ([`sidebar`]), the toolbar and filters
//!   ([`toolbar`]), the virtualized grid ([`grid`]) drawn from disk
//!   thumbnails (`crate::images::thumbs`), the inspector ([`inspector`]), the
//!   viewer ([`viewer`]) drawn from the shared mip cache, and dialogs.
//! - **[`LibraryView`]**: hosted by the note pane (`crate::note_applet`);
//!   edits are written to the shared draft 400 ms after they settle, at most
//!   every 2.5 s (`commitDelay`, `commitMaxWait`).

pub mod dialogs;
pub mod grid;
mod inspector;
pub mod media_fixtures;
pub mod player;
mod sidebar;
mod toolbar;
pub mod viewer;

use crate::note_applet::{NoteApplet, NoteAppletEvent, NoteLocation};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use library::controller::{LibraryController, SavedView, ViewPatch};
use library::files::AddedFile;
use library::model::{FileKind, file_kind, item_path};
use library::{ParsedLibrary, parse_library, serialize_library};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const COMMIT_DELAY: Duration = Duration::from_millis(400);
const COMMIT_MAX_WAIT: Duration = Duration::from_millis(2500);

actions!(library, [PasteFiles]);

/// What changed in the model, so each view redraws only for what it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelEvent {
    /// Items, folders or tags changed (an edit, undo, annotation, load).
    Data,
    /// The scope, search, filters, sort, layout or panels changed.
    View,
    /// The selection changed.
    Selection,
    /// The viewer opened, closed or moved to another item.
    Viewer,
    /// A notice to show.
    Status,
}

fn view_file() -> Option<PathBuf> {
    crate::vaults::support_dir().map(|dir| dir.join("library-view.json"))
}

fn load_saved_view() -> SavedView {
    view_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub struct LibraryModel {
    pub controller: LibraryController,
    pub location: NoteLocation,
    /// Where added files are copied (`files`, else the note's folder and title).
    pub files: String,
    pub status: Option<SharedString>,
    status_task: Option<Task<()>>,
    seen: (u64, u64, Vec<String>, Option<String>),
    /// Palettes being computed and ones that failed (`usePalettes`).
    palettes_pending: std::collections::HashSet<String>,
    palettes_failed: std::collections::HashSet<String>,
    /// Rows the sidebar drew last frame: where dragged items can drop.
    pub drop_targets: Vec<(Bounds<Pixels>, Option<String>)>,
    /// Cards being dragged to a folder, with the pointer.
    pub dragging: Option<(Vec<String>, Point<Pixels>)>,
    /// The sidebar's drop target under the pointer.
    pub drop_over: Option<Option<String>>,
    /// An Eagle import in progress: done, total.
    pub importing: Option<(usize, usize)>,
    /// The view is 760 points wide or less (`@container (max-width: 760px)`).
    pub narrow: bool,
}

impl EventEmitter<ModelEvent> for LibraryModel {}

impl LibraryModel {
    fn new(location: NoteLocation) -> Self {
        let mut controller = LibraryController::new(load_saved_view());
        controller.readonly = true;
        let folder = location.note.rsplit_once('/').map(|(f, _)| f.to_owned()).unwrap_or_default();
        let files = if folder.is_empty() { location.title() } else { format!("{folder}/{}", location.title()) };
        LibraryModel {
            controller,
            location,
            files,
            status: None,
            status_task: None,
            seen: (0, 0, Vec::new(), None),
            palettes_pending: Default::default(),
            palettes_failed: Default::default(),
            drop_targets: Vec::new(),
            dragging: None,
            drop_over: None,
            importing: None,
            narrow: false,
        }
    }

    /// After any change to the controller: tell the views, save the view.
    pub fn changed(&mut self, cx: &mut Context<Self>) {
        let c = &self.controller;
        let seen = (c.version, c.view_version, c.view.selection.clone(), c.view.viewer.clone());
        if seen.0 != self.seen.0 {
            cx.emit(ModelEvent::Data);
            self.palettes(cx);
        }
        if seen.1 != self.seen.1 {
            cx.emit(ModelEvent::View);
            if let (Some(file), Ok(text)) = (view_file(), serde_json::to_string(&self.controller.saved_view())) {
                let _ = std::fs::write(file, text);
            }
        }
        if seen.2 != self.seen.2 {
            cx.emit(ModelEvent::Selection);
        }
        if seen.3 != self.seen.3 {
            cx.emit(ModelEvent::Viewer);
        }
        self.seen = seen;
    }

    /// Runs `f` on the controller, then [`Self::changed`].
    pub fn act<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut LibraryController) -> R) -> R {
        let result = f(&mut self.controller);
        self.changed(cx);
        result
    }

    /// [`Self::act`] for handlers, dropping what `f` returns.
    pub fn apply<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut LibraryController) -> R) {
        self.act(cx, f);
    }

    pub fn toast(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        let message = message.into();
        if message.is_empty() {
            return;
        }
        self.status = Some(message);
        self.status_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(3000)).await;
            let _ = this.update(cx, |this, cx| {
                this.status = None;
                cx.emit(ModelEvent::Status);
            });
        }));
        cx.emit(ModelEvent::Status);
    }

    pub fn absolute(&self, src: &str) -> PathBuf {
        self.location.vault.join(item_path(src))
    }

    /// Adds found files as items (in the viewed folder, selected) with the
    /// duplicate notice (`addFound`).
    fn add_found(&mut self, found: Vec<AddedFile>, url: Option<&str>, cx: &mut Context<Self>) {
        if found.is_empty() {
            return;
        }
        let (_, notice) = self.act(cx, |c| library::adding::add_found(c, &found, url));
        self.toast(notice, cx);
    }

    /// Files from disk (dropped from Finder, chosen, pasted): copied into the
    /// files folder; vault files are linked where they are.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.controller.readonly || paths.is_empty() {
            return;
        }
        let root = self.location.vault.clone();
        let (inside, outside): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| p.starts_with(&root));
        if !inside.is_empty() {
            let relative: Vec<String> =
                inside.iter().filter_map(|p| p.strip_prefix(&root).ok()).map(|p| p.to_string_lossy().replace('\\', "/")).collect();
            self.link_vault_files(relative, cx);
        }
        if outside.is_empty() {
            return;
        }
        let folder = self.files.clone();
        let task = cx.background_executor().spawn(async move { library::files::add_files(&root, &folder, &outside) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(found) => this.add_found(found, None, cx),
                Err(error) => this.toast(error.message, cx),
            });
        })
        .detach();
    }

    /// Pasted bytes (an image without a file): written into the files folder.
    pub fn add_bytes(&mut self, images: Vec<(String, Vec<u8>)>, cx: &mut Context<Self>) {
        if self.controller.readonly || images.is_empty() {
            return;
        }
        let (root, folder) = (self.location.vault.clone(), self.files.clone());
        let task = cx.background_executor().spawn(async move {
            images.into_iter().map(|(name, bytes)| library::files::add_bytes(&root, &folder, &name, &bytes)).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let results = task.await;
            let _ = this.update(cx, |this, cx| {
                let mut found = Vec::new();
                for result in results {
                    match result {
                        Ok(file) => found.push(file),
                        Err(error) => this.toast(error.message, cx),
                    }
                }
                this.add_found(found, None, cx);
            });
        })
        .detach();
    }

    /// An image address (or a page's preview image), downloaded into the
    /// files folder with the address kept (`addUrl`).
    pub fn add_url(&mut self, url: String, cx: &mut Context<Self>) {
        if self.controller.readonly {
            return;
        }
        self.toast("Downloading…", cx);
        let (root, folder) = (self.location.vault.clone(), self.files.clone());
        let address = url.clone();
        let task = cx.background_executor().spawn(async move {
            let (name, bytes) = crate::attachments::download_image(&address, 1)?;
            library::files::add_download(&root, &folder, &name, &bytes).map_err(|e| e.message)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(file) => this.add_found(vec![file], Some(&url), cx),
                Err(error) => this.toast(error, cx),
            });
        })
        .detach();
    }

    /// Vault files dragged in: linked where they are (`linkVaultFiles`).
    pub fn link_vault_files(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let paths = library::adding::linkable(&self.controller, &paths);
        let root = self.location.vault.clone();
        let task = cx.background_executor().spawn(async move { library::files::describe_files(&root, &paths) });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                if found.is_empty() {
                    this.toast(library::adding::ALREADY_THERE, cx);
                } else {
                    this.add_found(found, None, cx);
                }
            });
        })
        .detach();
    }

    /// Import Eagle library…: reads a `.library` folder (never changing it)
    /// and copies its originals into the files folder (`importEagle`).
    pub fn import_eagle(&mut self, source: PathBuf, cx: &mut Context<Self>) {
        if self.controller.readonly {
            return;
        }
        self.importing = Some((0, 0));
        cx.emit(ModelEvent::Status);
        let (root, folder) = (self.location.vault.clone(), self.files.clone());
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<(usize, usize)>();
        let task = cx.background_executor().spawn(async move {
            library::eagle::import_eagle_library(&root, &source, &folder, |done, total| drop(tx.unbounded_send((done, total))))
        });
        cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while let Some(at) = rx.next().await {
                let _ = this.update(cx, |this, cx| {
                    if this.importing.is_some() {
                        this.importing = Some(at);
                        cx.emit(ModelEvent::Status);
                    }
                });
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.importing = None;
                match result {
                    Ok(import) => {
                        let count = import.data.items.len();
                        this.act(cx, |c| library::adding::merge_import(c, &import.data));
                        this.toast(library::adding::import_notice(count, &import.name, import.skipped), cx);
                    }
                    Err(error) => this.toast(error.message, cx),
                }
                cx.emit(ModelEvent::Status);
            });
        })
        .detach();
    }

    /// Fills in palettes for images lacking one, two at a time, from a
    /// 96 × 96 decode off the UI thread (`usePalettes`).
    fn palettes(&mut self, cx: &mut Context<Self>) {
        if self.controller.readonly {
            return;
        }
        let free = 2usize.saturating_sub(self.palettes_pending.len());
        if free == 0 {
            return;
        }
        let todo: Vec<(String, PathBuf)> = self
            .controller
            .data
            .items
            .iter()
            .filter(|i| {
                i.deleted.is_none()
                    && i.palette.is_none()
                    && file_kind(&i.ext) == FileKind::Image
                    && !self.palettes_pending.contains(&i.id)
                    && !self.palettes_failed.contains(&i.id)
            })
            .take(free)
            .map(|i| (i.id.clone(), self.location.vault.join(item_path(&i.src))))
            .collect();
        for (id, path) in todo {
            self.palettes_pending.insert(id.clone());
            let task = cx.background_executor().spawn(async move {
                image_cache::decode::decode(&path, image_cache::Size::Exact(96, 96))
                    .ok()
                    .map(|bitmap| library::palette::extract_palette(&bitmap.to_rgba(), 8))
            });
            cx.spawn(async move |this, cx| {
                let palette = task.await;
                let _ = this.update(cx, |this, cx| {
                    this.palettes_pending.remove(&id);
                    match palette.filter(|p| !p.is_empty()) {
                        Some(palette) => this.act(cx, |c| {
                            c.annotate(&id, &library::controller::Annotation { palette: Some(palette), ..Default::default() })
                        }),
                        None => {
                            this.palettes_failed.insert(id);
                            this.palettes(cx);
                        }
                    }
                });
            })
            .detach();
        }
    }

    /// The panel to add files: the system's open panel (never in test runs).
    pub fn choose_files(&mut self, cx: &mut Context<Self>) {
        if crate::app_clipboard::is_test() {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Add".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = this.update(cx, |this, cx| this.add_paths(paths, cx));
            }
        })
        .detach();
    }

    /// The panel to choose an Eagle library (a folder ending in `.library`).
    pub fn choose_eagle(&mut self, cx: &mut Context<Self>) {
        if crate::app_clipboard::is_test() {
            return;
        }
        let paths =
            cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Import".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(source) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.import_eagle(source, cx));
            }
        })
        .detach();
    }

    /// ⌘V: files, images or an address on the clipboard.
    pub fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = crate::app_clipboard::read(cx) else { return };
        let pasted = crate::app_clipboard::pasted(&item);
        if !pasted.files.is_empty() {
            self.add_paths(pasted.files, cx);
        } else if !pasted.images.is_empty() {
            self.add_bytes(pasted.images, cx);
        } else {
            let text = pasted.text.trim().to_owned();
            if (text.starts_with("http://") || text.starts_with("https://")) && !text.contains(char::is_whitespace) {
                self.add_url(text, cx);
            }
        }
    }

    /// Delete permanently: the files go to the system Trash through the
    /// vault's file operations, so Files and the index follow.
    pub fn delete_files(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let root = self.location.vault.clone();
        let count = paths.len();
        let task = cx.background_executor().spawn(async move {
            let mut failed = 0;
            for path in &paths {
                let absolute = root.join(path);
                crate::images::thumbs::service().invalidate(&absolute);
                if crate::app_clipboard::is_test() {
                    // Test runs keep their own trash beside the vault.
                    let trash = root.with_file_name("Trash");
                    let _ = std::fs::create_dir_all(&trash);
                    if std::fs::rename(&absolute, trash.join(absolute.file_name().unwrap_or_default())).is_err() {
                        failed += 1;
                    }
                } else if crate::note_pane::trash(&absolute).is_err() {
                    failed += 1;
                }
            }
            crate::index::of(&root).touched(paths);
            failed
        });
        cx.spawn(async move |this, cx| {
            let failed = task.await;
            let _ = this.update(cx, |this, cx| {
                let deleted = count - failed;
                this.toast(if deleted == 1 { "Deleted 1 file".to_owned() } else { format!("Deleted {deleted} files") }, cx);
            });
        })
        .detach();
    }
}

pub struct LibraryView {
    pub model: Entity<LibraryModel>,
    sidebar: Entity<sidebar::Sidebar>,
    pub toolbar: Entity<toolbar::Toolbar>,
    pub grid: Entity<grid::LibraryGrid>,
    inspector: Entity<inspector::Inspector>,
    pub viewer: Option<Entity<viewer::LibraryViewer>>,
    /// Focus to move on the next frame (the viewer opened or closed).
    focus_next: Option<FocusHandle>,
    pub dialog: Option<dialogs::Dialog>,
    parsed: Option<ParsedLibrary>,
    written: Option<String>,
    pub error: Option<String>,
    first_dirty: Option<Instant>,
    commit_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<NoteAppletEvent> for LibraryView {}

impl LibraryView {
    pub fn new(location: NoteLocation, cx: &mut Context<Self>) -> Self {
        let model = cx.new(|_| LibraryModel::new(location));
        let this = cx.entity().downgrade();
        let sidebar = cx.new(|cx| sidebar::Sidebar::new(model.clone(), this.clone(), cx));
        let toolbar = cx.new(|cx| toolbar::Toolbar::new(model.clone(), this.clone(), cx));
        let grid = cx.new(|cx| grid::LibraryGrid::new(model.clone(), this.clone(), cx));
        let inspector = cx.new(|cx| inspector::Inspector::new(model.clone(), this.clone(), cx));
        let subscriptions = vec![cx.subscribe(&model, |this, _, event: &ModelEvent, cx| this.model_event(*event, cx))];
        LibraryView {
            model,
            sidebar,
            toolbar,
            grid,
            inspector,
            viewer: None,
            focus_next: None,
            dialog: None,
            parsed: None,
            written: None,
            error: None,
            first_dirty: None,
            commit_task: None,
            _subscriptions: subscriptions,
        }
    }

    fn model_event(&mut self, event: ModelEvent, cx: &mut Context<Self>) {
        match event {
            ModelEvent::Data => {
                if self.model.update(cx, |m, _| m.controller.take_edits()) {
                    self.schedule(cx);
                }
                cx.notify();
            }
            ModelEvent::View => cx.notify(),
            ModelEvent::Viewer => {
                let open = self.model.read(cx).controller.view.viewer.is_some();
                match (open, &self.viewer) {
                    (true, None) => {
                        let (model, this) = (self.model.clone(), cx.entity().downgrade());
                        let viewer = cx.new(|cx| viewer::LibraryViewer::new(model, this, cx));
                        // Keys go to the viewer from its first frame (the window needn't be active).
                        self.focus_next = Some(viewer.read(cx).focus_handle(cx));
                        self.viewer = Some(viewer);
                    }
                    (false, Some(_)) => {
                        self.viewer = None;
                        self.focus_next = Some(self.grid.read(cx).focus_handle().clone());
                    }
                    _ => {}
                }
                cx.notify();
            }
            ModelEvent::Status | ModelEvent::Selection => cx.notify(),
        }
    }

    /// The commit runs 400 ms after edits settle, and at most 2.5 s after the first.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let first = *self.first_dirty.get_or_insert(now);
        let delay = COMMIT_DELAY.min((first + COMMIT_MAX_WAIT).saturating_duration_since(now));
        self.commit_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(text) = this.serialize(cx) {
                    cx.emit(NoteAppletEvent::Changed(text));
                }
            });
        }));
    }

    fn serialize(&mut self, cx: &mut Context<Self>) -> Option<String> {
        drop(self.commit_task.take()?);
        self.first_dirty = None;
        let parsed = self.parsed.as_ref()?;
        let text = serialize_library(parsed, &self.model.read(cx).controller.data);
        self.written = Some(text.clone());
        Some(text)
    }

    pub fn show_source(&mut self, cx: &mut Context<Self>) {
        cx.emit(NoteAppletEvent::ShowSource);
    }

    pub fn follow(&mut self, path: &str, cx: &mut Context<Self>) {
        cx.emit(NoteAppletEvent::Follow {
            target: format!("[[{path}]]"),
            options: crate::host::LinkOptions { keep: true, ..Default::default() },
        });
    }

    pub fn reveal(&mut self, path: &str, cx: &mut Context<Self>) {
        cx.emit(NoteAppletEvent::Reveal(path.to_owned()));
    }

    pub fn open_dialog(&mut self, dialog: dialogs::Dialog, cx: &mut Context<Self>) {
        self.dialog = Some(dialog);
        cx.notify();
    }

    pub fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog = None;
        let focus = self.grid.read(cx).focus_handle().clone();
        window.focus(&focus, cx);
        cx.notify();
    }
}

impl NoteApplet for LibraryView {
    fn load(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.written.as_deref() == Some(text) {
            return;
        }
        match parse_library(text) {
            Ok(parsed) => {
                let data = parsed.data.clone();
                if let Some(files) = parsed.files.clone() {
                    self.model.update(cx, |m, _| m.files = files);
                }
                self.parsed = Some(parsed);
                self.written = Some(text.to_owned());
                self.error = None;
                self.model.update(cx, |m, cx| {
                    m.controller.load(data);
                    m.controller.take_edits();
                    m.changed(cx);
                });
            }
            Err(error) => {
                self.parsed = None;
                self.error = Some(error.0);
                self.model.update(cx, |m, _| m.controller.readonly = true);
            }
        }
        cx.notify();
    }

    fn commit(&mut self, cx: &mut Context<Self>) -> Option<String> {
        self.serialize(cx)
    }

    fn pending(&self) -> bool {
        self.commit_task.is_some()
    }

    fn set_editable(&mut self, editable: bool, cx: &mut Context<Self>) {
        let readonly = !editable || self.error.is_some();
        self.model.update(cx, |m, cx| {
            if m.controller.readonly != readonly {
                m.controller.readonly = readonly;
                cx.emit(ModelEvent::View);
                m.palettes(cx);
            }
        });
    }

    fn set_path(&mut self, note: &str, cx: &mut Context<Self>) {
        self.model.update(cx, |m, _| m.location.note = note.to_owned());
    }
}

impl Focusable for LibraryView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.grid.read(cx).focus_handle().clone()
    }
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(focus) = self.focus_next.take() {
            window.focus(&focus, cx);
        }
        let colors = *::ui::colors(cx);
        if let Some(error) = self.error.clone() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(12.))
                .p(px(32.))
                .bg(colors.document)
                .text_color(colors.foreground)
                .child(format!("This library couldn’t be opened. {error}"))
                .child(
                    div()
                        .id("library-source")
                        .px(px(12.))
                        .py(px(7.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(colors.border)
                        .cursor_pointer()
                        .child("Open Markdown source")
                        .on_click(cx.listener(|this, _, _, cx| this.show_source(cx))),
                )
                .into_any_element();
        }
        let model = self.model.read(cx);
        let view = &model.controller.view;
        let (show_sidebar, show_inspector) = (view.show_sidebar, view.show_inspector);
        let status = model.status.clone();
        let importing = model.importing;
        let files = model.files.clone();
        let dragging = model.dragging.as_ref().map(|(ids, at)| (ids.len(), *at));
        let narrow = model.narrow;
        let measure = {
            let model = self.model.clone();
            canvas(
                move |bounds, _, cx| {
                    let narrow = bounds.size.width <= px(760.);
                    model.update(cx, |m, cx| {
                        if m.narrow != narrow {
                            m.narrow = narrow;
                            cx.emit(ModelEvent::View);
                        }
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full()
        };
        let main = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .relative()
            .overflow_hidden()
            .child(self.toolbar.clone())
            .child(
                div().flex_1().min_h_0().relative().child(AnyView::from(self.grid.clone()).cached(StyleRefinement::default().size_full())),
            )
            // `.library-viewer`: over the whole centre panel, its toolbar included.
            .children(self.viewer.clone().map(|v| div().absolute().inset_0().child(v)));
        div()
            .size_full()
            .relative()
            .flex()
            .bg(colors.document)
            .text_color(colors.foreground)
            .text_size(px(13.))
            .on_action(cx.listener(|this, _: &PasteFiles, _, cx| this.model.update(cx, |m, cx| m.paste(cx))))
            .child(measure)
            // A cached view is laid out by its style alone (its contents aren't
            // rendered to measure them), so the panels' widths are given here.
            .when(show_sidebar, |d| {
                d.child(AnyView::from(self.sidebar.clone()).cached(StyleRefinement::default().w(px(232.)).flex_shrink_0().h_full()))
            })
            .child(main)
            .when(show_inspector, |d| {
                let inspector =
                    AnyView::from(self.inspector.clone()).cached(StyleRefinement::default().w(px(280.)).flex_shrink_0().h_full());
                // Narrow, the inspector floats over the grid's right edge.
                if narrow {
                    d.child(div().absolute().top_0().bottom_0().right_0().occlude().shadow_lg().child(inspector))
                } else {
                    d.child(inspector)
                }
            })
            .children(status.map(|status| {
                div().absolute().bottom(px(16.)).left_0().right_0().flex().justify_center().child(
                    div()
                        .px(px(12.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .bg(colors.surface)
                        .border_1()
                        .border_color(colors.border)
                        .text_size(px(12.))
                        .child(status),
                )
            }))
            .children(importing.map(|(done, total)| dialogs::importing(done, total, &files, &colors)))
            .children(dragging.map(|(count, at)| {
                div()
                    .absolute()
                    .left(at.x - px(8.))
                    .top(at.y - px(8.))
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(10.))
                    .bg(colors.accent)
                    .text_color(colors.accent_foreground)
                    .text_size(px(11.))
                    .child(if count == 1 { "1 item".to_owned() } else { format!("{count} items") })
            }))
            .children(self.dialog.as_ref().map(|dialog| dialog.render(cx)))
            .into_any_element()
    }
}

/// A [`Field`](ui::TextInput) in the theme's text colour (a
/// new field's text is transparent until its owner sets one).
pub fn text_field(
    placeholder: &str,
    value: &str,
    size: f32,
    window: &mut Window,
    cx: &mut Context<ui::TextInput>,
    on_change: impl Fn(String, &mut Window, &mut App) + 'static,
) -> ui::TextInput {
    let mut field = ui::TextInput::sized(placeholder, value, size, window, cx, on_change);
    field.set_color(::ui::colors(cx).foreground);
    field
}

/// `scopeName`'s icon for a view or a folder row.
pub fn scope_patch(scope: library::query::Scope) -> ViewPatch {
    ViewPatch { scope: Some(scope), ..Default::default() }
}
