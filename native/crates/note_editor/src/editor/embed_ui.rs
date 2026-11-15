//! Interacting with embeds:
//!
//! - **Resize mode** (`startEmbedResize`, src/media/resize.ts, opened by the
//!   note menu's Resize through `embedResizing`, src/editor/media-widget.ts):
//!   a 2px accent outline over the picture with aspect-locked handles on the
//!   right edge, bottom edge and corner, and the `W × H` readout. Arrow keys
//!   step the width by 10 (Shift: 50); a finished drag, or a 500 ms pause
//!   after arrow keys, writes the size into the Markdown
//!   (`resize_embed_source`). Enter, Escape, typing elsewhere or a click
//!   outside ends it. Reset size removes the size.
//! - **Hover** (`.media-embed:hover .embed-edit`, `.drawing-embed:hover`):
//!   the Edit embed button at the host's top right, which reveals the
//!   source; a drawing's accent outline and its "Open drawing" label.
//! - **Players:** Chromium's audio and video controls drawn at rest by
//!   `super::media` and live here: play and pause, seeking on the track,
//!   muting, the current time, and video frames composited from the
//!   platform player (`super::platform::Player`).

use super::blocks::{BlockKind, BlockLayout, BlockSpec};
use super::layout::{FragmentKind, LineDecorations, LineLayout, Metrics, SourceMap};
use super::media::{Content, EmbedLayout, EmbedView, Item, MediaInfo, system_theme, text_width};
use super::theme::Theme;
use super::view::{EditorEvent, NoteEditor, ViewMode};
use gpui::{App, Bounds, Context, CursorStyle, Hsla, Pixels, Point, RenderImage, Window, point, px, size};
use gpui_kit::gpui;
use note_model::embeds::{self, EmbedSpec};
use std::{collections::HashMap, ops::Range, rc::Rc, sync::Arc};

/// An embed drawn this frame.
pub struct EmbedBox {
    /// The embed's margin box, in window coordinates.
    pub bounds: Bounds<Pixels>,
    /// Its source range.
    pub source: Range<u32>,
    pub layout: Rc<EmbedLayout>,
    pub view: Rc<EmbedView>,
    /// The line's right edge (window x), which bounds resizing.
    pub line_right: Pixels,
    /// In a table cell or a callout: players and PDF regions work, but
    /// there's no Edit embed or resizing, as their Markdown renderer mounts
    /// them, and `source` starts at the cell's or body line's start plus
    /// the embed's offset in its shown text.
    pub in_block: bool,
}

impl EmbedBox {
    fn place(&self, local: Bounds<Pixels>) -> Bounds<Pixels> {
        Bounds::new(self.bounds.origin + local.origin, local.size)
    }

    pub fn host(&self) -> Bounds<Pixels> {
        self.place(self.layout.host)
    }

    pub fn target(&self) -> Option<Bounds<Pixels>> {
        self.layout.target.map(|(bounds, _)| self.place(bounds))
    }

    /// The Edit embed button: drawn in place (failures, blocks) or shown at
    /// the host's top right on hover.
    fn edit_button(&self) -> Bounds<Pixels> {
        match self.layout.button {
            Some(button) => self.place(button),
            None => {
                let host = self.host();
                Bounds::new(
                    point(host.right() - px(4.) - self.layout.edit_width, host.top() + px(4.)),
                    size(self.layout.edit_width, px(BUTTON)),
                )
            }
        }
    }

    /// Whether hover reveals the Edit embed button (it's drawn in place on
    /// failures and blocks).
    fn hover_button(&self) -> bool {
        !self.in_block && self.layout.button.is_none() && !matches!(*self.view.content, Content::Block { .. })
    }
}

/// The Edit embed button's height.
const BUTTON: f32 = 24.5;
/// `minimum` in resize.ts.
const MINIMUM: f32 = 48.;

/// The embeds on the visible lines.
pub fn embed_boxes(
    layouts: &[Rc<LineLayout>],
    tops: &[Pixels],
    lines: &[Range<u32>],
    decorations: &[LineDecorations],
    text_origin: Point<Pixels>,
    view: Bounds<Pixels>,
    line_width: Pixels,
) -> Vec<EmbedBox> {
    let (top, bottom) = (view.top() - text_origin.y, view.bottom() - text_origin.y);
    let first = tops.partition_point(|t| *t <= top).saturating_sub(1);
    let mut found = Vec::new();
    for index in first..layouts.len().min(tops.len()).min(lines.len()) {
        if tops[index] >= bottom {
            break;
        }
        let Some(line) = decorations.get(index) else { break };
        let block_origin = point(text_origin.x, text_origin.y + tops[index]);
        if let (Some(block), Some(spec)) = (&layouts[index].block, &line.block) {
            block_embed_boxes(block, spec, block_origin, text_origin.x + line_width, &mut found);
            continue;
        }
        if line.embeds.is_empty() {
            continue;
        }
        line_embed_boxes(&layouts[index], &line.embeds, block_origin, lines[index].start, text_origin.x + line_width, false, &mut found);
    }
    found
}

/// The embeds drawn in one laid-out line whose top-left is at `origin`
/// (window coordinates) and whose text starts at document offset `start`.
fn line_embed_boxes(
    layout: &LineLayout,
    embeds: &[Rc<EmbedView>],
    origin: Point<Pixels>,
    start: u32,
    line_right: Pixels,
    in_block: bool,
    found: &mut Vec<EmbedBox>,
) {
    for row in &layout.rows {
        for fragment in &row.fragments {
            let (FragmentKind::Embed(embed), SourceMap::Atomic { from, to }) = (&fragment.kind, &fragment.source) else {
                continue;
            };
            let Some(view) = embeds.iter().find(|view| view.from == *from) else { continue };
            found.push(EmbedBox {
                bounds: Bounds::new(point(origin.x + fragment.x, origin.y + row.y), size(embed.width, embed.height)),
                source: start + from..start + to,
                layout: embed.clone(),
                view: view.clone(),
                line_right,
                in_block,
            });
        }
    }
}

