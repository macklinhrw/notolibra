//! Media embeds: images (vault attachments and http(s) addresses), drawings
//! from their cached previews, blocks, and failures, as inline boxes on
//! their line, the way the Electron editor's `MediaWidget`
//! (src/editor/media-widget.ts) mounts `mountMedia` (src/media/preview.ts)
//! and `mountDrawingEmbed` (src/drawings/embed.ts).
//!
//! - **Loading** runs on the background executor: attachment resolution as
//!   `readAttachment` (electron/vault-media.ts), decoding through gpui
//!   (PNG, JPEG, GIF's first frame, WebP, BMP, and SVG rasterized at 2x).
//! - **Cache:** loads nothing visible needs are kept up to
//!   `createMediaLoader`'s limits (32 MB of data-URL bytes or 12 entries),
//!   then dropped together, as its cache is cleared.
//! - **Geometry** follows the CSS: `.media-embed` is an inline block with 8px
//!   margins above and below, aligned to the top of its row; its picture
//!   gets `max-width: 100%; max-height: 70vh` (`embeds::image_box`) and 3px
//!   corners. Failures are `.media-failed` boxes (1px border, 8px 10px
//!   padding, 4px corners) with the 13px status and the Edit embed button.
//! - **Drawings** never load a drawing engine: the preview image cached for
//!   the drawing's content revision and size tier is read (`crate::drawing::
//!   previews`: the app's own cache, else the one the Electron app keeps), and
//!   a miss renders it on the preview threads, off the UI thread, while the
//!   reserved box waits.
//! - **PDF regions** (`pdfEmbed`, src/pdf/embed.ts): the page region drawn
//!   by the platform's PDF renderer (`super::platform`) at the embed's width
//!   and up to 2x, darkened by `.pdf-region-embed img`'s CSS filter. A click
//!   opens the PDF there.
//! - **Sheet music** (`![[Song.musicxml]]`, `.mxl`; docs/sheet-music.md):
//!   engraved by the `score` crate (Verovio) as wide as the column, in the
//!   note's text colour, every page stacked, without the 70vh cap pictures
//!   have; a resize across a 40px step or a theme change engraves it again.
//! - **Live scores** (`![[Song.ly]]`): the box is reserved here at the
//!   height the score editor last measured; the note editor lays out and
//!   paints the editor itself in it (`NoteEditor::live_scores`), so it's
//!   edited in place and scrolls with the text.
//! - **Audio and video** (`<audio controls>`, `<video controls
//!   preload="metadata">`): the player's box with its first frame and
//!   Chromium's controls, playing through the platform's media framework
//!   (`super::embed_ui`).
//! - **Nearby only:** embeds load once their line is within 1000px of the
//!   viewport, CodeMirror's viewport margin (its widgets mount only there).
//! - **Changed files** load again in place: what each embed read is checked
//!   every 1.5 s (the loader's `refresh` after the vault changes), and the
//!   old picture stays until the new one is ready, as drawing embeds keep
//!   theirs (`mountDrawingEmbed`). A new size of a drawing or PDF region
//!   scales the current picture until the sharper one arrives.
//! - **Tables and callouts** show embeds too (`.table-cell-markdown
//!   .media-embed { max-width: 280px }`), without resizing or Edit embed, as
//!   their Markdown renderer mounts them; their players and PDF
//!   regions work as on any line.

use super::layout::{self, LineDecorations, Metrics};
use super::theme::Theme;
use super::view::NoteEditor;
use gpui::{App, Bounds, Context, Corners, Hsla, Pixels, Point, RenderImage, SvgRenderer, Window, point, px, size};
use gpui_kit::gpui;
use live_preview::Widget;
use note_model::embeds::{self, EmbedSpec, LoadPlan, MediaKind};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

/// `createMediaLoader`'s cache limits.
const CACHE_BYTES: usize = 32 * 1024 * 1024;
const CACHE_ENTRIES: usize = 12;
/// A live score's box before its editor has measured itself.
pub const LIVE_SCORE_HEIGHT: f32 = 120.;

/// What an embed has loaded.
#[derive(Debug)]
pub enum Content {
    Loading,
    Image {
        image: Arc<RenderImage>,
        natural: (f32, f32),
    },
    Drawing(DrawingPreview),
    /// Another note's block (`LiveBlock`): its note's title, and its
    /// Markdown or why it can't be shown.
    Block {
        title: String,
        result: Result<String, String>,
    },
    /// A PDF region: the drawn crop, its CSS width and the link a click
    /// follows (`brain-note:/path#fragment`).
    Pdf {
        image: Arc<RenderImage>,
        width: f32,
        link: String,
    },
    /// Audio or video.
    Media(MediaInfo),
    /// An engraved score (MusicXML): its pages stacked, at its size in points.
    Score {
        image: Arc<RenderImage>,
        natural: (f32, f32),
    },
    /// A `.ly` score edited in place: its vault path and the height its
    /// editor last measured.
    LiveScore {
        path: String,
        height: f32,
    },
    Failed(String),
}

/// An audio or video embed's file, as `preload="metadata"` reads it: its
/// address, length and (video) first frame and size.
#[derive(Debug)]
pub struct MediaInfo {
    pub url: String,
    pub video: bool,
    pub duration: f64,
    pub poster: Option<Arc<RenderImage>>,
    pub natural: (f32, f32),
}

/// A drawing embed's preview: its info (for the reserved box) and the cached
/// image, when there is one.
#[derive(Debug)]
pub struct DrawingPreview {
    /// While its preview loads or renders (the box is the index's size for the drawing).
    pub pending: bool,
    pub info: embeds::DrawingInfo,
    pub image: Option<Arc<RenderImage>>,
}

/// One embed on a line, as layout sees it.
#[derive(Clone, Debug)]
pub struct EmbedView {
    /// Line-relative start of the embed's source.
    pub from: u32,
    pub spec: EmbedSpec,
    pub content: Arc<Content>,
    /// A block's lines with their decorations (block embeds).
    pub block: Vec<(String, LineDecorations)>,
    /// `70vh`, in pixels.
    pub max_height: f32,
    /// Resize mode's box while it differs from the source (`style.width`
    /// and `style.height` before they are written).
    pub size: Option<(f32, f32)>,
    /// In a table cell (`max-width: 280px`).
    pub cell: bool,
    /// Which embed of the same file this is, counting from the note's start
    /// (each plays on its own). Numbered by [`MediaCache::finish`].
    pub instance: u32,
    /// Changes whenever any of the above but `instance` does.
    pub key: u64,
    /// The cache entry (or family, while it waits) the embed keeps in use.
    pub cache: String,
}

impl PartialEq for EmbedView {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.from == other.from
    }
}

/// Where embeds load from: the vault, the note (vault-relative), the vault's
/// notes (for drawings and blocks) and the drawing preview directory.
#[derive(Default)]
pub struct MediaCache {
    vault: Option<PathBuf>,
    note: String,
    paths: Arc<Vec<String>>,
    /// `paths` indexed, for resolving each embed's drawing.
    lookup: Arc<embeds::PathIndex>,
    previews: Option<PathBuf>,
    entries: HashMap<String, Arc<Content>>,
    /// Data-URL bytes of each loaded entry, as the Electron cache counts.
    bytes: HashMap<String, usize>,
    /// The latest load of each family (a key without its size), shown while
    /// another size or a changed file of it loads.
    shown: HashMap<String, Arc<Content>>,
    /// The files each load read and their stamps then, to reload changes.
    deps: HashMap<String, Vec<(PathBuf, Option<Stamp>)>>,
    watch: Option<gpui::Subscription>,
    /// Each attachment target's drawing (`embeds::drawing_target`), until
    /// the paths or the note change: resolving one scans every vault path,
    /// and every refresh asks for every embed (with 300 embeds in a
    /// 30,000-note vault, 13 ms a keystroke; October 20, 2026).
    drawings: HashMap<String, Option<(String, Option<String>)>>,
    /// The box each embed not loaded yet reserves, with the drawing it was
    /// read from, until that drawing changes: reading it takes the index's
    /// lock, which an autosave's update holds for tens of milliseconds. A
    /// new box is a new embed to the layout, so they're kept otherwise.
    placeholders: HashMap<String, (Option<String>, Arc<Content>)>,
    /// Cache keys whose load is under way.
    loading: HashSet<String>,
    /// Lines whose embeds wait to come near the viewport, with the cache
    /// key each waits for.
    deferred: Vec<(usize, String)>,
    /// Lines with an embed of a block of this note (`![[#^id]]`), which
    /// shows text from elsewhere in it.
    same_note: Vec<usize>,
    /// What computed contents last were (blocks of this note by id and
    /// text, refusals by message), so the same content is the same `Arc`:
    /// an embed's key holds its content's address, and a new one each
    /// refresh would lay its line out again every time.
    computed: HashMap<String, (Arc<Content>, Vec<(String, LineDecorations)>)>,
    /// Bumped by a new source, so loads for the old one are dropped.
    epoch: u64,
    pub(super) changed: bool,
    viewport: f32,
    retired: Vec<Arc<RenderImage>>,
    /// Resize mode, hover and players (`super::embed_ui`).
    pub(super) ui: super::embed_ui::EmbedUi,
    /// The colour (`#rrggbb`) and width scores are engraved in.
    score_style: (String, f32),
    /// Whether the last refresh showed a score.
    pub(super) has_scores: bool,
    /// Live scores' heights, as their editors measured them.
    pub(super) live_heights: HashMap<String, f32>,
}

impl MediaCache {
    /// For verification runs: the messages of the loads that failed.
    pub fn failures_for_test(&self) -> Vec<String> {
        self.entries
            .values()
            .filter_map(|c| match c.as_ref() {
                Content::Failed(message) => Some(message.clone()),
                _ => None,
            })
            .collect()
    }
}