/// The embeds in a table's cells or a callout's body, the block drawn with
/// its top-left at `origin`. A sideways-scrolled table's embeds are moved
/// with its grid, and those scrolled out of view are left out.
fn block_embed_boxes(block: &BlockLayout, spec: &BlockSpec, origin: Point<Pixels>, line_right: Pixels, found: &mut Vec<EmbedBox>) {
    match &spec.kind {
        BlockKind::Table(table) => {
            let shift = block.grid_shift();
            let first = found.len();
            for cell in &block.cells {
                let Some((_, decorations)) = table.rows.get(cell.row).and_then(|row| row.get(cell.column)) else { continue };
                if decorations.embeds.is_empty() {
                    continue;
                }
                let start = table.cell_sources.get(cell.row).and_then(|row| row.get(cell.column)).copied().unwrap_or(spec.from);
                let at = point(origin.x + cell.text_origin.x + shift, origin.y + cell.text_origin.y);
                line_embed_boxes(&cell.layout, &decorations.embeds, at, start, line_right, true, found);
            }
            if let Some(scroll) = &block.scroll {
                let (left, right) = (origin.x, origin.x + scroll.viewport);
                let mut index = first;
                while index < found.len() {
                    let host = found[index].host();
                    if host.left() < left || host.right() > right {
                        found.remove(index);
                    } else {
                        index += 1;
                    }
                }
            }
        }
        BlockKind::Callout(callout) => {
            for ((line_origin, layout), (_, decorations, start)) in block.body_lines.iter().zip(&callout.body) {
                if !decorations.embeds.is_empty() {
                    line_embed_boxes(layout, &decorations.embeds, origin + *line_origin, *start, line_right, true, found);
                }
            }
        }
        _ => {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    East,
    South,
    SouthEast,
}

/// Resize mode on one embed.
pub struct Resize {
    /// The embed's source range.
    from: u32,
    len: u32,
    /// Its embed as resizing started (`write` keeps a height only if it had one).
    spec: EmbedSpec,
    aspect: f32,
    width: f32,
    /// The width differs from the source's: drawn, not yet written.
    pending: bool,
    /// The largest width (`maximum()`), from the last time the box was seen.
    maximum: f32,
    drag: Option<(Edge, f32, Point<Pixels>)>,
    timer: Option<gpui::Task<()>>,
}

/// A player and whether it was started muted.
struct PlayerEntry {
    player: super::platform::Player,
}

/// What embeds are doing beyond what they show (kept by `MediaCache`).
#[derive(Default)]
pub struct EmbedUi {
    resize: Option<Resize>,
    /// The embed under the pointer (its source start): `:hover`.
    hovered: Option<u32>,
    /// What the last right-click was on: an embed that can be resized (its
    /// source start) and whether it has a size (`menu.embed`).
    menu: Option<(u32, bool)>,
    players: HashMap<String, PlayerEntry>,
    /// The last left press went to a player: a quick press beside it (a
    /// double click) doesn't edit the cell holding it.
    pub(super) pressed_player: bool,
}

impl EmbedUi {
    pub fn clear(&mut self) {
        *self = EmbedUi::default();
    }

    /// The box resize mode draws while it differs from the source: the
    /// embed's source start and its size.
    pub fn preview(&self) -> Option<(u32, (f32, f32))> {
        let resize = self.resize.as_ref().filter(|r| r.pending)?;
        Some((resize.from, (resize.width, resize.width / resize.aspect)))
    }

    /// Players whose embeds are gone stop (`keys` from [`player_key`]).
    pub fn retain_players(&mut self, keys: &std::collections::HashSet<String>) {
        self.players.retain(|key, _| keys.contains(key));
    }

    pub fn resizing(&self) -> bool {
        self.resize.is_some()
    }
}

/// A player's key: its address and which embed of it this is.
pub fn player_key(url: &str, instance: u32) -> String {
    format!("{instance}:{url}")
}

/// The state a player's controls show.
pub struct PlayerState {
    pub time: f64,
    pub duration: f64,
    pub playing: bool,
    pub muted: bool,
    /// Video controls hide while playing, unless hovered.
    pub controls: bool,
}

// ----- Editor actions ---------------------------------------------------------

impl NoteEditor {
    fn embed_box_at(&self, from: u32) -> Option<EmbedBox> {
        self.embed_boxes().into_iter().find(|b| b.source.start == from)
    }

    pub(super) fn embed_under(&self, position: Point<Pixels>) -> Option<EmbedBox> {
        self.embed_boxes().into_iter().find(|b| b.host().contains(&position))
    }

    /// A left press on an embed's controls: resize handles, the Edit embed
    /// button, players, PDF regions and pictures. Returns whether it was
    /// handled; a press elsewhere ends resize mode, as leaving its frame does.
    pub(super) fn embed_mouse_down(&mut self, event: &gpui::MouseDownEvent, cx: &mut Context<Self>) -> bool {
        let position = event.position;
        if let Some(from) = self.media.ui.resize.as_ref().map(|r| r.from) {
            if let Some(target) = self.embed_box_at(from).and_then(|b| b.target()) {
                if let Some(edge) = handle_at(target, position) {
                    self.commit_resize(cx);
                    if let Some(resize) = self.media.ui.resize.as_mut() {
                        resize.drag = Some((edge, resize.width, position));
                    }
                    cx.notify();
                    return true;
                }
                if target.contains(&position) {
                    return true;
                }
            }
            self.end_embed_resize(cx);
        }
        let embed = self.embed_under(position);
        // Players take every press, as their buttons do: pausing right
        // after playing arrives as a double click.
        if let Some(embed) = &embed
            && let Content::Media(info) = &*embed.view.content
        {
            self.media.ui.pressed_player = true;
            self.player_press(embed, info, position, cx);
            return true;
        }
        if event.click_count != 1 {
            return false;
        }
        let Some(embed) = embed else { return false };
        let editable = self.mode() != ViewMode::Reading;
        if editable
            && !embed.in_block
            && (!embed.hover_button() || self.media.ui.hovered == Some(embed.source.start))
            && embed.edit_button().contains(&position)
            && !matches!(*embed.view.content, Content::Block { .. } if embed.layout.button.is_none())
        {
            // Edit embed: the caret into the source, which reveals it.
            self.reveal_embed_source(embed.source.start + 1, cx);
            return true;
        }
        let in_target = embed.target().is_some_and(|t| t.contains(&position));
        match &*embed.view.content {
            Content::Pdf { link, .. } if in_target => {
                cx.emit(EditorEvent::OpenLink { target: link.clone(), new_tab: event.modifiers.platform });
                true
            }
            Content::Image { .. } if editable && in_target && !embed.in_block => {
                self.reveal_embed_source(embed.source.start + 1, cx);
                true
            }
            _ => false,
        }
    }

    /// Follows the pointer while a handle is dragged. Returns whether one is.
    pub(super) fn embed_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some((edge, from, start)) = self.media.ui.resize.as_ref().and_then(|r| r.drag) else { return false };
        let aspect = self.media.ui.resize.as_ref().map(|r| r.aspect).unwrap_or(1.);
        let (dx, dy) = (f32::from(position.x - start.x), f32::from(position.y - start.y));
        // The corner follows the pointer along the box's diagonal.
        let next = from
            + match edge {
                Edge::East => dx,
                Edge::South => dy * aspect,
                Edge::SouthEast => (dx + dy / aspect) / (1. + 1. / (aspect * aspect)),
            };
        self.apply_resize(next, cx);
        true
    }

    /// Ends a handle drag: the new width is written if it changed.
    pub(super) fn embed_mouse_up(&mut self, cx: &mut Context<Self>) {
        let Some(resize) = self.media.ui.resize.as_mut() else { return };
        let Some((_, from, _)) = resize.drag.take() else { return };
        if resize.width != from {
            self.commit_resize(cx);
        } else {
            resize.pending = false;
            self.media.changed = true;
            cx.notify();
        }
    }

    /// Tracks the embed under the pointer (`None`: the pointer left).
    pub(super) fn embed_hover(&mut self, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let hovered = position.and_then(|p| self.embed_under(p)).map(|b| b.source.start);
        if hovered != self.media.ui.hovered {
            self.media.ui.hovered = hovered;
            cx.notify();
        }
    }

    /// Keys in resize mode, which holds the keyboard as its focused frame
    /// does: arrows step the width, Enter and Escape end it (Escape first
    /// cancels a drag), other keys do nothing. Returns whether it's on.
    pub(super) fn embed_key(&mut self, command: editor_core::input::EditorCommand, cx: &mut Context<Self>) -> bool {
        use editor_core::input::EditorCommand as C;
        let Some(resize) = self.media.ui.resize.as_ref() else { return false };
        let dragging = resize.drag.is_some();
        let step = |extend: bool| if extend { 50. } else { 10. };
        let direction = match command {
            C::CharRight { extend } | C::LineUp { extend } => Some(step(extend)),
            C::CharLeft { extend } | C::LineDown { extend } => Some(-step(extend)),
            _ => None,
        };
        match (direction, command) {
            (Some(delta), _) if !dragging => {
                let width = resize.width + delta;
                self.apply_resize(width, cx);
                let timer = cx.spawn(async move |editor, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                    let _ = editor.update(cx, |editor, cx| editor.commit_resize(cx));
                });
                if let Some(resize) = self.media.ui.resize.as_mut() {
                    resize.timer = Some(timer);
                }
            }
            (_, C::SimplifySelection) if dragging => {
                if let Some(resize) = self.media.ui.resize.as_mut() {
                    let (_, from, _) = resize.drag.take().expect("dragging");
                    resize.width = from;
                    resize.pending = false;
                }
                self.media.changed = true;
                cx.notify();
            }
            (_, C::Enter | C::SimplifySelection) => self.end_embed_resize(cx),
            _ => {}
        }
        true
    }

    /// Leaves resize mode, writing a pending size.
    pub(super) fn end_embed_resize(&mut self, cx: &mut Context<Self>) {
        if self.media.ui.resize.is_none() {
            return;
        }
        self.commit_resize(cx);
        if let Some(resize) = self.media.ui.resize.take()
            && resize.drag.is_some()
        {
            self.media.changed = true;
        }
        cx.notify();
    }

    /// Notes whether a right-click at `position` is on an embed resize mode
    /// can take (loaded, with a box; not in Reading view).
    pub(super) fn context_embed(&mut self, position: Point<Pixels>) {
        self.media.ui.menu = (self.mode() != ViewMode::Reading)
            .then(|| self.embed_under(position))
            .flatten()
            .filter(|b| b.layout.target.is_some() && !b.in_block)
            .map(|b| (b.source.start, b.view.spec.width.is_some() || b.view.spec.height.is_some()));
    }

    /// For the menu: whether the right-click was on a resizable embed, and
    /// whether it has a size (Reset size).
    pub(super) fn embed_menu(&self) -> Option<bool> {
        self.media.ui.menu.map(|(_, sized)| sized)
    }

    /// The menu's Resize: resize mode on the embed right-clicked.
    pub(super) fn start_embed_resize(&mut self, cx: &mut Context<Self>) {
        let Some((from, _)) = self.media.ui.menu else { return };
        self.end_embed_resize(cx);
        let Some(embed) = self.embed_box_at(from) else { return };
        let Some(target) = embed.target() else { return };
        let (w, h) = (f32::from(target.size.width), f32::from(target.size.height));
        if w <= 0. || h <= 0. {
            return;
        }
        let aspect = w / h;
        let maximum = maximum(&embed, aspect);
        self.media.ui.resize = Some(Resize {
            from,
            len: embed.source.end - embed.source.start,
            spec: embed.view.spec.clone(),
            aspect,
            width: w.round(),
            pending: false,
            maximum,
            drag: None,
            timer: None,
        });
        cx.notify();
    }

    /// The menu's Reset size: the embed's source without its size.
    pub(super) fn reset_embed_size(&mut self, cx: &mut Context<Self>) {
        let Some((from, _)) = self.media.ui.menu else { return };
        let Some(embed) = self.embed_box_at(from) else { return };
        let source = self.text()[embed.source.start as usize..embed.source.end as usize].to_owned();
        if let Some(next) = embeds::resize_embed_source(&source, None, None)
            && next != source
        {
            self.replace_embed_source(embed.source.clone(), &next, cx);
        }
    }

    /// `apply(next)`: the clamped width, drawn at once.
    fn apply_resize(&mut self, next: f32, cx: &mut Context<Self>) {
        let Some(from) = self.media.ui.resize.as_ref().map(|r| r.from) else { return };
        let embed = self.embed_box_at(from);
        let Some(resize) = self.media.ui.resize.as_mut() else { return };
        if let Some(embed) = embed {
            resize.maximum = maximum(&embed, resize.aspect);
        }
        let width = next.min(resize.maximum).max(MINIMUM).round();
        if width != resize.width || !resize.pending {
            resize.width = width;
            resize.pending = true;
            self.media.changed = true;
            cx.notify();
        }
    }

    /// `commit()`: writes the drawn width (and a height, if the embed had
    /// one) into the embed's source.
    fn commit_resize(&mut self, cx: &mut Context<Self>) {
        let Some(resize) = self.media.ui.resize.as_mut() else { return };
        resize.timer = None;
        if !std::mem::take(&mut resize.pending) {
            return;
        }
        let (width, height) = (resize.width, resize.spec.height.map(|_| resize.width / resize.aspect));
        let range = resize.from..resize.from + resize.len;
        let Some(source) = self.text().get(range.start as usize..range.end as usize).map(str::to_owned) else { return };
        let next = embeds::resize_embed_source(&source, Some(width as f64), height.map(f64::from));
        self.media.changed = true;
        match next {
            Some(next) if next != source => {
                if let Some(resize) = self.media.ui.resize.as_mut() {
                    resize.len = next.len() as u32;
                }
                self.replace_embed_source(range, &next, cx);
            }
            _ => cx.notify(),
        }
    }

    /// The pointer over an embed's controls.
    pub(super) fn embed_cursor(&self, position: Point<Pixels>) -> Option<CursorStyle> {
        if let Some(resize) = &self.media.ui.resize
            && let Some(target) = self.embed_box_at(resize.from).and_then(|b| b.target())
            && let Some(edge) = handle_at(target, position)
        {
            return Some(match edge {
                Edge::East => CursorStyle::ResizeLeftRight,
                Edge::South => CursorStyle::ResizeUpDown,
                Edge::SouthEast => CursorStyle::ResizeUpLeftDownRight,
            });
        }
        let embed = self.embed_under(position)?;
        let editable = self.mode() != ViewMode::Reading;
        if editable && !embed.in_block && self.media.ui.hovered == Some(embed.source.start) && embed.edit_button().contains(&position) {
            return Some(CursorStyle::Arrow);
        }
        let in_target = embed.target().is_some_and(|t| t.contains(&position));
        match &*embed.view.content {
            Content::Media(_) => Some(CursorStyle::Arrow),
            Content::Pdf { .. } if in_target => Some(CursorStyle::PointingHand),
            Content::Drawing(_) if !embed.in_block => Some(CursorStyle::PointingHand),
            _ => None,
        }
    }

    /// A press on a player: play or pause, seek on the track, mute; a
    /// press on a video's picture plays or pauses it.
    fn player_press(&mut self, embed: &EmbedBox, info: &MediaInfo, position: Point<Pixels>, cx: &mut Context<Self>) {
        let bounds = embed.target().unwrap_or_else(|| embed.host());
        let Some(zone) = control_at(bounds, info.video, position) else { return };
        crate::audio::register(cx, Self::audio_sources, Self::control_audio, Self::apply_audio);
        let entry = match self.media.ui.players.entry(player_key(&info.url, embed.view.instance)) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let Some(player) = super::platform::Player::new(&info.url, info.video) else { return };
                // At its pane's and the master's volume.
                crate::audio::reapply(cx.entity_id(), cx);
                // Verification runs never make a sound.
                if std::env::var_os("NOTOLIBRA_CAPTURE").is_some() {
                    player.set_muted(true);
                }
                entry.insert(PlayerEntry { player })
            }
        };
        let player = &entry.player;
        match zone {
            Zone::Play | Zone::Picture => {
                if player.playing() {
                    player.pause();
                } else {
                    // An ended player starts over, as `play()` does.
                    if info.duration > 0. && player.time() >= info.duration - 0.05 {
                        player.seek(0.);
                    }
                    player.play();
                }
            }
            Zone::Track(fraction) => player.seek(fraction * info.duration),
            Zone::Mute => player.set_muted(!player.muted()),
        }
        cx.notify();
    }

    /// The note's audio and video embeds that have played (the ribbon's Audio panel).
    fn audio_sources(&self, _: &App) -> Vec<crate::audio::Source> {
        let mut sources: Vec<crate::audio::Source> = self
            .media
            .ui
            .players
            .iter()
            .filter(|(_, entry)| entry.player.playing() || entry.player.time() > 0.)
            .map(|(key, entry)| {
                let url = key.split_once(':').map_or(key.as_str(), |(_, url)| url);
                let name = url.trim_end_matches('/').rsplit('/').next().unwrap_or(url);
                let name = name.replace("%20", " ");
                let mut source = crate::audio::Source::new(key.clone(), crate::audio::Kind::Embed, name, "In a note");
                source.playing = entry.player.playing();
                source.muted = entry.player.muted();
                source
            })
            .collect();
        sources.sort_by(|a, b| a.key.cmp(&b.key));
        sources
    }

    fn control_audio(&mut self, key: &str, control: crate::audio::Control, cx: &mut Context<Self>) {
        let Some(entry) = self.media.ui.players.get(key) else { return };
        match control {
            crate::audio::Control::Play => entry.player.play(),
            crate::audio::Control::Pause => entry.player.pause(),
            crate::audio::Control::Mute(on) => entry.player.set_muted(on),
        }
        cx.notify();
    }

    /// The volume and mutes the audio model works out (`crate::audio`),
    /// for each of the note's players.
    fn apply_audio(&mut self, mix: &crate::audio::Mix, cx: &mut Context<Self>) {
        for (key, entry) in &self.media.ui.players {
            entry.player.set_output(mix.output(key));
        }
        cx.notify();
    }

    /// For verification runs: a player's time and whether it's playing.
    pub fn player_for_test(&self) -> Option<(f64, bool, bool)> {
        self.media.ui.players.values().next().map(|entry| {
            let frame = entry.player.frame().is_some();
            (entry.player.time(), entry.player.playing(), frame)
        })
    }

    /// For verification runs: the source range, margin box and resize box of
    /// each drawn embed.
    pub fn embeds_for_test(&self) -> Vec<(Range<u32>, Bounds<Pixels>, Option<Bounds<Pixels>>)> {
        self.embed_boxes().into_iter().map(|b| (b.source.clone(), b.bounds, b.target())).collect()
    }

    /// For verification runs: the first player's source range and the
    /// centre of its play button (audio and video, in tables and callouts too).
    pub fn play_button_for_test(&self) -> Option<(Range<u32>, Point<Pixels>)> {
        self.embed_boxes().into_iter().find_map(|embed| {
            let Content::Media(info) = &*embed.view.content else { return None };
            let bounds = embed.target().unwrap_or_else(|| embed.host());
            let c = controls(bounds, info.video);
            Some((embed.source.clone(), point(c.play, c.row)))
        })
    }

    /// For verification runs: why each embed that couldn't load failed.
    pub fn embed_failures_for_test(&self) -> Vec<String> {
        self.media.failures_for_test()
    }

    /// For verification runs: the hovered embed's source start.
    pub fn hovered_for_test(&self) -> Option<u32> {
        self.media.ui.hovered
    }

    /// For verification runs: resize mode's width and whether it is on.
    pub fn resize_for_test(&self) -> Option<f32> {
        self.media.ui.resize.as_ref().map(|r| r.width)
    }
}