/// A file's modification time and length.
type Stamp = (std::time::SystemTime, u64);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// What an embed not loaded yet shows: a drawing reserves its real box
/// from the vault index, so the note never reflows. Kept per key in
/// `placeholders` (`MediaCache::placeholders`).
fn placeholder(placeholders: &mut HashMap<String, (Option<String>, Arc<Content>)>, key: &str, job: &Job) -> Arc<Content> {
    if let Some((_, content)) = placeholders.get(key) {
        return content.clone();
    }
    let drawing = match job {
        Job::Attachment { drawing: Some((path, _)), .. } => Some(path.clone()),
        _ => None,
    };
    let content = match job {
        Job::Attachment { vault, drawing: Some((path, frame)), .. } => crate::index::of(vault)
            .note(path)
            .and_then(|record| record.drawing.clone())
            .map(|meta| {
                let summary = embeds::DrawingSummary { width: meta.width, height: meta.height, frames: meta.frames };
                let info = embeds::drawing_info(path, &meta.revision, &summary, frame.as_deref());
                Arc::new(Content::Drawing(DrawingPreview { pending: true, info, image: None }))
            })
            .unwrap_or_else(|| Arc::new(Content::Loading)),
        _ => Arc::new(Content::Loading),
    };
    placeholders.insert(key.to_owned(), (drawing, content.clone()));
    content
}

/// A cache key's family: the key without its `|size` part.
fn family(key: &str) -> &str {
    key.split('|').next().unwrap_or(key)
}

/// CodeMirror's viewport margin: lines this far outside the view are drawn.
const NEAR: f32 = 1000.;

/// The lines within [`NEAR`] of the view, from the last layout's line tops
/// (`content_top` is where line tops start, relative to the view's top).
/// `None` before there is a layout.
pub fn near_lines(tops: &[Pixels], content_top: Pixels, view_height: Pixels) -> Option<Range<usize>> {
    if tops.is_empty() || view_height <= px(0.) {
        return None;
    }
    let first = tops.partition_point(|top| *top <= -content_top - px(NEAR)).saturating_sub(1);
    let last = tops.partition_point(|top| *top < view_height - content_top + px(NEAR));
    Some(first..last.max(first + 1))
}

/// What changed for embeds since the last refresh ([`MediaCache::take_changed`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct MediaChanges {
    /// The window's height (`70vh`) is new: every embed's box may change.
    pub resized: bool,
    /// A load finished, or waiting embeds came near the view: the lines
    /// with embeds show something new.
    pub loads: bool,
}

impl MediaChanges {
    pub fn any(&self) -> bool {
        self.resized || self.loads
    }
}

impl MediaCache {
    /// The note's text colour and the column's music width, for scores.
    pub fn set_score_style(&mut self, colour: String, width: f32) {
        self.score_style = (colour, width);
    }

    /// What changed for embeds since the last call.
    pub fn take_changed(&mut self, viewport_height: f32, near: Option<&Range<usize>>) -> MediaChanges {
        let resized = self.viewport != viewport_height;
        self.viewport = viewport_height;
        let arrived = near.is_some_and(|near| self.deferred.iter().any(|(line, _)| near.contains(line)));
        MediaChanges { resized, loads: std::mem::take(&mut self.changed) | arrived }
    }

    /// Forgets which lines wait and which show this note's blocks: every
    /// line is given its embeds again.
    pub fn forget_lines(&mut self) {
        self.deferred.clear();
        self.same_note.clear();
    }

    /// Lines whose embeds wait to come near the view.
    pub fn deferred(&self) -> Vec<usize> {
        self.deferred.iter().map(|(line, _)| *line).collect()
    }

    /// Lines stop waiting for what is already loading or loaded (a line
    /// nearer the view started it): what they show doesn't depend on which
    /// line came first, and a load's end updates every line with embeds.
    pub fn prune_deferred(&mut self) {
        let entries = &self.entries;
        self.deferred.retain(|(_, key)| !entries.contains_key(key));
    }

    /// Lines showing a block of this note ([`Self::same_note`]'s field).
    pub fn same_note(&self) -> &[usize] {
        &self.same_note
    }

    /// The text's lines changed: lines `old` became `new` (the same start),
    /// and the ones after moved with them. Lines in `old` are forgotten
    /// (they are decorated again).
    pub fn splice_lines(&mut self, old: &Range<usize>, new: &Range<usize>) {
        let moved = |line: usize| if line >= old.end { line - old.end + new.end } else { line };
        self.deferred.retain(|(line, _)| !old.contains(line));
        for (line, _) in self.deferred.iter_mut() {
            *line = moved(*line);
        }
        self.same_note.retain(|line| !old.contains(line));
        for line in self.same_note.iter_mut() {
            *line = moved(*line);
        }
    }

    fn clear(&mut self) {
        for (_, content) in self.entries.drain().chain(self.shown.drain()) {
            retire(&content, &mut self.retired);
        }
        self.bytes.clear();
        self.deps.clear();
        self.deferred.clear();
        self.same_note.clear();
        self.computed.clear();
        self.loading.clear();
        self.drawings.clear();
        self.placeholders.clear();
        self.ui.clear();
    }

    /// Files changed on disk: their embeds load again, showing what they
    /// showed until then.
    fn reload(&mut self, keys: &[String]) {
        for key in keys {
            if let Some(content) = self.entries.remove(key) {
                self.shown.insert(family(key).to_owned(), content);
            }
            self.bytes.remove(key);
            self.deps.remove(key);
        }
        self.changed = true;
    }

    /// Reloads embeds whose files changed: the vault index's change
    /// events name the files (until October 18, 2026 every embed's files
    /// were stated every 1.5 s).
    fn watch(vault: &Path, cx: &mut Context<NoteEditor>) -> gpui::Subscription {
        let service = crate::index::IndexService::of(vault, cx);
        cx.subscribe(&service, |editor: &mut NoteEditor, _, change: &std::sync::Arc<vault_index::Change>, cx| {
            let Some(vault) = editor.media.vault.clone() else { return };
            if change.entries.is_empty() {
                return;
            }
            editor.media.placeholders.retain(|_, (drawing, _)| drawing.as_ref().is_none_or(|path| !change.entries.contains(path)));
            let touched: HashSet<PathBuf> = change.entries.iter().map(|p| vault.join(p)).collect();
            let changed: Vec<String> = editor
                .media
                .deps
                .iter()
                .filter(|(_, deps)| deps.iter().any(|(path, then)| touched.contains(path) && stamp(path) != *then))
                .map(|(key, _)| key.clone())
                .collect();
            if !changed.is_empty() {
                log::debug!("media: reloading {changed:?}");
                editor.media.reload(&changed);
                cx.notify();
            }
        })
    }

    /// The vault's Markdown paths, for drawing and block embeds.
    pub fn set_paths(&mut self, paths: Vec<String>) {
        self.lookup = Arc::new(embeds::PathIndex::new(&paths));
        self.paths = Arc::new(paths);
        self.drawings.clear();
    }

    /// [`Self::set_paths`], with a list every pane shares.
    /// `lookup` is `paths` indexed (`embeds::PathIndex::new`).
    pub fn set_shared_paths(&mut self, paths: Arc<Vec<String>>, lookup: Arc<embeds::PathIndex>) {
        if !Arc::ptr_eq(&self.paths, &paths) {
            self.drawings.clear();
        }
        self.paths = paths;
        self.lookup = lookup;
    }