/// `maximum()`: the line's room right of the box, and its `max-height`
/// times the aspect ratio, at most 4096.
fn maximum(embed: &EmbedBox, aspect: f32) -> f32 {
    let Some((target, max_height)) = embed.layout.target else { return 4096. };
    let left = embed.bounds.origin.x + target.origin.x;
    let room = f32::from(embed.line_right - left);
    let tallest = max_height.map(|h| h * aspect).unwrap_or(f32::INFINITY);
    room.min(tallest).min(4096.).floor().max(MINIMUM)
}

/// The resize handle at `position` (`.embed-resize-handle` boxes: the
/// right edge's 12px strip, the bottom's, the 16px corner on top).
fn handle_at(target: Bounds<Pixels>, position: Point<Pixels>) -> Option<Edge> {
    let (right, bottom) = (target.right(), target.bottom());
    let (w, h) = (target.size.width, target.size.height);
    // Placed against the frame's padding box, 2px inside its border.
    let corner = Bounds::new(point(right - px(9.), bottom - px(9.)), size(px(16.), px(16.)));
    let east_height = px(40.).min((h - px(4.)) * 0.6);
    let east = Bounds::new(point(right - px(6.), target.center().y - east_height / 2.), size(px(12.), east_height));
    let south_width = px(40.).min((w - px(4.)) * 0.6);
    let south = Bounds::new(point(target.center().x - south_width / 2., bottom - px(6.)), size(south_width, px(12.)));
    if corner.contains(&position) {
        Some(Edge::SouthEast)
    } else if east.contains(&position) {
        Some(Edge::East)
    } else if south.contains(&position) {
        Some(Edge::South)
    } else {
        None
    }
}