    /// Gives every embed in lines `first..` (whose ranges are `lines` and
    /// decorations `split`) what has loaded for it, starting loads for new
    /// ones; [`Self::finish`] then does what depends on every line. Embeds
    /// are widgets only in live preview and Reading view, so this runs only
    /// there. `near` is [`near_lines`] (or the first lines before a layout
    /// exists): embeds elsewhere wait.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_lines(
        &mut self,
        text: &str,
        tree: &markdown::Tree,
        lines: &[Range<u32>],
        first: usize,
        split: &mut [LineDecorations],
        max_height: f32,
        scale: f32,
        near: &Range<usize>,
        cx: &mut Context<NoteEditor>,
    ) {
        let these = first..first + lines.len();
        self.deferred.retain(|(line, _)| !these.contains(line));
        self.same_note.retain(|line| !these.contains(line));
        let preview = self.ui.preview();
        for (offset, decorations) in split.iter_mut().enumerate().take(lines.len()) {
            let index = first + offset;
            if decorations.hidden {
                continue;
            }
            let load = near.contains(&index);
            if let Some(block) = decorations.block.as_mut() {
                // Unique unless a layout still holds it; then it's copied.
                let block = Rc::make_mut(block);
                self.apply_block(block, text, tree, max_height, scale, (load, index), cx);
                continue;
            }
            let mut views = Vec::new();
            for replacement in &mut decorations.replacements {
                let Some(spec) = self.embed_spec(replacement) else { continue };
                let (content, block, cache) = self.content(&spec, text, tree, scale, (load, index), cx);
                let at = lines[offset].start + replacement.from;
                let size = preview.filter(|(from, _)| *from == at).map(|(_, size)| size);
                views.push(Rc::new(embed_view(replacement.from, spec, content, block, max_height, size, false, cache)));
            }
            decorations.embeds = views;
        }
    }

    /// After lines were given their embeds: numbers the players of each
    /// file in document order, keeps the cache to what the lines show (as
    /// the Electron one is bounded), and drops what nothing shows.
    pub fn finish(&mut self, lines: &mut [LineDecorations], guessed: bool, window: &mut Window, cx: &mut Context<NoteEditor>) {
        let mut used: HashSet<String> = HashSet::new();
        let mut urls = HashSet::new();
        let mut players: HashMap<String, u32> = HashMap::new();
        for decorations in lines.iter_mut().filter(|d| !d.hidden) {
            for view in decorations.embeds.iter_mut() {
                used.insert(view.cache.clone());
                if let Content::Media(info) = &*view.content {
                    let url = info.url.clone();
                    let count = players.entry(url.clone()).or_insert(0);
                    let instance = *count;
                    *count += 1;
                    urls.insert(super::embed_ui::player_key(&url, instance));
                    if view.instance != instance {
                        Rc::make_mut(view).instance = instance;
                    }
                }
            }
            if let Some(block) = &mut decorations.block {
                // Players in a table or callout are numbered in turn too,
                // so each keeps its own player.
                let mut wanted = Vec::new();
                block_embeds(block, &mut |view| {
                    used.insert(view.cache.clone());
                    if let Content::Media(info) = &*view.content {
                        let count = players.entry(info.url.clone()).or_insert(0);
                        urls.insert(super::embed_ui::player_key(&info.url, *count));
                        wanted.push(*count);
                        *count += 1;
                    }
                });
                let mut current = Vec::new();
                block_embeds(block, &mut |view| {
                    if matches!(*view.content, Content::Media(_)) {
                        current.push(view.instance);
                    }
                });
                if current != wanted {
                    let mut wanted = wanted.into_iter();
                    block_embeds_mut(Rc::make_mut(block), &mut |view| {
                        if matches!(*view.content, Content::Media(_))
                            && let Some(instance) = wanted.next()
                        {
                            Rc::make_mut(view).instance = instance;
                        }
                    });
                }
            }
        }
        used.remove("");
        self.prune_deferred();
        // Loads nothing shows any more are a cache, bounded as the Electron one.
        let idle: Vec<String> = self.entries.keys().filter(|key| !used.contains(*key)).cloned().collect();
        let idle_bytes: usize = idle.iter().filter_map(|key| self.bytes.get(key)).sum();
        if idle_bytes > CACHE_BYTES || idle.len() > CACHE_ENTRIES {
            for key in idle {
                if let Some(content) = self.entries.remove(&key) {
                    retire(&content, &mut self.retired);
                }
                self.bytes.remove(&key);
                self.deps.remove(&key);
            }
        }
        let families: HashSet<&str> = used.iter().map(|key| family(key)).collect();
        let stale: Vec<String> = self.shown.keys().filter(|f| !families.contains(f.as_str())).cloned().collect();
        for key in stale {
            if let Some(content) = self.shown.remove(&key) {
                retire(&content, &mut self.retired);
            }
        }
        self.ui.retain_players(&urls);
        for image in self.retired.drain(..) {
            let _ = window.drop_image(image);
        }
        if guessed && !self.deferred.is_empty() {
            // The next frame has a layout to say which of these are near.
            cx.notify();
        }
        if self.watch.is_none()
            && let Some(vault) = self.vault.clone()
        {
            self.watch = Some(Self::watch(&vault, cx));
        }
    }

    /// The embed a replacement shows, or `None` (block references become
    /// links until the block runtime's inline previews are ported).
    fn embed_spec(&self, replacement: &mut live_preview::Replacement) -> Option<EmbedSpec> {
        let Some(Widget::Embed { target, label, wiki }) = &replacement.widget else { return None };
        let spec = embeds::embed_spec(target, label, *wiki);
        if spec.reference {
            let shown = target.trim_start_matches("brain-block-ref:").to_owned();
            replacement.widget = Some(Widget::Link {
                from: replacement.from,
                target: format!("brain-note:{}", encode_uri_component(&shown)),
                label: shown,
                tag: None,
            });
            return None;
        }
        Some(spec)
    }

    /// Embeds in a table's cells and a callout's body. Their contents join
    /// the block's key, so it lays out again when they load.
    #[allow(clippy::too_many_arguments)]
    fn apply_block(
        &mut self,
        block: &mut super::blocks::BlockSpec,
        text: &str,
        tree: &markdown::Tree,
        max_height: f32,
        scale: f32,
        place: (bool, usize),
        cx: &mut Context<NoteEditor>,
    ) {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        // From the key the block had before embeds, so applying again gives
        // the same key.
        block.base_key.hash(&mut hasher);
        let mut lines: Vec<(&mut LineDecorations, bool)> = match &mut block.kind {
            super::blocks::BlockKind::Table(table) => table.rows.iter_mut().flatten().map(|(_, decorations)| (decorations, true)).collect(),
            super::blocks::BlockKind::Callout(callout) => callout.body.iter_mut().map(|(_, decorations, _)| (decorations, false)).collect(),
            _ => Vec::new(),
        };
        for (decorations, cell) in &mut lines {
            let mut views = Vec::new();
            for replacement in &mut decorations.replacements {
                let Some(spec) = self.embed_spec(replacement) else { continue };
                let (content, nested, cache) = self.content(&spec, text, tree, scale, place, cx);
                let view = embed_view(replacement.from, spec, content, nested, max_height, None, *cell, cache);
                view.key.hash(&mut hasher);
                views.push(Rc::new(view));
            }
            decorations.embeds = views;
        }
        drop(lines);
        block.key = hasher.finish();
    }

    /// A computed content, the same `Arc` while `key` (all it depends on) is.
    fn computed(
        &mut self,
        key: String,
        make: impl FnOnce() -> (Content, Vec<(String, LineDecorations)>),
    ) -> (Arc<Content>, Vec<(String, LineDecorations)>) {
        if let Some((content, lines)) = self.computed.get(&key) {
            return (content.clone(), lines.clone());
        }
        if self.computed.len() > 256 {
            self.computed.clear();
        }
        let (content, lines) = make();
        let content = Arc::new(content);
        self.computed.insert(key, (content.clone(), lines.clone()));
        (content, lines)
    }

    /// The content for `spec`: computed now (same-note blocks, refusals) or
    /// loaded (started here when it isn't yet, if `place` says its line is
    /// near the view; else the line waits in `deferred`).
    #[allow(clippy::too_many_arguments)]
    fn content(
        &mut self,
        spec: &EmbedSpec,
        text: &str,
        tree: &markdown::Tree,
        scale: f32,
        (load, line): (bool, usize),
        cx: &mut Context<NoteEditor>,
    ) -> (Arc<Content>, Vec<(String, LineDecorations)>, String) {
        let Some(vault) = self.vault.clone() else {
            let (content, lines) = self.computed("loading".into(), || (Content::Loading, Vec::new()));
            return (content, lines, String::new());
        };
        let note = self.note.clone();
        let job = match embeds::load_plan(spec, &note) {
            LoadPlan::SameNoteBlock(id) => {
                let title = note_title(&note);
                if self.same_note.last() != Some(&line) {
                    self.same_note.push(line);
                }
                let markdown = embeds::block_content(text, &id, tree);
                let key = format!("block\u{0}{id}\u{0}{}", markdown.as_deref().unwrap_or("\u{0}missing"));
                let (content, lines) = self.computed(key, move || match markdown {
                    Some(markdown) => {
                        let lines = block_lines(&markdown);
                        (Content::Block { title, result: Ok(markdown) }, lines)
                    }
                    None => (Content::Block { title, result: Err(BLOCK_MISSING.into()) }, Vec::new()),
                });
                return (content, lines, String::new());
            }
            LoadPlan::Error(message) => {
                let (content, lines) = self.computed(format!("failed\u{0}{message}"), move || (Content::Failed(message), Vec::new()));
                return (content, lines, String::new());
            }
            LoadPlan::Pdf => Job::Pdf { vault, note: note.clone(), target: spec.target.clone(), width: spec.width, scale },
            LoadPlan::Web { url, kind: kind @ (MediaKind::Audio | MediaKind::Video) } => {
                Job::WebMedia { url, video: kind == MediaKind::Video }
            }
            LoadPlan::Web { url, .. } => Job::Web { url },
            LoadPlan::Block { target } => Job::Block { vault, note: note.clone(), paths: self.paths.clone(), target },
            LoadPlan::Attachment(target) if target.to_ascii_lowercase().ends_with(".ly") => {
                let is_file = |path: &str| safe_path(&vault, path).is_some_and(|p| p.is_file());
                let resolved = embeds::resolve_attachment(&note, &target, is_file, |name| files_named(&vault, &note, name));
                let (key, content) = match resolved {
                    Ok((path, _, _)) => {
                        let height = self.live_heights.get(&path).copied().unwrap_or(LIVE_SCORE_HEIGHT);
                        (format!("live-score\u{0}{path}\u{0}{height}"), Content::LiveScore { path, height })
                    }
                    Err(error) => (format!("failed\u{0}{}", error.message), Content::Failed(error.message.into())),
                };
                let (content, lines) = self.computed(key, move || (content, Vec::new()));
                return (content, lines, String::new());
            }
            LoadPlan::Attachment(target) if embeds::media_type(&target).is_some_and(|(_, kind)| kind == MediaKind::Score) => {
                self.has_scores = true;
                Job::Score { vault, note: note.clone(), target, colour: self.score_style.0.clone(), width: self.score_style.1 }
            }
            LoadPlan::Attachment(target) => Job::Attachment {
                drawing: match self.drawings.get(&spec.target) {
                    Some(drawing) => drawing.clone(),
                    None => {
                        let drawing = embeds::drawing_target_in(&self.lookup, &note, &spec.target);
                        self.drawings.insert(spec.target.clone(), drawing.clone());
                        drawing
                    }
                },
                width: spec.width,
                previews: self.previews.clone().unwrap_or_else(drawing_previews_dir),
                scale,
                vault,
                note: note.clone(),
                target,
            },
        };
        let key = job.key();
        let mut cache = key.clone();
        let content = match self.entries.get(&key) {
            // Loading again (the file changed): what showed until now, on
            // every pass until the load ends, not only the one that began it.
            Some(content) if self.loading.contains(&key) => self.shown.get(family(&key)).cloned().unwrap_or_else(|| content.clone()),
            Some(content) => content.clone(),
            None if !load => {
                self.deferred.push((line, key.clone()));
                cache = family(&key).to_owned();
                self.shown.get(family(&key)).cloned().unwrap_or_else(|| placeholder(&mut self.placeholders, &key, &job))
            }
            None => {
                let loading = placeholder(&mut self.placeholders, &key, &job);
                self.entries.insert(key.clone(), loading.clone());
                let epoch = self.epoch;
                let svg = cx.svg_renderer();
                let started = std::time::Instant::now();
                let loaded = key.clone();
                self.loading.insert(key.clone());
                let task = cx.background_executor().spawn(async move {
                    let (content, bytes, read) = job.run(&svg).await;
                    let deps: Vec<(PathBuf, Option<Stamp>)> = read
                        .into_iter()
                        .map(|path| {
                            let then = stamp(&path);
                            (path, then)
                        })
                        .collect();
                    (content, bytes, deps)
                });
                cx.spawn(async move |editor, cx| {
                    let (content, bytes, deps) = task.await;
                    let key = loaded;
                    log::debug!("media: loaded {key} in {:?}", started.elapsed());
                    let _ = editor.update(cx, |editor, cx| {
                        let media = &mut editor.media;
                        if media.epoch != epoch {
                            return;
                        }
                        let content = Arc::new(content);
                        if let Some(old) = media.entries.insert(key.clone(), content.clone()) {
                            retire(&old, &mut media.retired);
                        }
                        media.shown.insert(family(&key).to_owned(), content);
                        media.loading.remove(&key);
                        media.bytes.insert(key.clone(), bytes);
                        if !deps.is_empty() {
                            media.deps.insert(key, deps);
                        }
                        media.changed = true;
                        cx.notify();
                    });
                })
                .detach();
                // A new size or a changed file of what's showing: keep it
                // until this load is done.
                self.shown.get(family(&key)).cloned().unwrap_or(loading)
            }
        };
        let lines = match &*content {
            Content::Block { result: Ok(markdown), .. } => block_lines(markdown),
            _ => Vec::new(),
        };
        (content, lines, cache)
    }
}

/// Calls `f` with every embed in a table's cells or a callout's body (the
/// embeds [`MediaCache::apply_lines`] gives a block).
pub(super) fn block_embeds(block: &super::blocks::BlockSpec, f: &mut dyn FnMut(&EmbedView)) {
    let lines: Vec<&LineDecorations> = match &block.kind {
        super::blocks::BlockKind::Table(table) => table.rows.iter().flatten().map(|(_, decorations)| decorations).collect(),
        super::blocks::BlockKind::Callout(callout) => callout.body.iter().map(|(_, decorations, _)| decorations).collect(),
        _ => Vec::new(),
    };
    for decorations in lines {
        for view in &decorations.embeds {
            f(view);
        }
    }
}

/// [`block_embeds`], able to change them.
fn block_embeds_mut(block: &mut super::blocks::BlockSpec, f: &mut dyn FnMut(&mut Rc<EmbedView>)) {
    let lines: Vec<&mut LineDecorations> = match &mut block.kind {
        super::blocks::BlockKind::Table(table) => table.rows.iter_mut().flatten().map(|(_, decorations)| decorations).collect(),
        super::blocks::BlockKind::Callout(callout) => callout.body.iter_mut().map(|(_, decorations, _)| decorations).collect(),
        _ => Vec::new(),
    };
    for decorations in lines {
        for view in &mut decorations.embeds {
            f(view);
        }
    }
}

impl NoteEditor {
    /// Where this note's embeds load from: its vault and its vault-relative
    /// path. Forgets what was loaded for the previous note.
    pub fn set_media_source(&mut self, vault: PathBuf, note: String) {
        let media = &mut self.media;
        if media.vault.as_ref() == Some(&vault) && media.note == note {
            return;
        }
        media.clear();
        media.epoch += 1;
        media.vault = Some(vault);
        media.note = note;
        media.changed = true;
    }

    /// The open note's vault-relative path (for block references).
    pub fn note_path(&self) -> &str {
        &self.media.note
    }

    /// The open note's vault (for the block chooser).
    pub fn vault_root(&self) -> Option<&Path> {
        self.media.vault.as_deref()
    }

    /// Whether an embed is still loading, or loaded since the last frame.
    pub fn media_loading(&self) -> bool {
        self.media.changed || self.media.entries.values().any(|content| matches!(**content, Content::Loading))
    }

    /// The vault's Markdown paths (for drawing and block embeds).
    pub fn set_media_paths(&mut self, paths: Vec<String>) {
        self.media.set_paths(paths);
        self.media.changed = true;
    }

    /// [`Self::set_media_paths`], with the list every pane shares.
    pub fn set_shared_media_paths(&mut self, paths: Arc<Vec<String>>, lookup: Arc<note_model::embeds::PathIndex>) {
        self.media.set_shared_paths(paths, lookup);
        self.media.changed = true;
    }
}

fn retire(content: &Content, retired: &mut Vec<Arc<RenderImage>>) {
    match content {
        Content::Image { image, .. } | Content::Pdf { image, .. } | Content::Score { image, .. } => retired.push(image.clone()),
        Content::Drawing(DrawingPreview { image: Some(image), .. }) => retired.push(image.clone()),
        Content::Media(MediaInfo { poster: Some(image), .. }) => retired.push(image.clone()),
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn embed_view(
    from: u32,
    spec: EmbedSpec,
    content: Arc<Content>,
    block: Vec<(String, LineDecorations)>,
    max_height: f32,
    size: Option<(f32, f32)>,
    cell: bool,
    cache: String,
) -> EmbedView {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    spec.hash(&mut hasher);
    (Arc::as_ptr(&content) as usize).hash(&mut hasher);
    max_height.to_bits().hash(&mut hasher);
    size.map(|(w, h)| (w.to_bits(), h.to_bits())).hash(&mut hasher);
    cell.hash(&mut hasher);
    for (text, _) in &block {
        text.hash(&mut hasher);
    }
    EmbedView { from, spec, content, block, max_height, size, cell, instance: 0, key: hasher.finish(), cache }
}

/// A block's Markdown, line by line with live-preview decorations
/// (unfocused: as rendered).
fn block_lines(markdown: &str) -> Vec<(String, LineDecorations)> {
    let tree = markdown::parse(markdown);
    let decorations = live_preview::preview_decorations(
        markdown,
        &tree,
        &live_preview::PreviewInput { selection: &[], focused: false, base_depth: 0, focus_anchor: None, embeds: false, reading: false },
    );
    let mut ranges = Vec::new();
    let mut start = 0u32;
    for (index, byte) in markdown.bytes().enumerate() {
        if byte == b'\n' {
            ranges.push(start..index as u32);
            start = index as u32 + 1;
        }
    }
    ranges.push(start..markdown.len() as u32);
    let split = layout::split_decorations(&decorations, &ranges);
    ranges
        .iter()
        .zip(split)
        .map(|(range, decorations)| (markdown[range.start as usize..range.end as usize].to_owned(), decorations))
        .collect()
}

fn note_title(note: &str) -> String {
    let name = note.rsplit('/').next().unwrap_or(note);
    name.strip_suffix(".md").unwrap_or(name).to_owned()
}

/// `encodeURIComponent`.
fn encode_uri_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `LiveBlock`'s error for a block that no longer exists.
const BLOCK_MISSING: &str = "Source block not found. Its ID may have been removed.";

/// The Electron app's drawing preview directory (`userData/drawing-previews`),
/// or `NOTOLIBRA_DRAWING_PREVIEWS`.
fn drawing_previews_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTOLIBRA_DRAWING_PREVIEWS") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("Library/Application Support/Second Brain/drawing-previews")
}

// ----- Loading (background) --------------------------------------------------

enum Job {
    Attachment {
        vault: PathBuf,
        note: String,
        target: String,
        /// The drawing note the target could name, and its frame.
        drawing: Option<(String, Option<String>)>,
        width: Option<u32>,
        previews: PathBuf,
        scale: f32,
    },
    Web {
        url: String,
    },
    /// Web audio or video, played from its address.
    WebMedia {
        url: String,
        video: bool,
    },
    Block {
        vault: PathBuf,
        note: String,
        paths: Arc<Vec<String>>,
        target: String,
    },
    Pdf {
        vault: PathBuf,
        note: String,
        target: String,
        width: Option<u32>,
        scale: f32,
    },
    /// A MusicXML file, engraved in `colour`, `width` wide.
    Score {
        vault: PathBuf,
        note: String,
        target: String,
        colour: String,
        width: f32,
    },
}

impl Job {
    /// The cache key: attachments by target (as `createMediaLoader`), web
    /// images by address, drawings by target and width (the size tier).
    fn key(&self) -> String {
        match self {
            Job::Attachment { target, drawing: Some(_), width, .. } => format!("drawing:{target}|{width:?}"),
            Job::Attachment { target, .. } => format!("attachment:{target}"),
            Job::Web { url } | Job::WebMedia { url, .. } => format!("web:{url}"),
            Job::Block { target, .. } => format!("block:{target}"),
            // `pdfEmbed`'s crops are per width.
            Job::Pdf { target, width, .. } => format!("pdf:{target}|{width:?}"),
            Job::Score { target, colour, width, .. } => format!("score:{target}|{colour}|{width}"),
        }
    }

    /// Loads and decodes. Returns the content, the bytes it counts in the
    /// cache (a data URL's length), and the files it read.
    async fn run(self, svg: &SvgRenderer) -> (Content, usize, Vec<PathBuf>) {
        match self {
            Job::Attachment { vault, note, target, drawing, width, previews, scale } => {
                if let Some((path, frame)) = drawing
                    && let Some((content, read)) = load_drawing(&vault, &path, frame.as_deref(), width, &previews, scale, svg).await
                {
                    return (content, 0, read);
                }
                load_attachment(&vault, &note, &target, svg)
            }
            Job::Web { url } => {
                let (content, bytes) = load_web(&url, svg);
                (content, bytes, Vec::new())
            }
            Job::WebMedia { url, video } => (load_media(&url, video), 0, Vec::new()),
            Job::Block { vault, note, paths, target } => {
                let (content, read) = load_block(&vault, &note, &paths, &target);
                (content, 0, read.into_iter().collect())
            }
            Job::Pdf { vault, note, target, width, scale } => load_pdf(&vault, &note, &target, width, scale),
            Job::Score { vault, note, target, colour, width } => load_score(&vault, &note, &target, colour, width, svg),
        }
    }
}

/// `safePath`: a visible vault path whose components are not links.
fn safe_path(vault: &Path, relative: &str) -> Option<PathBuf> {
    if relative.is_empty()
        || relative.contains('\\')
        || relative.split('/').any(|p| p.is_empty() || p == "." || p == ".." || p.starts_with('.'))
    {
        return None;
    }
    let mut current = vault.to_path_buf();
    for part in relative.split('/') {
        current.push(part);
        if std::fs::symlink_metadata(&current).ok()?.file_type().is_symlink() {
            return None;
        }
    }
    Some(current)
}

/// Visible, non-link files called `name` anywhere in the vault: the vault
/// index's catalog (a walk before its first scan). A file the catalog
/// hasn't seen yet in `note`'s attachment folder counts too: an image
/// pasted a moment ago is embedded by name before the index's next scan.
fn files_named(vault: &Path, note: &str, name: &str) -> Vec<String> {
    let index = crate::index::of(vault);
    if index.ready() {
        let named = index.catalog().named(name).to_vec();
        if !named.is_empty() {
            return named;
        }
        let folder = crate::attachments::attachment_folder(vault, note);
        let path = if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") };
        return safe_path(vault, &path).filter(|p| p.is_file()).map(|_| vec![path]).unwrap_or_default();
    }
    vault_index::catalog::walk(vault, "").into_iter().filter(|e| !e.folder && e.name() == name).map(|e| e.path).collect()
}

fn load_attachment(vault: &Path, note: &str, target: &str, svg: &SvgRenderer) -> (Content, usize, Vec<PathBuf>) {
    let is_file = |path: &str| safe_path(vault, path).is_some_and(|p| p.is_file());
    let resolved = embeds::resolve_attachment(note, target, is_file, |name| files_named(vault, note, name));
    let (path, mime, kind) = match resolved {
        Ok(found) => found,
        Err(error) => {
            // Watch where it would be (the attachment folder too), so adding it there loads it.
            let folder = note.rsplit_once('/').map(|(folder, _)| folder).unwrap_or("");
            let attachments = crate::attachments::attachment_folder(vault, note);
            let read = [format!("{folder}/{target}"), target.to_owned(), format!("{attachments}/{target}")]
                .iter()
                .map(|path| path.trim_start_matches('/'))
                .filter(|path| !path.split('/').any(|part| part == ".." || part.starts_with('.')))
                .map(|path| vault.join(path))
                .collect();
            return (Content::Failed(error.message.into()), 0, read);
        }
    };
    let Some(file) = safe_path(vault, &path) else {
        return (Content::Failed("Choose a visible path inside this vault.".into()), 0, Vec::new());
    };
    let read = vec![file.clone()];
    match std::fs::metadata(&file) {
        Ok(meta) if meta.len() > embeds::ATTACHMENT_LIMIT => {
            return (Content::Failed(embeds::ATTACHMENT_TOO_LARGE.into()), 0, read);
        }
        Err(error) => return (Content::Failed(error.to_string()), 0, read),
        _ => {}
    }
    if kind != MediaKind::Image {
        // The player reads the file itself (the Electron one, a data URL).
        let url = format!("file://{}", file.display());
        return (load_media(&url, kind == MediaKind::Video), 0, read);
    }
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(error) => return (Content::Failed(error.to_string()), 0, read),
    };
    let counted = data_url_len(mime, bytes.len());
    (decode(&bytes, Some(mime), svg), counted, read)
}