// ----- Players ----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    Play,
    Mute,
    Track(f64),
    Picture,
}

/// Chromium's control geometry, measured from Electron (2026-10-17): video
/// buttons on a row 48.5px above the bottom (play 24.5px from the left,
/// volume 120.5px, full screen 72.5px and the menu 24.5px from the right),
/// the time 48px from the left, and a 4px track 16px in from each side,
/// 22.5px above the bottom. Audio: a 54px pill with play 26.5px from the
/// left, the time at 47px, the track from 129.5px to 90.5px from the right,
/// volume 58.5px and the menu 26.5px from the right.
struct Controls {
    row: Pixels,
    play: Pixels,
    time: Pixels,
    volume: Pixels,
    fullscreen: Option<Pixels>,
    menu: Pixels,
    track: (Pixels, Pixels, Pixels),
}

fn controls(bounds: Bounds<Pixels>, video: bool) -> Controls {
    let (left, right) = (bounds.left(), bounds.right());
    if video {
        let row = bounds.bottom() - px(48.5);
        Controls {
            row,
            play: left + px(24.5),
            time: left + px(48.),
            volume: right - px(120.5),
            fullscreen: Some(right - px(72.5)),
            menu: right - px(24.5),
            track: (left + px(16.), right - px(16.), bounds.bottom() - px(22.5)),
        }
    } else {
        let row = bounds.center().y;
        Controls {
            row,
            play: left + px(26.5),
            time: left + px(47.),
            volume: right - px(58.5),
            fullscreen: None,
            menu: right - px(26.5),
            track: (left + px(129.5), (right - px(90.5)).max(left + px(130.)), row),
        }
    }
}