/// A MusicXML attachment, engraved (off the UI thread).
fn load_score(vault: &Path, note: &str, target: &str, colour: String, width: f32, svg: &SvgRenderer) -> (Content, usize, Vec<PathBuf>) {
    let is_file = |path: &str| safe_path(vault, path).is_some_and(|p| p.is_file());
    let path = match embeds::resolve_attachment(note, target, is_file, |name| files_named(vault, note, name)) {
        Ok((path, _, _)) => path,
        Err(error) => {
            let folder = note.rsplit_once('/').map(|(folder, _)| folder).unwrap_or("");
            let read = [format!("{folder}/{target}"), target.to_owned()]
                .iter()
                .filter_map(|p| safe_path(vault, p.trim_start_matches('/')))
                .collect();
            return (Content::Failed(error.message.into()), 0, read);
        }
    };
    let Some(file) = safe_path(vault, &path) else {
        return (Content::Failed("Choose a visible path inside this vault.".into()), 0, Vec::new());
    };
    let read = vec![file.clone()];
    let bytes = match std::fs::read(&file) {
        Ok(bytes) if bytes.len() as u64 > embeds::ATTACHMENT_LIMIT => {
            return (Content::Failed(embeds::ATTACHMENT_TOO_LARGE.into()), 0, read);
        }
        Ok(bytes) => bytes,
        Err(error) => return (Content::Failed(error.to_string()), 0, read),
    };
    let engraving = match score::engrave_musicxml(&bytes, &score::Palette { text: colour }, width) {
        Ok(engraving) => engraving,
        Err(message) => return (Content::Failed(message), 0, read),
    };
    let image = gpui::Image::from_bytes(gpui::ImageFormat::Svg, engraving.svg.into_bytes());
    match image.to_image_data(svg.clone()) {
        Ok(image) => {
            let pixels = image.size(0);
            let scale = gpui::SMOOTH_SVG_SCALE_FACTOR;
            let natural = (pixels.width.0 as f32 / scale, pixels.height.0 as f32 / scale);
            let counted = (pixels.width.0 * pixels.height.0 * 4) as usize;
            (Content::Score { image, natural }, counted, read)
        }
        Err(error) => (Content::Failed(format!("This score can't be drawn: {error}")), 0, read),
    }
}

/// Audio or video: its length and first frame (`loadedmetadata`), or the
/// media error.
fn load_media(url: &str, video: bool) -> Content {
    match super::platform::probe_media(url, video) {
        Ok(probe) => {
            let natural = probe.poster.as_ref().map(|p| (p.width as f32, p.height as f32)).unwrap_or((300., 150.));
            let poster = probe.poster.and_then(super::platform::Bitmap::into_image);
            Content::Media(MediaInfo { url: url.to_owned(), video, duration: probe.duration, poster, natural })
        }
        Err(message) => Content::Failed(message),
    }
}

/// Visible PDFs in the vault, for `resolveEmbedPath` (the wiki catalog's):
/// the vault index's catalog (a walk before its first scan).
fn pdf_paths(vault: &Path) -> Vec<String> {
    let index = crate::index::of(vault);
    let catalog = if index.ready() {
        index.catalog()
    } else {
        std::sync::Arc::new(vault_index::catalog::Catalog::new(vault_index::catalog::walk(vault, "")))
    };
    catalog.with_extension("pdf").map(|e| e.path.clone()).collect()
}

/// A PDF region (`pdfEmbed`): the file by `resolveEmbedPath` and
/// `readPdf`'s checks, the page drawn on white at up to 2x, darkened.
fn load_pdf(vault: &Path, note: &str, target: &str, width: Option<u32>, scale: f32) -> (Content, usize, Vec<PathBuf>) {
    let failed = |message: &str, read: Vec<PathBuf>| (Content::Failed(message.to_owned()), 0, read);
    let path = match embeds::resolve_embed_path(&pdf_paths(vault), note, target) {
        Ok(path) => path,
        Err(message) => return failed(&message, Vec::new()),
    };
    let fragment = embeds::pdf_fragment(target);
    let request = match embeds::pdf_request(fragment, width) {
        Ok(request) => request,
        Err(message) => return failed(message, Vec::new()),
    };
    let Some(file) = path.to_ascii_lowercase().ends_with(".pdf").then(|| safe_path(vault, &path)).flatten() else {
        return failed("Choose a PDF inside this vault.", Vec::new());
    };
    let read = vec![file.clone()];
    match std::fs::metadata(&file) {
        Ok(meta) if !meta.is_file() || meta.len() > 128 * 1024 * 1024 => {
            return failed("The PDF viewer supports files up to 128 MB.", read);
        }
        Err(error) => return failed(&error.to_string(), read),
        _ => {}
    }
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(error) => return failed(&error.to_string(), read),
    };
    let mut crop = None;
    let drawn = super::platform::render_pdf(&bytes, request.page, |view, rotate| {
        let found = embeds::pdf_crop(view, rotate, &request, scale as f64).map_err(String::from)?;
        crop = Some(found);
        Ok(found)
    });
    let (mut bitmap, crop) = match (drawn, crop) {
        (Ok(bitmap), Some(crop)) => (bitmap, crop),
        (Err(message), _) => return failed(&message, read),
        (Ok(_), None) => return failed("Cannot render PDF region.", read),
    };
    embeds::pdf_filter(&mut bitmap.bgra);
    let counted = bitmap.bgra.len();
    let link = format!("brain-note:{}", encode_uri_component(&format!("/{path}#{fragment}")));
    match bitmap.into_image() {
        Some(image) => (Content::Pdf { image, width: crop.width as f32, link }, counted, read),
        None => failed("Cannot render PDF region.", read),
    }
}

/// `data:<mime>;base64,…`'s length.
fn data_url_len(mime: &str, len: usize) -> usize {
    "data:;base64,".len() + mime.len() + len.div_ceil(3) * 4
}

fn load_web(url: &str, svg: &SvgRenderer) -> (Content, usize) {
    // `referrerPolicy = 'no-referrer'`: no Referer header is sent.
    let response = ureq::get(url).header("User-Agent", "Notolibra").call();
    let bytes = response.and_then(|mut response| response.body_mut().with_config().limit(embeds::ATTACHMENT_LIMIT).read_to_vec());
    match bytes {
        Ok(bytes) => (decode(&bytes, None, svg), 0),
        Err(_) => (Content::Failed(embeds::MEDIA_UNREADABLE.into()), 0),
    }
}

/// Decodes an image by its MIME type, or by its first bytes. Fails with the
/// `<img>` error message.
fn decode(bytes: &[u8], mime: Option<&str>, svg: &SvgRenderer) -> Content {
    use gpui::ImageFormat;
    let format = match mime {
        Some("image/png") => Some(ImageFormat::Png),
        Some("image/jpeg") => Some(ImageFormat::Jpeg),
        Some("image/gif") => Some(ImageFormat::Gif),
        Some("image/webp") => Some(ImageFormat::Webp),
        Some("image/svg+xml") => Some(ImageFormat::Svg),
        Some("image/bmp") => Some(ImageFormat::Bmp),
        Some(_) => None,
        None => sniff(bytes),
    };
    let Some(format) = format else {
        // AVIF (and anything else) through the platform's decoder.
        return match super::platform::decode_image(bytes) {
            Some(bitmap) => {
                let natural = (bitmap.width as f32, bitmap.height as f32);
                match bitmap.into_image() {
                    Some(image) => Content::Image { image, natural },
                    None => Content::Failed(embeds::MEDIA_UNREADABLE.into()),
                }
            }
            None => Content::Failed(embeds::MEDIA_UNREADABLE.into()),
        };
    };
    let image = gpui::Image::from_bytes(format, bytes.to_vec());
    match image.to_image_data(svg.clone()) {
        Ok(image) => {
            let pixels = image.size(0);
            let (w, h) = (pixels.width.0 as f32, pixels.height.0 as f32);
            if w <= 0. || h <= 0. {
                return Content::Failed(embeds::MEDIA_UNREADABLE.into());
            }
            // gpui rasterizes SVGs at twice their size.
            let scale = if format == ImageFormat::Svg { gpui::SMOOTH_SVG_SCALE_FACTOR } else { 1. };
            Content::Image { image, natural: (w / scale, h / scale) }
        }
        Err(_) => Content::Failed(embeds::MEDIA_UNREADABLE.into()),
    }
}

/// The image format from its signature (web images carry no extension we trust).
fn sniff(bytes: &[u8]) -> Option<gpui::ImageFormat> {
    use gpui::ImageFormat;
    if bytes.starts_with(b"\x89PNG") {
        Some(ImageFormat::Png)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.starts_with(b"GIF8") {
        Some(ImageFormat::Gif)
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::Webp)
    } else if bytes.starts_with(b"BM") {
        Some(ImageFormat::Bmp)
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_lowercase();
        head.contains("<svg").then_some(ImageFormat::Svg)
    }
}

/// A drawing embed: the note must be a drawing; its preview at the tier its
/// display width needs, from the app's cache, the Electron app's, or rendered
/// now on the preview threads. `None` when the note isn't a drawing.
async fn load_drawing(
    vault: &Path,
    path: &str,
    frame: Option<&str>,
    width: Option<u32>,
    previews: &Path,
    scale: f32,
    svg: &SvgRenderer,
) -> Option<(Content, Vec<PathBuf>)> {
    let file = safe_path(vault, path)?;
    let content = std::fs::read_to_string(&file).ok()?;
    let summary = embeds::drawing_summary(&content)?;
    // The Drawing applet's renderer (`crate::drawing_previews`).
    let service = crate::drawing_previews::get();
    let revision = service.map(|service| service.revision(&content)).unwrap_or_default();
    drop(content);
    let info = embeds::drawing_info(path, &revision, &summary, frame);
    if info.width == 0. || info.height == 0. {
        return Some((Content::Drawing(DrawingPreview { pending: false, info, image: None }), vec![file]));
    }
    let (display, _) = embeds::drawing_display_size(&info, width);
    let tier = embeds::drawing_preview_tier(display.min(1600.), scale as f64);
    let decode = |bytes: Vec<u8>| gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes).to_image_data(svg.clone()).ok();
    let ours = service.and_then(|service| service.file(&revision, tier, info.frame.as_deref()));
    if let Some(preview) = ours.clone().filter(|preview| preview.is_file()) {
        let image = std::fs::read(&preview).ok().and_then(decode);
        return Some((Content::Drawing(DrawingPreview { pending: false, info, image }), vec![file, preview]));
    }
    // A picture the Electron app drew of this revision shows the same drawing.
    let theirs = previews.join(embeds::drawing_preview_file(&embeds::drawing_preview_key(&revision, tier, info.frame.as_deref())));
    if crate::drawing_previews::electron_cache_allowed()
        && let Some(image) = std::fs::read(&theirs).ok().and_then(decode)
    {
        return Some((Content::Drawing(DrawingPreview { pending: false, info, image: Some(image) }), vec![file, theirs]));
    }
    let rendered = crate::drawing_previews::render(file.clone(), tier, info.frame.clone()).await;
    let preview = rendered.as_ref().ok().cloned().or(ours).unwrap_or_default();
    let image = rendered.ok().and_then(|preview| std::fs::read(preview).ok()).and_then(decode);
    Some((Content::Drawing(DrawingPreview { pending: false, info, image }), vec![file, preview]))
}

/// Another note's block, read from disk (the block runtime's `resolve`).
fn load_block(vault: &Path, note: &str, paths: &[String], target: &str) -> (Content, Option<PathBuf>) {
    let (file, id) = target.split_once("#^").unwrap_or((target, ""));
    let file = embeds::decode_uri_component(file).unwrap_or_else(|| file.to_owned());
    let file = if file.to_ascii_lowercase().ends_with(".md") { file } else { format!("{file}.md") };
    let Ok(path) = embeds::resolve_embed_path(paths, note, &file) else {
        return (Content::Block { title: "Source block".into(), result: Err(BLOCK_MISSING.into()) }, None);
    };
    let source = safe_path(vault, &path);
    let text = source.as_ref().and_then(|file| std::fs::read_to_string(file).ok());
    let markdown = text.and_then(|text| {
        let text = text.replace("\r\n", "\n");
        let tree = markdown::parse(&text);
        embeds::block_content(&text, id, &tree)
    });
    let content = match markdown {
        Some(markdown) => Content::Block { title: note_title(&path), result: Ok(markdown) },
        None => Content::Block { title: "Source block".into(), result: Err(BLOCK_MISSING.into()) },
    };
    (content, source)
}

// ----- Layout and paint ------------------------------------------------------

/// Something to paint, relative to the embed's top-left (its margin box).
#[derive(Clone, Debug)]
pub enum Item {
    /// A picture in `content`, clipped to `bounds` with rounded corners.
    Image {
        bounds: Bounds<Pixels>,
        content: Bounds<Pixels>,
        image: Arc<RenderImage>,
        radius: Pixels,
    },
    Rect {
        bounds: Bounds<Pixels>,
        background: Hsla,
        border: Option<(Hsla, gpui::BorderStyle)>,
        radius: Pixels,
    },
    Line {
        origin: Point<Pixels>,
        layout: Rc<layout::LineLayout>,
    },
    Icon {
        bounds: Bounds<Pixels>,
        path: &'static str,
        color: Hsla,
    },
    /// A vertical linear gradient.
    Gradient {
        bounds: Bounds<Pixels>,
        top: Hsla,
        bottom: Hsla,
    },
    /// A filled polygon.
    Polygon {
        points: Vec<Point<Pixels>>,
        color: Hsla,
    },
}

/// An embed's box on its row.
#[derive(Clone, Debug)]
pub struct EmbedLayout {
    pub width: Pixels,
    /// With the 8px margins above and below.
    pub height: Pixels,
    pub items: Vec<Item>,
    /// The host's border box (`.media-embed`, without its margins), which
    /// hover reveals the Edit embed button in.
    pub host: Bounds<Pixels>,
    /// The box resize mode outlines (`embedSizing`'s element) and its CSS
    /// `max-height`; `None` when the embed can't be resized.
    pub target: Option<(Bounds<Pixels>, Option<f32>)>,
    /// The Edit embed button where it's drawn in place (failures, blocks).
    pub button: Option<Bounds<Pixels>>,
    /// The Edit embed button's width.
    pub edit_width: Pixels,
}

impl EmbedLayout {
    fn new(width: Pixels, height: Pixels, items: Vec<Item>) -> Self {
        let host = Bounds::new(point(px(0.), px(MARGIN)), size(width, (height - px(MARGIN * 2.)).max(px(0.))));
        EmbedLayout { width, height, items, host, target: None, button: None, edit_width: px(0.) }
    }
}

/// `.media-embed`'s margins above and below.
pub(super) const MARGIN: f32 = 8.;
/// The Edit embed button's height: 16.5px of text, 3px padding, 1px borders.
const BUTTON: f32 = 24.5;

/// `.media-status`: 13px/1.5 in the system font. Its muted colour loses to
/// `.live-editor .cm-line span { color: inherit }`: the text colour.
fn status_metrics(metrics: Metrics) -> Metrics {
    Metrics { font_size: px(13.), line_height: px(19.5), ..metrics }
}

pub(super) fn system_theme(theme: &Theme) -> Theme {
    Theme { body_family: ".SystemUIFont".into(), ..theme.clone() }
}

pub(super) fn text_width(line: &layout::LineLayout) -> Pixels {
    line.rows.iter().map(|row| row.fragments.last().map(|f| f.x + f.width).unwrap_or(px(0.))).fold(px(0.), |a, b| a.max(b))
}

/// Lays out an embed for a line `max_width` wide (`max-width: 100%`).
pub fn layout_embed(view: &EmbedView, max_width: Pixels, theme: &Theme, metrics: Metrics, window: &mut Window) -> EmbedLayout {
    let mut layout = layout_content(view, max_width, theme, metrics, window);
    layout.edit_width = edit_button(px(0.), px(0.), theme, metrics, window, &mut Vec::new());
    layout
}