fn control_at(bounds: Bounds<Pixels>, video: bool, position: Point<Pixels>) -> Option<Zone> {
    if !bounds.contains(&position) {
        return None;
    }
    let c = controls(bounds, video);
    let near = |x: Pixels, y: Pixels| (position.x - x).abs() <= px(16.) && (position.y - y).abs() <= px(16.);
    let (track_left, track_right, track_y) = c.track;
    if near(c.play, c.row) {
        Some(Zone::Play)
    } else if near(c.volume, c.row) {
        Some(Zone::Mute)
    } else if (position.y - track_y).abs() <= px(8.) && position.x >= track_left && position.x <= track_right {
        Some(Zone::Track(f64::from(f32::from((position.x - track_left) / (track_right - track_left)).clamp(0., 1.))))
    } else if video && position.y < c.row - px(16.) {
        Some(Zone::Picture)
    } else if !video && position.x < track_left {
        // An audio player's left end (the button and the time) plays or
        // pauses, so a press needn't land on the small icon.
        Some(Zone::Play)
    } else {
        None
    }
}

/// `m:ss` (`h:mm:ss` from an hour), as Chromium shows times.
fn clock(seconds: f64) -> String {
    let total = if seconds.is_finite() { seconds.max(0.).floor() as u64 } else { 0 };
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    gpui::Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }.into()
}