fn layout_content(view: &EmbedView, max_width: Pixels, theme: &Theme, metrics: Metrics, window: &mut Window) -> EmbedLayout {
    let max_width = if view.cell { max_width.min(px(280.)) } else { max_width }.max(px(1.));
    match &*view.content {
        Content::Loading => {
            let status = Rc::new(status_line(&format!("Loading {}…", view.spec.label), max_width, theme, metrics, window));
            let width = text_width(&status).min(max_width);
            EmbedLayout::new(width, status.height + px(MARGIN * 2.), vec![Item::Line { origin: point(px(0.), px(MARGIN)), layout: status }])
        }
        Content::Image { image, natural } => {
            let (w, h) = match view.size {
                Some((w, h)) => (Some(w), Some(h)),
                None => (view.spec.width.map(|w| w as f32), view.spec.height.map(|h| h as f32)),
            };
            let sized = embeds::image_box_px(*natural, w, h, f32::from(max_width), view.max_height);
            let bounds = Bounds::new(point(px(0.), px(MARGIN)), size(px(sized.width), px(sized.height)));
            let (cx, cy, cw, ch) = sized.content;
            let mut layout = EmbedLayout::new(
                px(sized.width),
                px(sized.height + MARGIN * 2.),
                vec![Item::Image {
                    bounds,
                    content: Bounds::new(point(px(cx), px(MARGIN + cy)), size(px(cw), px(ch))),
                    image: image.clone(),
                    radius: px(3.),
                }],
            );
            layout.target = Some((bounds, Some(view.max_height)));
            layout
        }
        Content::Failed(message) => failed(&format!("{} — {message}", view.spec.label), max_width, theme, metrics, window),
        Content::Drawing(drawing) => layout_drawing(view, drawing, max_width, theme, metrics, window),
        Content::Block { title, result } => layout_block(view, title, result, max_width, theme, metrics, window),
        Content::Pdf { image, width, .. } => layout_pdf(view, image, *width, max_width),
        Content::Media(info) => layout_player(view, info, max_width, theme, metrics, window),
        Content::LiveScore { height, .. } => {
            // Room for the live editor, painted by the note editor.
            let mut layout = EmbedLayout::new(max_width, px(*height + MARGIN * 2.), Vec::new());
            layout.target = None;
            layout
        }
        Content::Score { image, natural } => {
            // As wide as it was engraved, narrowed to the column; never capped
            // in height, so every page shows.
            let scale = (f32::from(max_width) / natural.0).min(1.);
            let shown = size(px(natural.0 * scale), px(natural.1 * scale));
            let bounds = Bounds::new(point(px(0.), px(MARGIN)), shown);
            EmbedLayout::new(
                shown.width,
                shown.height + px(MARGIN * 2.),
                vec![Item::Image { bounds, content: bounds, image: image.clone(), radius: px(0.) }],
            )
        }
    }
}

/// `.pdf-region-embed`: the crop as an `<img>` `data.width` wide (the
/// embed's width, or the fragment's, or 640) with `max-width: 100%` and
/// `max-height: 70vh`, in a host at least `min(320px, 100%)` wide and
/// 100px tall.
fn layout_pdf(view: &EmbedView, image: &Arc<RenderImage>, loaded_width: f32, max_width: Pixels) -> EmbedLayout {
    let pixels = image.size(0);
    let natural = (pixels.width.0 as f32, pixels.height.0 as f32);
    let (w, h) = match view.size {
        Some((w, h)) => (w, Some(h)),
        // A new width scales the current crop until its own arrives.
        None => (view.spec.width.map(|w| (w as f32).clamp(32., 1600.)).unwrap_or(loaded_width), view.spec.height.map(|h| h as f32)),
    };
    let sized = embeds::image_box_px(natural, Some(w), h, f32::from(max_width), view.max_height);
    let bounds = Bounds::new(point(px(0.), px(MARGIN)), size(px(sized.width), px(sized.height)));
    let (cx, cy, cw, ch) = sized.content;
    let width = px(sized.width).max(px(320.).min(max_width));
    let height = px(sized.height).max(px(100.));
    let mut layout = EmbedLayout::new(
        width,
        height + px(MARGIN * 2.),
        vec![Item::Image {
            bounds,
            content: Bounds::new(point(px(cx), px(MARGIN + cy)), size(px(cw), px(ch))),
            image: image.clone(),
            radius: px(3.),
        }],
    );
    layout.target = Some((bounds, Some(view.max_height)));
    layout
}

/// `.media-embed video` (640px wide, `max-width: 100%`, `max-height: 65vh`,
/// black, the picture contained) or `.media-embed audio` (360px wide;
/// Chromium's 54px player), with the controls at rest.
fn layout_player(
    view: &EmbedView,
    info: &MediaInfo,
    max_width: Pixels,
    theme: &Theme,
    metrics: Metrics,
    window: &mut Window,
) -> EmbedLayout {
    let rest = super::embed_ui::PlayerState { time: 0., duration: info.duration, playing: false, muted: false, controls: true };
    if !info.video {
        let bounds = Bounds::new(point(px(0.), px(MARGIN)), size(px(360.).min(max_width), px(54.)));
        let items = super::embed_ui::player_items(bounds, None, false, &rest, theme, metrics, window);
        return EmbedLayout::new(bounds.size.width, px(54. + MARGIN * 2.), items);
    }
    let (w, h) = match view.size {
        Some((w, h)) => (w, Some(h)),
        None => (view.spec.width.map(|w| w as f32).unwrap_or(640.), view.spec.height.map(|h| h as f32)),
    };
    let max_height = view.max_height * 65. / 70.;
    let sized = embeds::image_box_px(info.natural, Some(w), h, f32::from(max_width), max_height);
    let bounds = Bounds::new(point(px(0.), px(MARGIN)), size(px(sized.width), px(sized.height)));
    let (cx, cy, cw, ch) = sized.content;
    let picture = Bounds::new(point(px(cx), px(MARGIN + cy)), size(px(cw), px(ch)));
    let poster = info.poster.clone().map(|image| (picture, image));
    let items = super::embed_ui::player_items(bounds, poster, true, &rest, theme, metrics, window);
    let mut layout = EmbedLayout::new(bounds.size.width, bounds.size.height + px(MARGIN * 2.), items);
    layout.target = Some((bounds, Some(max_height)));
    layout
}

fn status_line(text: &str, width: Pixels, theme: &Theme, metrics: Metrics, window: &mut Window) -> layout::LineLayout {
    layout::layout_line(
        text,
        &LineDecorations { color: Some(theme.text), ..Default::default() },
        width,
        &system_theme(theme),
        status_metrics(metrics),
        window,
    )
}

/// The Edit embed button (`.embed-edit`: 11px, 3px 7px padding, a 1px
/// transparent border, 6px corners, on the code background), 24.5px tall.
fn edit_button(x: Pixels, y: Pixels, theme: &Theme, metrics: Metrics, window: &mut Window, items: &mut Vec<Item>) -> Pixels {
    let label = Rc::new(layout::layout_line(
        "Edit embed",
        &LineDecorations { color: Some(theme.text), ..Default::default() },
        px(400.),
        theme,
        Metrics { font_size: px(11.), line_height: px(16.5), ..metrics },
        window,
    ));
    let width = text_width(&label) + px(16.);
    items.push(Item::Rect {
        bounds: Bounds::new(point(x, y), size(width, px(BUTTON))),
        background: theme.code_background,
        border: None,
        radius: px(6.),
    });
    items.push(Item::Line { origin: point(x + px(8.), y + px(4.)), layout: label });
    width
}

/// `.media-failed`: the status in a bordered box, the Edit embed button
/// under it (6px between), sized to its content up to the line.
fn failed(text: &str, max_width: Pixels, theme: &Theme, metrics: Metrics, window: &mut Window) -> EmbedLayout {
    let chrome = px(22.);
    let natural = status_line(text, px(100_000.), theme, metrics, window);
    let mut items = Vec::new();
    let button = edit_button(px(11.), px(0.), theme, metrics, window, &mut Vec::new());
    let width = (text_width(&natural).max(button) + chrome).min(max_width);
    let status = Rc::new(status_line(text, (width - chrome).max(px(1.)), theme, metrics, window));
    let top = px(MARGIN);
    let status_top = top + px(9.);
    let button_top = status_top + status.height + px(6.);
    let height = button_top + px(BUTTON) + px(9.) - top;
    items.push(Item::Rect {
        bounds: Bounds::new(point(px(0.), top), size(width, height)),
        background: gpui::transparent_black(),
        border: Some((theme.border, gpui::BorderStyle::Solid)),
        radius: px(4.),
    });
    items.push(Item::Line { origin: point(px(11.), status_top), layout: status });
    let button = edit_button(px(11.), button_top, theme, metrics, window, &mut items);
    let mut layout = EmbedLayout::new(width, height + px(MARGIN * 2.), items);
    layout.button = Some(Bounds::new(point(px(11.), button_top), size(button, px(BUTTON))));
    layout
}