/// A line of system-font text in `color`.
fn label(text: &str, font_size: f32, color: Hsla, theme: &Theme, metrics: Metrics, window: &mut Window) -> Rc<LineLayout> {
    Rc::new(super::layout::layout_line(
        text,
        &LineDecorations { color: Some(color), ..Default::default() },
        px(10_000.),
        &system_theme(theme),
        Metrics { font_size: px(font_size), line_height: px(font_size * 1.2), ..metrics },
        window,
    ))
}

/// A video's black box with its picture (layout draws the poster; a
/// playing player, its frame).
fn video_backdrop(bounds: Bounds<Pixels>, poster: Option<(Bounds<Pixels>, Arc<RenderImage>)>) -> Vec<Item> {
    let mut items = vec![Item::Rect { bounds, background: gpui::black(), border: None, radius: px(0.) }];
    if let Some((content, image)) = poster {
        items.push(Item::Image { bounds, content, image, radius: px(0.) });
    }
    items
}

/// A player's box and controls: `poster` for a video at rest.
pub fn player_items(
    bounds: Bounds<Pixels>,
    poster: Option<(Bounds<Pixels>, Arc<RenderImage>)>,
    video: bool,
    state: &PlayerState,
    theme: &Theme,
    metrics: Metrics,
    window: &mut Window,
) -> Vec<Item> {
    let mut items = if video { video_backdrop(bounds, poster) } else { Vec::new() };
    items.extend(player_controls(bounds, video, state, theme, metrics, window));
    items
}

/// Chromium's controls: the play or pause button, the time, the track,
/// volume, full screen (video) and the menu; on video, over a gradient.
fn player_controls(
    bounds: Bounds<Pixels>,
    video: bool,
    state: &PlayerState,
    theme: &Theme,
    metrics: Metrics,
    window: &mut Window,
) -> Vec<Item> {
    let mut items = Vec::new();
    let white = gpui::white();
    if video {
        if !state.controls {
            return items;
        }
        // The panel's shade: clear 94px up, nearly opaque at the bottom.
        let bottom = bounds.bottom();
        let shade = |from: f32, to: f32, a: f32, b: f32| Item::Gradient {
            bounds: Bounds::new(point(bounds.left(), bottom - px(from)), size(bounds.size.width, px(from - to))),
            top: rgba(0, 0, 0, a),
            bottom: rgba(0, 0, 0, b),
        };
        let height = f32::from(bounds.size.height);
        if height >= 94. {
            items.push(shade(94., 40., 0., 0.75));
            items.push(shade(40., 15., 0.75, 0.97));
            items.push(shade(15., 0., 0.97, 1.));
        } else {
            items.push(shade(height, 0., 0.3, 1.));
        }
    } else {
        items.push(Item::Rect { bounds, background: rgba(54, 54, 55, 1.), border: None, radius: bounds.size.height / 2. });
    }
    let c = controls(bounds, video);
    // Play: a filled triangle; pause: two bars.
    if state.playing {
        for dx in [-4.5, 1.5] {
            items.push(Item::Rect {
                bounds: Bounds::new(point(c.play + px(dx), c.row - px(5.5)), size(px(3.), px(11.))),
                background: white,
                border: None,
                radius: px(0.),
            });
        }
    } else {
        items.push(Item::Polygon {
            points: vec![point(c.play - px(4.), c.row - px(5.5)), point(c.play + px(5.25), c.row), point(c.play - px(4.), c.row + px(5.5))],
            color: white,
        });
    }
    let time = if f32::from(bounds.size.width) >= 300. {
        // AVFoundation leaves out AAC priming that Chromium's length counts
        // (a 3 s clip: 2.99 s against 3.02 s), hence the 50 ms.
        format!("{} / {}", clock(state.time), clock(state.duration + 0.05))
    } else {
        clock(state.time)
    };
    let text = label(&time, 14., rgba(255, 255, 255, if video { 1. } else { 0.9 }), theme, metrics, window);
    items.push(Item::Line { origin: point(c.time, c.row - text.height / 2.), layout: text });
    // The track and how far it has played.
    let (left, right, y) = c.track;
    if right > left {
        let track = Bounds::new(point(left, y - px(2.)), size(right - left, px(4.)));
        let grey = if video { rgba(174, 174, 180, 1.) } else { rgba(181, 181, 182, 1.) };
        items.push(Item::Rect { bounds: track, background: grey, border: None, radius: px(2.) });
        if state.duration > 0. && state.time > 0. {
            let done = track.size.width * (state.time / state.duration).clamp(0., 1.) as f32;
            items.push(Item::Rect {
                bounds: Bounds::new(track.origin, size(done, px(4.))),
                background: white,
                border: None,
                radius: px(2.),
            });
        }
    }
    // Volume: a speaker and one wave (none when muted).
    let (vx, vy) = (c.volume, c.row);
    items.push(Item::Polygon {
        points: vec![
            point(vx - px(7.), vy - px(2.5)),
            point(vx - px(4.), vy - px(2.5)),
            point(vx, vy - px(6.5)),
            point(vx, vy + px(6.5)),
            point(vx - px(4.), vy + px(2.5)),
            point(vx - px(7.), vy + px(2.5)),
        ],
        color: white,
    });
    if state.muted {
        items.push(Item::Polygon {
            // A slash through the waves' place.
            points: vec![
                point(vx + px(1.5), vy - px(4.)),
                point(vx + px(2.9), vy - px(5.4)),
                point(vx + px(8.5), vy + px(4.)),
                point(vx + px(7.1), vy + px(5.4)),
            ],
            color: white,
        });
    } else {
        let mut wave = Vec::new();
        for step in 0..=12 {
            let angle = -1.05 + 2.1 * step as f32 / 12.;
            wave.push(point(vx + px(1.5 + 6.5 * angle.cos()), vy + px(6.5 * angle.sin())));
        }
        for step in (0..=12).rev() {
            let angle = -1.05 + 2.1 * step as f32 / 12.;
            wave.push(point(vx + px(1.5 + 4.5 * angle.cos()), vy + px(4.5 * angle.sin())));
        }
        items.push(Item::Polygon { points: wave, color: white });
    }
    // Full screen: four corners.
    if let Some(fx) = c.fullscreen {
        for (sx, sy) in [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)] {
            let corner = point(fx + px(6. * sx), c.row + px(6. * sy));
            let horizontal = Bounds::new(
                point(if sx < 0. { corner.x } else { corner.x - px(4.) }, if sy < 0. { corner.y } else { corner.y - px(2.) }),
                size(px(4.), px(2.)),
            );
            let vertical = Bounds::new(
                point(if sx < 0. { corner.x } else { corner.x - px(2.) }, if sy < 0. { corner.y } else { corner.y - px(4.) }),
                size(px(2.), px(4.)),
            );
            for bounds in [horizontal, vertical] {
                items.push(Item::Rect { bounds, background: white, border: None, radius: px(0.) });
            }
        }
    }
    // The menu: three dots.
    for dy in [-5.5, 0., 5.5] {
        items.push(Item::Rect {
            bounds: Bounds::new(point(c.menu - px(1.75), c.row + px(dy) - px(1.75)), size(px(3.5), px(3.5))),
            background: white,
            border: None,
            radius: px(1.75),
        });
    }
    items
}

// ----- Overlay ----------------------------------------------------------------

/// What draws over the embeds this frame, in window coordinates.
pub enum Piece {
    Items(Vec<Item>),
    Frame(Bounds<Pixels>, super::platform::VideoFrame),
}

/// Players' live state, hover details and resize mode, over the embeds.
pub fn overlay(editor: &NoteEditor, theme: &Theme, metrics: Metrics, window: &mut Window) -> Vec<Piece> {
    let ui = &editor.media.ui;
    let mut pieces = Vec::new();
    let editable = editor.mode() != ViewMode::Reading;
    let mut animate = false;
    for embed in editor.embed_boxes() {
        let hovered = ui.hovered == Some(embed.source.start);
        let resizing = ui.resize.as_ref().is_some_and(|r| r.from == embed.source.start);
        if let Content::Media(info) = &*embed.view.content
            && let Some(entry) = ui.players.get(&player_key(&info.url, embed.view.instance))
        {
            let player = &entry.player;
            let playing = player.playing();
            animate |= playing;
            let state =
                PlayerState { time: player.time(), duration: info.duration, playing, muted: player.muted(), controls: !playing || hovered };
            let bounds = embed.target().unwrap_or_else(|| embed.host());
            if info.video {
                let picture = embed.layout.items.iter().find_map(|item| match item {
                    Item::Image { content, .. } => Some(Bounds::new(embed.bounds.origin + content.origin, content.size)),
                    _ => None,
                });
                pieces.push(Piece::Items(video_backdrop(bounds, None)));
                match (player.frame(), picture) {
                    (Some(frame), Some(picture)) => pieces.push(Piece::Frame(picture, frame)),
                    (_, picture) => {
                        let poster = picture.zip(info.poster.clone());
                        pieces.push(Piece::Items(video_backdrop(bounds, poster)));
                    }
                }
            }
            pieces.push(Piece::Items(player_controls(bounds, info.video, &state, theme, metrics, window)));
        }
        if hovered && !resizing {
            let mut items = Vec::new();
            if let Content::Drawing(drawing) = &*embed.view.content
                && !embed.in_block
            {
                let host = embed.host();
                let frame = Bounds::new(point(host.left(), host.top() + px(4.)), size(host.size.width, host.size.height - px(8.)));
                if drawing.image.is_some() {
                    // `box-shadow: 0 0 0 1px` the accent at 45%.
                    items.push(Item::Rect {
                        bounds: Bounds::new(frame.origin - point(px(1.), px(1.)), frame.size + size(px(2.), px(2.))),
                        background: gpui::transparent_black(),
                        border: Some((theme.accent.opacity(0.45), gpui::BorderStyle::Solid)),
                        radius: px(9.),
                    });
                }
                // `.drawing-embed-open`: 12px, 3px 8px padding, a 1px border,
                // 6px corners, 6px in from the frame's bottom right.
                // `color: var(--text); background: color-mix(in srgb, var(--pane) 88%, transparent)`.
                let text = label_in(theme, "Open drawing", 12., theme.ui_text, metrics, window);
                let width = text_width(&text) + px(18.);
                let height = text.height + px(8.);
                let at = point(frame.right() - px(6.) - width, frame.bottom() - px(6.) - height);
                let pane: Hsla = theme.pane.opacity(0.88);
                items.push(Item::Rect {
                    bounds: Bounds::new(at, size(width, height)),
                    background: pane,
                    border: Some((theme.border, gpui::BorderStyle::Solid)),
                    radius: px(6.),
                });
                items.push(Item::Line { origin: at + point(px(9.), px(4.)), layout: text });
            }
            if editable && embed.hover_button() {
                let button = embed.edit_button();
                items.push(Item::Rect { bounds: button, background: theme.code_background, border: None, radius: px(6.) });
                let text = label_in(theme, "Edit embed", 11., theme.text, metrics, window);
                items.push(Item::Line { origin: button.origin + point(px(8.), px(4.)), layout: text });
            }
            pieces.push(Piece::Items(items));
        }
        if resizing && let Some(target) = embed.target() {
            pieces.push(Piece::Items(resize_frame(target, theme, metrics, window)));
        }
    }
    if animate {
        window.request_animation_frame();
    }
    pieces
}