/// `.drawing-embed` (4px margins inside the host's 8px, 8px corners, a 3%
/// text-colour backdrop) at `displaySize`, scaled down to the line; an
/// empty drawing is the dashed "Empty drawing — click to draw" box.
fn layout_drawing(
    view: &EmbedView,
    drawing: &DrawingPreview,
    max_width: Pixels,
    theme: &Theme,
    metrics: Metrics,
    window: &mut Window,
) -> EmbedLayout {
    let top = px(MARGIN + 4.);
    let mut items = Vec::new();
    let info = &drawing.info;
    if info.width == 0. || info.height == 0. {
        // `width: min(320px, 100%)` of a shrink-to-fit host: its text's width.
        let label = Rc::new(status_line("Empty drawing — click to draw", px(400.), theme, metrics, window));
        let width = (text_width(&label) + px(2.)).min(px(320.)).min(max_width);
        let bounds = Bounds::new(point(px(0.), top), size(width, px(88.)));
        items.push(Item::Rect {
            bounds,
            background: gpui::transparent_black(),
            border: Some((theme.border, gpui::BorderStyle::Dashed)),
            radius: px(8.),
        });
        let x = ((width - text_width(&label)) / 2.).max(px(1.));
        items.push(Item::Line { origin: point(x, top + (px(88.) - label.height) / 2.), layout: label });
        return EmbedLayout::new(width, px(88.) + top * 2., items);
    }
    let width = view.size.map(|(w, _)| w.round() as u32).or(view.spec.width);
    let (w, h) = embeds::drawing_display_size(info, width);
    let shown = (w as f32).min(f32::from(max_width));
    let (width, height) = (px(shown), px(h as f32 * shown / w as f32));
    let bounds = Bounds::new(point(px(0.), top), size(width, height));
    let mut backdrop = theme.text;
    backdrop.a = 0.03;
    items.push(Item::Rect { bounds, background: backdrop, border: None, radius: px(8.) });
    match &drawing.image {
        Some(image) => items.push(Item::Image { bounds, content: bounds, image: image.clone(), radius: px(8.) }),
        None => {
            let label = Rc::new(layout::layout_line(
                if drawing.pending { "Rendering preview…" } else { "Preview unavailable" },
                &LineDecorations { color: Some(theme.muted), ..Default::default() },
                width,
                &system_theme(theme),
                Metrics { font_size: px(12.), line_height: px(18.), ..metrics },
                window,
            ));
            let x = ((width - text_width(&label)) / 2.).max(px(0.));
            items.push(Item::Line { origin: point(x, top + (height - label.height) / 2.), layout: label });
        }
    }
    let mut layout = EmbedLayout::new(width, height + top * 2., items);
    layout.target = drawing.image.is_some().then_some((bounds, None));
    layout
}

/// A block embed, read-only, in `LiveBlock`'s frame. The host is
/// `display: block` (`.note-block-embed`), so its line has an empty 24px line
/// box above and below it; inside, `.live-block` (margins collapsing to 5px,
/// a 2px left border, 5px 12px padding) holds the header (11px: ↗ and the
/// source's title in the link colour, "Linked source", "References" at the
/// right, in 24px buttons, 5px above the body) and the block's Markdown;
/// then 5px and the Edit embed button at the right, then the host's 4px.
fn layout_block(
    view: &EmbedView,
    title: &str,
    result: &Result<String, String>,
    max_width: Pixels,
    theme: &Theme,
    metrics: Metrics,
    window: &mut Window,
) -> EmbedLayout {
    let width = max_width;
    let mut items = Vec::new();
    let top = px(24. + 5.);
    let inner_x = px(2. + 12.);
    let inner_width = (width - px(26.)).max(px(40.));
    let mut y = top + px(5.);
    let header_metrics = Metrics { font_size: px(11.), line_height: px(15.4), ..metrics };
    let system = system_theme(theme);
    let header = |text: &str, color: Hsla, window: &mut Window| {
        Rc::new(layout::layout_line(
            text,
            &LineDecorations { color: Some(color), ..Default::default() },
            px(400.),
            &system,
            header_metrics,
            window,
        ))
    };
    let found = result.is_ok();
    let title_color = if found { theme.link } else { faded(theme.link) };
    // Buttons: 2px 4px padding, at least 24px tall; 8px gaps.
    let row_center = y + px(12.);
    items.push(Item::Icon {
        // `<ArrowUpRight size={13}>`, drawn at the `svg` rule's 16px.
        bounds: Bounds::new(
            point(inner_x + px(4.), row_center - px(crate::icons::DEFAULT / 2.)),
            size(px(crate::icons::DEFAULT), px(crate::icons::DEFAULT)),
        ),
        path: "icons/arrow-up-right.svg",
        color: title_color,
    });
    let title_line = header(title, title_color, window);
    let title_x = inner_x + px(4. + crate::icons::DEFAULT + 8.);
    items.push(Item::Line { origin: point(title_x, row_center - title_line.height / 2.), layout: title_line.clone() });
    let kind = header("Linked source", theme.text, window);
    let kind_x = title_x + text_width(&title_line) + px(4. + 8.);
    items.push(Item::Line { origin: point(kind_x, row_center - kind.height / 2.), layout: kind });
    let references = header("References", if found { theme.link } else { faded(theme.link) }, window);
    let references_x = inner_x + inner_width - px(4.) - text_width(&references);
    items.push(Item::Line { origin: point(references_x, row_center - references.height / 2.), layout: references });
    y += px(24. + 5.);
    match result {
        Ok(_) => {
            for (text, decorations) in &view.block {
                let line = Rc::new(layout::layout_line(text, decorations, inner_width, theme, metrics, window));
                items.push(Item::Line { origin: point(inner_x, y), layout: line.clone() });
                y += line.height;
            }
        }
        Err(message) => {
            let line = Rc::new(layout::layout_line(
                message,
                &LineDecorations { color: Some(theme.text), ..Default::default() },
                inner_width,
                &system,
                // `.live-block-error`: 12px on the block's 24px line.
                Metrics { font_size: px(12.), line_height: px(24.), ..metrics },
                window,
            ));
            items.push(Item::Line { origin: point(inner_x, y), layout: line.clone() });
            y += line.height;
        }
    }
    y += px(5.);
    items.push(Item::Rect {
        bounds: Bounds::new(point(px(0.), top), size(px(2.), y - top)),
        background: theme.border,
        border: None,
        radius: px(0.),
    });
    y += px(5.);
    // `.live-block-host > .embed-edit`: a block at the right, at 65% opacity.
    let mut button = Vec::new();
    let button_width = edit_button(px(0.), y, theme, metrics, window, &mut button);
    for item in button {
        items.push(match item {
            Item::Rect { mut bounds, background, border, radius } => {
                bounds.origin.x = width - button_width;
                Item::Rect { bounds, background: faded(background), border, radius }
            }
            Item::Line { origin, layout } => Item::Line { origin: point(width - button_width + px(8.), origin.y), layout },
            other => other,
        });
    }
    let button = Bounds::new(point(width - button_width, y), size(button_width, px(BUTTON)));
    y += px(BUTTON + 4. + 24.);
    let mut layout = EmbedLayout::new(width, y, items);
    layout.button = Some(button);
    layout
}

/// `opacity: .65`-ish for disabled header buttons and the block's edit button.
fn faded(mut color: Hsla) -> Hsla {
    color.a *= 0.65;
    color
}

/// Paints an embed whose margin box starts at `origin` (window coordinates).
pub fn paint_embed(origin: Point<Pixels>, embed: &EmbedLayout, theme: &Theme, window: &mut Window, cx: &mut App) {
    paint_items(origin, &embed.items, theme, window, cx);
}

/// Paints items placed relative to `origin`.
pub fn paint_items(origin: Point<Pixels>, items: &[Item], theme: &Theme, window: &mut Window, cx: &mut App) {
    for item in items {
        match item {
            Item::Image { bounds, content, image, radius } => {
                let frame = animation_frame(image, window);
                let _ = window.paint_image(
                    Bounds::new(origin + bounds.origin, bounds.size),
                    Bounds::new(origin + content.origin, content.size),
                    Corners::all(*radius),
                    image.clone(),
                    frame,
                    false,
                );
            }
            Item::Gradient { bounds, top, bottom } => {
                let background = gpui::linear_gradient(180., gpui::linear_color_stop(*top, 0.), gpui::linear_color_stop(*bottom, 1.));
                window.paint_quad(gpui::quad(
                    Bounds::new(origin + bounds.origin, bounds.size),
                    px(0.),
                    background,
                    px(0.),
                    gpui::transparent_black(),
                    gpui::BorderStyle::Solid,
                ));
            }
            Item::Polygon { points, color } => {
                let mut path = gpui::PathBuilder::fill();
                for (index, at) in points.iter().enumerate() {
                    if index == 0 {
                        path.move_to(origin + *at);
                    } else {
                        path.line_to(origin + *at);
                    }
                }
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, *color);
                }
            }
            Item::Rect { bounds, background, border, radius } => {
                let (width, color, style) = match border {
                    Some((color, style)) => (px(1.), *color, *style),
                    None => (px(0.), gpui::transparent_black(), gpui::BorderStyle::Solid),
                };
                window.paint_quad(gpui::quad(Bounds::new(origin + bounds.origin, bounds.size), *radius, *background, width, color, style));
            }
            Item::Line { origin: at, layout } => {
                super::view::paint_line_content(origin + *at, layout, theme, window, cx);
            }
            Item::Icon { bounds, path, color } => {
                let _ = window.paint_svg(
                    Bounds::new(origin + bounds.origin, bounds.size),
                    (*path).into(),
                    None,
                    gpui::TransformationMatrix::unit(),
                    *color,
                    cx,
                );
            }
        }
    }
}

/// An animated GIF's frame for now, as browsers time them: delays of 10ms
/// or less count as 100ms. Asks for the next frame while it animates.
fn animation_frame(image: &RenderImage, window: &mut Window) -> usize {
    let count = image.frame_count();
    if count < 2 {
        return 0;
    }
    let delays: Vec<u64> = (0..count)
        .map(|index| {
            let (numer, denom) = image.delay(index).numer_denom_ms();
            let ms = numer.checked_div(denom).unwrap_or(0) as u64;
            if ms <= 10 { 100 } else { ms }
        })
        .collect();
    let total: u64 = delays.iter().sum::<u64>().max(1);
    let epoch = *ANIMATION_EPOCH.get_or_init(std::time::Instant::now);
    let mut at = (epoch.elapsed().as_millis() as u64) % total;
    window.request_animation_frame();
    for (index, delay) in delays.iter().enumerate() {
        if at < *delay {
            return index;
        }
        at -= delay;
    }
    0
}

static ANIMATION_EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// The note a drawing embed on `line` opens when clicked
/// (`mountDrawingEmbed`'s `open`: `brain-note:` and the vault path).
pub fn drawing_link(line: &LineDecorations, target: &str) -> Option<String> {
    line.embeds.iter().filter(|embed| embed.spec.target == target).find_map(|embed| match &*embed.content {
        Content::Drawing(drawing) => Some(format!("brain-note:{}", encode_uri_component(&format!("/{}", drawing.info.path)))),
        _ => None,
    })
}