/// A line in the note's font (the Edit embed button and drawing label
/// inherit it).
fn label_in(theme: &Theme, text: &str, font_size: f32, color: Hsla, metrics: Metrics, window: &mut Window) -> Rc<LineLayout> {
    Rc::new(super::layout::layout_line(
        text,
        &LineDecorations { color: Some(color), ..Default::default() },
        px(10_000.),
        theme,
        Metrics { font_size: px(font_size), line_height: px(font_size * 1.5), ..metrics },
        window,
    ))
}

/// `.embed-resize`: a 2px accent border with 3px corners, the handles
/// (6px bars 34px long, or 60% of the side less 6px, centred across the
/// right and bottom edges; a 12px square over the corner), and the
/// `W × H` readout 8px in from the top right (11px tabular figures, 2px 6px
/// padding, 4px corners, the code background at 90%).
fn resize_frame(target: Bounds<Pixels>, theme: &Theme, metrics: Metrics, window: &mut Window) -> Vec<Item> {
    let accent = theme.accent;
    let (right, bottom) = (target.right(), target.bottom());
    let mut items = vec![Item::Rect {
        bounds: target,
        background: gpui::transparent_black(),
        border: Some((accent, gpui::BorderStyle::Solid)),
        radius: px(3.),
    }];
    // gpui borders are 1px here; the second ring makes 2px.
    items.push(Item::Rect {
        bounds: Bounds::new(target.origin + point(px(1.), px(1.)), target.size - size(px(2.), px(2.))),
        background: gpui::transparent_black(),
        border: Some((accent, gpui::BorderStyle::Solid)),
        radius: px(2.),
    });
    // The handles sit against the frame's padding box, 2px inside its border.
    let east = px(40.).min((target.size.height - px(4.)) * 0.6) - px(6.);
    items.push(Item::Rect {
        bounds: Bounds::new(point(right - px(3.), target.center().y - east / 2.), size(px(6.), east)),
        background: accent,
        border: None,
        radius: px(3.),
    });
    let south = px(40.).min((target.size.width - px(4.)) * 0.6) - px(6.);
    items.push(Item::Rect {
        bounds: Bounds::new(point(target.center().x - south / 2., bottom - px(3.)), size(south, px(6.))),
        background: accent,
        border: None,
        radius: px(3.),
    });
    items.push(Item::Rect {
        bounds: Bounds::new(point(right - px(7.), bottom - px(7.)), size(px(12.), px(12.))),
        background: accent,
        border: None,
        radius: px(4.),
    });
    let readout = format!("{} × {}", f32::from(target.size.width).round(), f32::from(target.size.height).round());
    let text = tabular_label(&readout, theme, metrics, window);
    let width = text_width(&text) + px(12.);
    let height = text.height + px(4.);
    let at = point(right - px(8.) - width, target.top() + px(8.));
    let mut background = theme.code_background;
    background.a *= 0.9;
    items.push(Item::Rect { bounds: Bounds::new(at, size(width, height)), background, border: None, radius: px(4.) });
    items.push(Item::Line { origin: at + point(px(6.), px(2.)), layout: text });
    items
}

/// 11px tabular figures in the note's font (`font-variant-numeric:
/// tabular-nums`; Inter's figures are tabular).
fn tabular_label(text: &str, theme: &Theme, metrics: Metrics, window: &mut Window) -> Rc<LineLayout> {
    Rc::new(super::layout::layout_line(
        text,
        &LineDecorations { color: Some(theme.text), ..Default::default() },
        px(10_000.),
        theme,
        Metrics { font_size: px(11.), line_height: px(13.), ..metrics },
        window,
    ))
}

/// Paints the overlay.
pub fn paint_overlay(pieces: Vec<Piece>, theme: &Theme, window: &mut Window, cx: &mut App) {
    for piece in pieces {
        match piece {
            Piece::Items(items) => super::media::paint_items(point(px(0.), px(0.)), &items, theme, window, cx),
            Piece::Frame(bounds, frame) => super::platform::paint_frame(window, bounds, frame),
        }
    }
}
