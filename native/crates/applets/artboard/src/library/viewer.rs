//! The viewer (`Viewer.tsx`), after Eagle's detail view: it replaces the
//! grid while the sidebar and inspector stay. Pictures are drawn from the
//! shared mip cache (`crate::images`) at the level the zoom needs, in tiles,
//! so a 6000 px photo zooms to 800% sharp and pans at the display's rate.
//!
//! Smart zoom on opening (`library::viewer::smart_view`), the wheel zooming
//! about the pointer by Eagle's step (or panning or paging, by setting),
//! pinch, drag to pan within the picture, easing to each target, ← → A D to
//! step without wrapping, + − ⌘0 ⌘9 and backtick, the zoom presets, the
//! navigator (⌥⌘8), ⇧R and ⇧F turning and flipping the view only, ⌥⌘G
//! grayscale, 0–5 to rate, each item's zoom remembered for the session.
//! Video and audio play through AVFoundation (`super::player`) with media
//! controls, the keys and the wheel of `Viewer.tsx`; other files show their
//! system preview and an Open button.

use super::{LibraryModel, LibraryView, ModelEvent};
use crate::images::{Affine, GpuTextures, Placement, level_resident, mips, paint_level};
use ::ui::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use image_cache::Lookup;
use library::controller::ViewPatch;
use library::model::{FileKind, LibraryItem, file_kind, item_path};
use library::viewer::{FitMode, PRESETS, ScrollAction, View, ViewerCommand, ViewerPreferences, ViewerSession, WheelInput};
use std::sync::Arc;
use std::time::Duration;

fn preferences_file() -> Option<std::path::PathBuf> {
    crate::vaults::support_dir().map(|d| d.join("library-viewer.json"))
}

/// The session's memory lives as long as the app (`remembered`, `lastMode`).
fn session() -> &'static std::sync::Mutex<ViewerSession> {
    static SESSION: std::sync::OnceLock<std::sync::Mutex<ViewerSession>> = std::sync::OnceLock::new();
    SESSION.get_or_init(Default::default)
}

pub struct LibraryViewer {
    model: Entity<LibraryModel>,
    view: WeakEntity<LibraryView>,
    focus: FocusHandle,
    preferences: ViewerPreferences,
    /// The item shown, and its natural size.
    item: Option<Arc<LibraryItem>>,
    size: (f64, f64),
    /// Where the view is heading, and where it is.
    target: View,
    current: View,
    fitted: bool,
    rotation: u16,
    flipped: bool,
    gray: bool,
    playing: bool,
    /// The stage's bounds last frame.
    stage: Bounds<Pixels>,
    drag: Option<(Point<Pixels>, View)>,
    owner: u64,
    listener: u64,
    /// Video and audio: the player, whether its loop, position and autoplay
    /// were applied once it loaded, whether it loops, and the seek bar's bounds.
    #[cfg(target_os = "macos")]
    pub player: Option<super::player::Player>,
    media_started: bool,
    looping: bool,
    /// A video frame was drawn this item.
    shown_frame: bool,
    seek_bar: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    _slideshow: Option<Task<()>>,
    _wake: Task<()>,
    _model: Subscription,
}

impl LibraryViewer {
    pub fn new(model: Entity<LibraryModel>, view: WeakEntity<LibraryView>, cx: &mut Context<Self>) -> Self {
        // Its player plays in the Library's pane (`crate::audio`).
        crate::audio::nest(cx.entity_id(), view.entity_id(), cx);
        let subscription = cx.subscribe(&model, |this, _, event: &ModelEvent, cx| {
            if matches!(event, ModelEvent::Viewer | ModelEvent::Data) {
                this.sync_item(cx);
                cx.notify();
            }
        });
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let listener = mips().subscribe(move || drop(tx.unbounded_send(())));
        let wake = cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while rx.next().await.is_some() {
                while rx.try_recv().is_ok() {}
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let owner = GpuTextures::new_owner(cx);
        cx.on_release(|this: &mut Self, cx| {
            mips().unsubscribe(this.listener);
            GpuTextures::global(cx).release_owner(this.owner);
        })
        .detach();
        let preferences = preferences_file()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let focus = cx.focus_handle();
        cx.defer({
            let focus = focus.clone();
            move |cx| {
                if let Some(window) = cx.active_window() {
                    let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
                }
            }
        });
        let mut viewer = LibraryViewer {
            model,
            view,
            focus,
            preferences,
            item: None,
            size: (1., 1.),
            target: View::default(),
            current: View::default(),
            fitted: false,
            rotation: 0,
            flipped: false,
            gray: false,
            playing: false,
            stage: Bounds::default(),
            drag: None,
            owner,
            listener,
            #[cfg(target_os = "macos")]
            player: None,
            media_started: false,
            looping: false,
            shown_frame: false,
            seek_bar: Default::default(),
            _slideshow: None,
            _wake: wake,
            _model: subscription,
        };
        viewer.sync_item(cx);
        viewer
    }

    /// The zoom shown now (easing toward the target).
    pub fn zoom(&self) -> f64 {
        self.current.zoom
    }

    /// A new item: its size, rotation and flip reset, fitted on the next frame.
    fn sync_item(&mut self, cx: &mut Context<Self>) {
        let id = self.model.read(cx).controller.view.viewer.clone();
        let item = id.and_then(|id| self.model.read(cx).controller.item(&id).cloned());
        if item.as_ref().map(|i| &i.id) != self.item.as_ref().map(|i| &i.id) {
            self.fitted = false;
            self.rotation = 0;
            self.flipped = false;
            self.size = item.as_ref().and_then(|i| i.w.zip(i.h)).unwrap_or((1., 1.));
            self.open_media(item.as_deref(), cx);
            if let Some(item) = &item {
                // The next image is decoded meanwhile, so stepping is instant.
                let order = self.order(cx);
                if let Some(next) = order.iter().position(|id| *id == item.id).and_then(|i| order.get(i + 1))
                    && let Some(next) = self.model.read(cx).controller.item(next)
                    && library::model::decodable(&next.ext)
                {
                    let _ = mips().status(&self.model.read(cx).absolute(&next.src));
                }
            }
        }
        self.item = item;
    }

    /// The item's player, for video and audio (the last item's position is remembered).
    fn open_media(&mut self, item: Option<&LibraryItem>, cx: &mut Context<Self>) {
        self.remember_position();
        self.media_started = false;
        self.looping = false;
        self.shown_frame = false;
        #[cfg(target_os = "macos")]
        {
            crate::audio::register(cx, Self::audio_sources, Self::control_audio, Self::apply_audio);
            self.player = item.filter(|i| matches!(file_kind(&i.ext), FileKind::Video | FileKind::Audio)).and_then(|item| {
                let absolute = self.model.read(cx).absolute(&item.src);
                super::player::Player::open(&absolute, file_kind(&item.ext) == FileKind::Video)
            });
            // At its pane's and the master's volume.
            crate::audio::reapply(cx.entity_id(), cx);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (item, cx);
    }

    /// The item's video or audio, once it has played (the ribbon's Audio panel).
    #[cfg(target_os = "macos")]
    fn audio_sources(&self, _: &App) -> Vec<crate::audio::Source> {
        let (Some(player), Some(item)) = (&self.player, &self.item) else { return Vec::new() };
        if !player.playing() && player.position() <= 0. {
            return Vec::new();
        }
        let kind = if file_kind(&item.ext) == FileKind::Video { crate::audio::Kind::Media } else { crate::audio::Kind::Embed };
        let mut source = crate::audio::Source::new("media", kind, item.name.clone(), "Library");
        source.playing = player.playing();
        source.muted = player.muted();
        vec![source]
    }

    #[cfg(target_os = "macos")]
    fn control_audio(&mut self, _: &str, control: crate::audio::Control, cx: &mut Context<Self>) {
        let Some(player) = &self.player else { return };
        match control {
            crate::audio::Control::Play => player.play(),
            crate::audio::Control::Pause => player.pause(),
            crate::audio::Control::Mute(on) => player.set_muted(on),
        }
        cx.notify();
    }

    /// The volume and mutes the audio model works out (`crate::audio`),
    /// composed with the viewer's own.
    #[cfg(target_os = "macos")]
    fn apply_audio(&mut self, mix: &crate::audio::Mix, cx: &mut Context<Self>) {
        if let Some(player) = &self.player {
            player.set_output(mix.output("media"));
        }
        cx.notify();
    }

    /// `onTimeUpdate`: the position, for the next time the item opens this session.
    fn remember_position(&mut self) {
        #[cfg(target_os = "macos")]
        if let (Some(player), Some(item)) = (&self.player, &self.item)
            && self.preferences.remember_position
            && self.media_started
            && file_kind(&item.ext) == FileKind::Video
        {
            session().lock().unwrap().positions.insert(item.id.clone(), player.position());
        }
    }

    /// Once loaded (`onLoadedMetadata`): clips up to 30 s loop, the remembered
    /// position comes back, a missing length (and size) is written to the item,
    /// and it plays if autoplay is on. Then each frame: looping at the end.
    fn tick_media(&mut self, cx: &mut Context<Self>) -> bool {
        #[cfg(target_os = "macos")]
        {
            let (Some(player), Some(item)) = (&self.player, self.item.clone()) else { return false };
            if !self.media_started {
                let Some(duration) = player.duration() else { return true };
                self.media_started = true;
                let video = file_kind(&item.ext) == FileKind::Video;
                self.looping = video && library::viewer::loops(&self.preferences, duration);
                let position = session().lock().unwrap().positions.get(&item.id).copied();
                if video
                    && self.preferences.remember_position
                    && let Some(position) = position.filter(|p| *p < duration - 0.5)
                {
                    player.seek(position);
                }
                if item.duration.is_none() && !self.model.read(cx).controller.readonly {
                    let size = if video && item.w.is_none() { player.size() } else { None };
                    let patch = library::controller::Annotation {
                        duration: Some(duration),
                        w: size.map(|s| s.0.round()),
                        h: size.map(|s| s.1.round()),
                        ..Default::default()
                    };
                    let id = item.id.clone();
                    self.model.update(cx, |m, cx| m.act(cx, |c| c.annotate(&id, &patch)));
                }
                if self.preferences.auto_play {
                    player.play();
                }
            }
            let player = self.player.as_ref().expect("player");
            if self.looping
                && let Some(duration) = player.duration()
                && player.position() >= duration - 0.05
            {
                player.seek(0.);
                player.play();
            }
            self.remember_position();
            return self.player.as_ref().is_some_and(|p| p.playing());
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = cx;
            false
        }
    }

    /// Whether a video frame is showing (for verification runs).
    pub fn has_frame(&self) -> bool {
        #[cfg(target_os = "macos")]
        return self.shown_frame;
        #[cfg(not(target_os = "macos"))]
        false
    }

    /// Seeks by `by` seconds, within the item (`seek`).
    #[cfg(target_os = "macos")]
    fn seek_by(&self, by: f64) {
        if let Some(player) = &self.player
            && let Some(duration) = player.duration()
        {
            player.seek((player.position() + by).clamp(0., (duration - 0.1).max(0.)));
        }
    }

    fn order(&self, cx: &mut Context<Self>) -> Vec<String> {
        let visible = self.model.update(cx, |m, _| m.controller.visible());
        let order: Vec<String> = visible.iter().map(|i| i.id.clone()).collect();
        match &self.item {
            Some(item) if !order.contains(&item.id) => vec![item.id.clone()],
            _ => order,
        }
    }

    /// The picture's size as shown (turned a quarter, its sides swap).
    fn shown_size(&self) -> (f64, f64) {
        if self.rotation % 180 != 0 { (self.size.1, self.size.0) } else { self.size }
    }

    fn stage_size(&self) -> (f64, f64) {
        (f64::from(self.stage.size.width).max(1.), f64::from(self.stage.size.height).max(1.))
    }

    fn go(&mut self, next: View, instant: bool, cx: &mut Context<Self>) {
        let Some(item) = &self.item else { return };
        let (w, h) = self.shown_size();
        let (sw, sh) = self.stage_size();
        self.target = session().lock().unwrap().go(&self.preferences, &item.id, next, w, h, sw, sh);
        if instant || crate::motion::reduce_motion() {
            self.current = self.target;
        }
        cx.notify();
    }

    fn zoom_at(&mut self, zoom: f64, at: (f64, f64), cx: &mut Context<Self>) {
        let next = library::viewer::zoom_at(self.target, zoom, at.0, at.1);
        self.go(next, false, cx);
    }

    fn set_mode(&mut self, mode: FitMode, cx: &mut Context<Self>) {
        let Some(item) = &self.item else { return };
        session().lock().unwrap().last_mode = mode;
        let (w, h) = self.shown_size();
        let (sw, sh) = self.stage_size();
        let next = library::viewer::smart_view(&item.name, w, h, sw, sh, mode);
        self.go(next, false, cx);
    }

    fn step(&mut self, by: i64, cx: &mut Context<Self>) {
        let Some(item) = self.item.clone() else { return };
        let order = self.order(cx);
        match library::viewer::step(&order, &item.id, by) {
            Ok(next) => {
                let next = next.to_owned();
                self.model.update(cx, |m, cx| {
                    m.act(cx, |c| {
                        c.set_view(ViewPatch {
                            viewer: Some(Some(next.clone())),
                            selection: Some(vec![next.clone()]),
                            anchor: Some(Some(next)),
                            ..Default::default()
                        })
                    })
                });
            }
            Err(notice) => self.model.update(cx, |m, cx| m.toast(notice, cx)),
        }
    }

    fn jump(&mut self, last: bool, cx: &mut Context<Self>) {
        let order = self.order(cx);
        let target = if last { order.last() } else { order.first() };
        if let Some(next) = target.cloned() {
            self.model.update(cx, |m, cx| {
                m.act(cx, |c| {
                    c.set_view(ViewPatch {
                        viewer: Some(Some(next.clone())),
                        selection: Some(vec![next.clone()]),
                        anchor: Some(Some(next)),
                        ..Default::default()
                    })
                })
            });
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| m.act(cx, |c| c.set_view(ViewPatch { viewer: Some(None), ..Default::default() })));
    }

    fn save_preferences(&mut self, patch: impl FnOnce(&mut ViewerPreferences), cx: &mut Context<Self>) {
        patch(&mut self.preferences);
        if let (Some(file), Ok(text)) = (preferences_file(), serde_json::to_string(&self.preferences)) {
            let _ = std::fs::write(file, text);
        }
        cx.notify();
    }

    fn toggle_slideshow(&mut self, cx: &mut Context<Self>) {
        self.playing = !self.playing;
        self._slideshow = self.playing.then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(4000)).await;
                    if this.update(cx, |this, cx| this.step(1, cx)).is_err() {
                        break;
                    }
                }
            })
        });
        cx.notify();
    }

    /// Back to 1× (`audio::NormalPlayback`).
    fn normal_speed(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        if let Some(player) = self.player.as_mut() {
            player.set_speed(1.);
            self.model.update(cx, |m, cx| m.toast(crate::audio::speed_said(1.), cx));
            cx.notify();
        }
        #[cfg(not(target_os = "macos"))]
        let _ = cx;
    }

    pub fn run(&mut self, command: ViewerCommand, cx: &mut Context<Self>) {
        match command {
            ViewerCommand::Close => self.close(cx),
            ViewerCommand::ToggleGray => {
                self.gray = !self.gray;
                cx.notify();
            }
            ViewerCommand::ToggleNavigator => self.save_preferences(|p| p.navigator = !p.navigator, cx),
            ViewerCommand::Step(by) => self.step(by, cx),
            ViewerCommand::First => self.jump(false, cx),
            ViewerCommand::Last => self.jump(true, cx),
            ViewerCommand::Pan(dy) => {
                let next = View { y: self.target.y + dy, ..self.target };
                self.go(next, false, cx);
            }
            ViewerCommand::Ladder { up } => {
                if let Some(zoom) = library::viewer::ladder_step(self.target.zoom, up) {
                    self.zoom_at(zoom, (0., 0.), cx);
                }
            }
            ViewerCommand::ActualSize => {
                session().lock().unwrap().last_mode = FitMode::Smart;
                self.zoom_at(1., (0., 0.), cx);
            }
            ViewerCommand::Fit => self.set_mode(FitMode::Smart, cx),
            ViewerCommand::ToggleFitWindow => {
                let mode = if session().lock().unwrap().last_mode == FitMode::Window { FitMode::Smart } else { FitMode::Window };
                self.set_mode(mode, cx);
            }
            ViewerCommand::Rotate => {
                self.rotation = (self.rotation + 90) % 360;
                self.fitted = false;
                cx.notify();
            }
            ViewerCommand::Flip => {
                self.flipped = !self.flipped;
                cx.notify();
            }
            ViewerCommand::Rate(rating) => {
                if let Some(item) = &self.item {
                    let id = item.id.clone();
                    self.model.update(cx, |m, cx| m.act(cx, |c| c.rate(&[id], rating)));
                }
            }
            #[cfg(target_os = "macos")]
            ViewerCommand::PlayPause
            | ViewerCommand::Mute
            | ViewerCommand::Frame(_)
            | ViewerCommand::Speed { .. }
            | ViewerCommand::Volume(_)
            | ViewerCommand::Seek { .. } => {
                let Some(player) = self.player.as_mut() else { return };
                match command {
                    ViewerCommand::PlayPause => player.toggle(),
                    ViewerCommand::Mute => player.set_muted(!player.muted()),
                    ViewerCommand::Frame(frames) => {
                        player.pause();
                        self.seek_by(frames / 30.);
                    }
                    ViewerCommand::Speed { up } => {
                        let speed = library::viewer::next_speed(player.speed() as f64, up);
                        player.set_speed(speed as f32);
                        self.model.update(cx, |m, cx| m.toast(format!("Speed {speed}×"), cx));
                    }
                    ViewerCommand::Volume(by) => player.set_volume(((player.volume() as f64 + by) * 100.).round() as f32 / 100.),
                    ViewerCommand::Seek { forward } => {
                        let step = player.duration().map_or(0., |d| library::viewer::seek_step(d, 100.)).max(1.);
                        self.seek_by(if forward { step } else { -step });
                    }
                    _ => {}
                }
                cx.notify();
            }
            #[cfg(not(target_os = "macos"))]
            ViewerCommand::PlayPause
            | ViewerCommand::Mute
            | ViewerCommand::Frame(_)
            | ViewerCommand::Speed { .. }
            | ViewerCommand::Volume(_)
            | ViewerCommand::Seek { .. } => {}
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(item) = &self.item else { return false };
        let stroke = &event.keystroke;
        let m = &stroke.modifiers;
        let key = library::grid::Key {
            key: super::grid::dom_key(stroke),
            code: crate::artboard::canvas::key_code(&stroke.key).unwrap_or_default(),
            r#mod: m.platform || m.control,
            shift: m.shift,
            alt: m.alt,
        };
        let readonly = self.model.read(cx).controller.readonly;
        let Some(command) = library::viewer::viewer_key(&key, file_kind(&item.ext), readonly) else { return false };
        self.run(command, cx);
        true
    }

    fn wheel(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let Some(item) = &self.item else { return };
        let kind = file_kind(&item.ext);
        if matches!(kind, FileKind::Video | FileKind::Audio) {
            // Eagle: horizontal (or ⇧/⌥) scrolling seeks; vertical seeks, or changes the volume by setting.
            #[cfg(target_os = "macos")]
            {
                let (dx, dy) = match event.delta {
                    ScrollDelta::Pixels(d) => (-f64::from(d.x), -f64::from(d.y)),
                    ScrollDelta::Lines(d) => (-d.x as f64 * 40., -d.y as f64 * 40.),
                };
                let vertical = dy.abs() > dx.abs() && !event.modifiers.shift && !event.modifiers.alt;
                let duration = self.player.as_ref().and_then(|p| p.duration()).unwrap_or(0.);
                if !vertical || self.preferences.video_scroll == library::viewer::VideoScroll::Progress {
                    let delta = if vertical || dx == 0. { dy } else { dx };
                    let step = library::viewer::seek_step(duration, delta);
                    self.seek_by(if delta > 0. { step } else { -step });
                } else if dy.abs() > 7. {
                    self.run(ViewerCommand::Volume(if dy < 0. { 0.05 } else { -0.05 }), cx);
                }
                cx.notify();
            }
            return;
        }
        if kind != FileKind::Image {
            return;
        }
        let at = self.from_centre(event.position);
        let (dx, dy, lines) = match event.delta {
            ScrollDelta::Pixels(d) => (-f64::from(d.x), -f64::from(d.y), false),
            ScrollDelta::Lines(d) => (-d.x as f64, -d.y as f64, true),
        };
        let modifier = event.modifiers.platform || event.modifiers.control || event.modifiers.alt;
        if !modifier && self.preferences.scroll == ScrollAction::Pan {
            let next = library::viewer::wheel_pan(self.target, dx, dy);
            self.go(next, false, cx);
            return;
        }
        if !modifier && self.preferences.scroll == ScrollAction::Paging {
            self.step(if dy > 0. || (dy == 0. && dx > 0.) { 1 } else { -1 }, cx);
            return;
        }
        let legacy = library::viewer::legacy_delta(dy, lines);
        let (w, h) = self.shown_size();
        let (sw, sh) = self.stage_size();
        let fit = library::viewer::fit_zoom(w, h, sw, sh);
        if let Some(zoom) = library::viewer::wheel_zoom(self.target.zoom, fit, WheelInput::Scroll { legacy }) {
            self.zoom_at(zoom, at, cx);
        }
    }

    fn pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        let at = self.from_centre(event.position);
        let (w, h) = self.shown_size();
        let (sw, sh) = self.stage_size();
        let fit = library::viewer::fit_zoom(w, h, sw, sh);
        if let Some(zoom) = library::viewer::wheel_zoom(self.target.zoom, fit, WheelInput::Pinch { delta_y: -100. * event.delta as f64 }) {
            let next = library::viewer::zoom_at(self.target, zoom, at.0, at.1);
            self.go(next, true, cx);
        }
    }

    /// A window point relative to the stage's centre.
    fn from_centre(&self, at: Point<Pixels>) -> (f64, f64) {
        (
            f64::from(at.x - self.stage.origin.x) - f64::from(self.stage.size.width) / 2.,
            f64::from(at.y - self.stage.origin.y) - f64::from(self.stage.size.height) / 2.,
        )
    }
}

impl Focusable for LibraryViewer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for LibraryViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = *::ui::colors(cx);
        let Some(item) = self.item.clone() else { return div().into_any_element() };
        let order = self.order(cx);
        let index = order.iter().position(|id| *id == item.id).unwrap_or(0);
        let kind = file_kind(&item.ext);
        let zoom = (self.current.zoom * 100.).round();
        let navigator = self.preferences.navigator;
        // `.library-viewer-bar button.icon-button`: 28 px, #ddd.
        let button = |id: &'static str, icon: &'static str, tip: &str| ::ui::Button::new(id).icon(icon).quiet().tooltip(tip.to_owned());
        let this = cx.entity();
        let zoom_menu = {
            let this = this.clone();
            div()
                .id("library-viewer-zoom")
                .min_w(px(52.))
                .h(px(28.))
                .px(px(6.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(colors.muted_foreground)
                .child(format!("{zoom}%"))
                .child(::ui::Button::new("library-viewer-zoom-menu").icon("chevron-down").quiet().xsmall().dropdown_menu(
                    move |menu, _, _| {
                        let mut menu = menu;
                        for preset in PRESETS {
                            let this = this.clone();
                            menu = menu.item(
                                PopupMenuItem::new(format!("{}%", (preset * 100.).round()))
                                    .on_click(move |_, _, cx| this.update(cx, |v, cx| v.zoom_at(preset, (0., 0.), cx))),
                            );
                        }
                        let (a, b, c) = (this.clone(), this.clone(), this.clone());
                        menu.separator()
                            .item(
                                PopupMenuItem::new("Actual size  ⌘0")
                                    .on_click(move |_, _, cx| a.update(cx, |v, cx| v.run(ViewerCommand::ActualSize, cx))),
                            )
                            .item(
                                PopupMenuItem::new("Zoom to fit  ⌘9")
                                    .on_click(move |_, _, cx| b.update(cx, |v, cx| v.run(ViewerCommand::Fit, cx))),
                            )
                            .item(
                                PopupMenuItem::new("Fit to window (enlarge small images)  `")
                                    .checked(session().lock().unwrap().last_mode == FitMode::Window)
                                    .on_click(move |_, _, cx| c.update(cx, |v, cx| v.run(ViewerCommand::ToggleFitWindow, cx))),
                            )
                    },
                ))
        };
        let settings = {
            let this = this.clone();
            let p = self.preferences.clone();
            let gray = self.gray;
            button("library-viewer-settings", "settings-2", "Viewer settings").dropdown_menu(move |menu, _, _| {
                let set = |label: &'static str, checked: bool, change: fn(&mut ViewerPreferences)| {
                    let this = this.clone();
                    PopupMenuItem::new(label)
                        .checked(checked)
                        .on_click(move |_, _, cx| this.update(cx, |v, cx| v.save_preferences(change, cx)))
                };
                let g = this.clone();
                menu.label("Scroll wheel on images")
                    .item(set("Zoom", p.scroll == ScrollAction::Zoom, |p| p.scroll = ScrollAction::Zoom))
                    .item(set("Pan", p.scroll == ScrollAction::Pan, |p| p.scroll = ScrollAction::Pan))
                    .item(set("Previous and next", p.scroll == ScrollAction::Paging, |p| p.scroll = ScrollAction::Paging))
                    .separator()
                    .item(set("Remember each item’s zoom", p.remember_zoom, |p| p.remember_zoom = !p.remember_zoom))
                    .item(
                        PopupMenuItem::new("Grayscale")
                            .checked(gray)
                            .on_click(move |_, _, cx| g.update(cx, |v, cx| v.run(ViewerCommand::ToggleGray, cx))),
                    )
            })
        };
        let image = kind == FileKind::Image;
        // `.library-viewer-bar`: wraps, on a 45% black band.
        let bar =
            h_flex()
                .flex_wrap()
                .gap_x(px(6.))
                .gap_y(px(4.))
                .px(px(10.))
                .py(px(6.))
                .bg(gpui_kit::rgba(0x00000073))
                .text_size(px(12.))
                .child(button("library-viewer-close", "x", "Back to grid (Esc)").on_click(cx.listener(|v, _, _, cx| v.close(cx))))
                .child(
                    button("library-viewer-previous", "chevron-left", "Previous (←)")
                        .disabled(index == 0)
                        .on_click(cx.listener(|v, _, _, cx| v.step(-1, cx))),
                )
                .child(div().min_w(px(56.)).flex().justify_center().text_color(::ui::colors(cx).media().muted_foreground).child(format!(
                    "{} / {}",
                    index + 1,
                    order.len()
                )))
                .child(
                    button("library-viewer-next", "chevron-right", "Next (→)")
                        .disabled(index + 1 >= order.len())
                        .on_click(cx.listener(|v, _, _, cx| v.step(1, cx))),
                )
                .child(
                    div()
                        .ml(px(6.))
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(13.))
                        .font_weight(FontWeight::BOLD)
                        .child(item.name.clone()),
                )
                .children(item.w.zip(item.h).map(|(w, h)| {
                    div().whitespace_nowrap().text_color(::ui::colors(cx).media().muted_foreground).child(format!("{w} × {h}"))
                }))
                .child(div().flex_1())
                .when(image, |d| {
                    d.child(
                        button("library-viewer-rotate", "rotate-cw", "Rotate (⇧R)")
                            .on_click(cx.listener(|v, _, _, cx| v.run(ViewerCommand::Rotate, cx))),
                    )
                    .child(
                        button("library-viewer-flip", "flip-horizontal-2", "Flip (⇧F)")
                            .on_click(cx.listener(|v, _, _, cx| v.run(ViewerCommand::Flip, cx))),
                    )
                    .child(
                        button("library-viewer-zoom-out", "zoom-out", "Zoom out (−)")
                            .on_click(cx.listener(|v, _, _, cx| v.run(ViewerCommand::Ladder { up: false }, cx))),
                    )
                    .child(zoom_menu)
                    .child(
                        button("library-viewer-zoom-in", "zoom-in", "Zoom in (+)")
                            .on_click(cx.listener(|v, _, _, cx| v.run(ViewerCommand::Ladder { up: true }, cx))),
                    )
                    .child(
                        button("library-viewer-navigator", "map", "Navigator (⌥⌘8)")
                            .selected(navigator)
                            .on_click(cx.listener(|v, _, _, cx| v.run(ViewerCommand::ToggleNavigator, cx))),
                    )
                })
                .child(
                    button(
                        "library-viewer-slideshow",
                        if self.playing { "pause" } else { "play" },
                        if self.playing { "Stop slideshow" } else { "Slideshow" },
                    )
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_slideshow(cx))),
                )
                .child(settings);
        let media = self.media_stage(&item, &colors, window, cx);
        let stage: AnyElement = if image {
            Stage { viewer: this.downgrade() }.into_any_element()
        } else if let Some(media) = media {
            media
        } else {
            let view = self.view.clone();
            let path = item_path(&item.src);
            let absolute = self.model.read(cx).absolute(&item.src);
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(16.))
                .child(div().w(px(320.)).child(super::inspector::preview(absolute, path.clone(), 320., self.owner)))
                .child(
                    // `.library-file button`: dark text on a light button.
                    ::ui::Button::new("library-viewer-open")
                        .label(format!("Open {}", item.ext.to_uppercase()))
                        .icon("external-link")
                        .primary()
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |v, cx| v.follow(&path, cx));
                        }),
                )
                .into_any_element()
        };
        let viewer = div()
            .id("library-viewer")
            .key_context("LibraryViewer")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            // `.library-viewer`: #0d0d10, #eee.
            .bg(gpui_kit::rgb(0x0d0d10))
            .text_color(gpui_kit::rgb(0xeeeeee))
            .on_key_down(cx.listener(|v, event: &KeyDownEvent, _, cx| {
                if v.key_down(event, cx) {
                    cx.stop_propagation();
                }
            }))
            // The app's speed keys (⌃. ⌃, ⌃/, media mode's h l =), beside
            // the viewer's own `<` `>`.
            .on_action(cx.listener(|v, _: &crate::audio::FasterPlayback, _, cx| v.run(ViewerCommand::Speed { up: true }, cx)))
            .on_action(cx.listener(|v, _: &crate::audio::SlowerPlayback, _, cx| v.run(ViewerCommand::Speed { up: false }, cx)))
            .on_action(cx.listener(|v, _: &crate::audio::NormalPlayback, _, cx| v.normal_speed(cx)))
            .child(bar)
            .child(div().flex_1().min_h_0().relative().child(stage));
        // Its controls are drawn for the dark stage, in every theme.
        ::ui::themed(::ui::colors(cx).media(), viewer).into_any_element()
    }
}

impl LibraryViewer {
    /// Video (its frames as a surface, at most 96% of the stage) or audio (its
    /// system preview), with the media controls under it.
    #[cfg(target_os = "macos")]
    fn media_stage(
        &mut self,
        item: &LibraryItem,
        colors: &::ui::Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let kind = file_kind(&item.ext);
        if !matches!(kind, FileKind::Video | FileKind::Audio) {
            return None;
        }
        if self.tick_media(cx) {
            window.request_animation_frame();
        }
        let player = self.player.as_mut()?;
        let picture: AnyElement = if kind == FileKind::Video {
            match player.frame() {
                Some(frame) => {
                    self.shown_frame = true;
                    surface(frame).object_fit(ObjectFit::Contain).size_full().into_any_element()
                }
                None => div().into_any_element(),
            }
        } else {
            let absolute = self.model.read(cx).absolute(&item.src);
            div().w(px(320.)).child(super::inspector::preview(absolute, item_path(&item.src), 320., self.owner)).into_any_element()
        };
        let (position, duration, playing, muted) = (player.position(), player.duration().unwrap_or(0.), player.playing(), player.muted());
        let fraction = if duration > 0. { (position / duration).clamp(0., 1.) } else { 0. };
        let bar = self.seek_bar.clone();
        let track = div()
            .id("library-media-seek")
            .flex_1()
            .h(px(16.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(colors.foreground.opacity(0.18))
                    .child(div().absolute().left_0().top_0().h_full().w(relative(fraction as f32)).rounded(px(2.)).bg(colors.accent))
                    .child(canvas(move |bounds, _, _| bar.set(bounds), |_, _, _, _| {}).absolute().inset_0()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, event: &MouseDownEvent, _, cx| {
                    let bounds = v.seek_bar.get();
                    if bounds.size.width > px(0.)
                        && let Some(player) = &v.player
                        && let Some(duration) = player.duration()
                    {
                        let at = f64::from((event.position.x - bounds.origin.x) / bounds.size.width).clamp(0., 1.);
                        player.seek(at * duration);
                        cx.notify();
                    }
                }),
            );
        let button =
            |id: &'static str, icon: &'static str, tip: &'static str| ::ui::Button::new(id).icon(icon).quiet().tooltip(tip.to_owned());
        let video = kind == FileKind::Video;
        let controls = h_flex()
            .id("library-media-controls")
            .when(video, |d| d.w(relative(0.96)).max_w(px(960.)))
            .when(!video, |d| d.w(px(320.)))
            .gap(px(8.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(8.))
            .bg(colors.surface)
            .border_1()
            .border_color(colors.border)
            .child(
                button(
                    "library-media-play",
                    if playing { "pause" } else { "play" },
                    if playing { "Pause (Space)" } else { "Play (Space)" },
                )
                .on_click(cx.listener(|v, _, _, cx| v.run(ViewerCommand::PlayPause, cx))),
            )
            .child(div().text_size(px(12.)).text_color(colors.muted_foreground).whitespace_nowrap().child(format!(
                "{} / {}",
                super::player::clock(position),
                super::player::clock(duration)
            )))
            .child(track)
            .child(
                button("library-media-mute", if muted { "volume-x" } else { "volume-2" }, if muted { "Unmute (M)" } else { "Mute (M)" })
                    .on_click(cx.listener(|v, _, _, cx| v.run(ViewerCommand::Mute, cx))),
            );
        // `.library-audio`: the preview with the controls under it; video fills the stage.
        let stage = v_flex().size_full().items_center().justify_center().p(px(10.));
        Some(if video {
            stage
                .gap(px(10.))
                .child(div().flex_1().min_h_0().w(relative(0.96)).flex().items_center().justify_center().child(picture))
                .child(controls)
                .into_any_element()
        } else {
            stage.gap(px(16.)).child(picture).child(controls).into_any_element()
        })
    }

    #[cfg(not(target_os = "macos"))]
    fn media_stage(&mut self, _: &LibraryItem, _: &::ui::Colors, _: &mut Window, _: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
}

/// The picture at the view's zoom and offset, the navigator over it.
struct Stage {
    viewer: WeakEntity<LibraryViewer>,
}

impl IntoElement for Stage {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Stage {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let viewer = self.viewer.upgrade()?;
        viewer.update(cx, |v, cx| {
            let resized = v.stage.size != bounds.size;
            v.stage = bounds;
            let Some(item) = v.item.clone() else { return };
            if !v.fitted && bounds.size.width > px(2.) {
                v.fitted = true;
                let (w, h) = v.shown_size();
                let (sw, sh) = v.stage_size();
                let view = session().lock().unwrap().opening_view(&v.preferences, &item.id, &item.name, w, h, sw, sh);
                v.target = view;
                v.current = view;
            } else if resized {
                let target = v.target;
                v.go(target, true, cx);
            }
            if v.current != v.target {
                let (next, _) = library::viewer::ease(v.current, v.target);
                v.current = next;
                window.request_animation_frame();
            }
        });
        Some(window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(hitbox) = hitbox.take() else { return };
        let Some(viewer) = self.viewer.upgrade() else { return };
        GpuTextures::global(cx).collect(window);
        let (item, view, size, rotation, flipped, gray, navigator, owner, path, larger) = {
            let v = viewer.read(cx);
            let Some(item) = v.item.clone() else { return };
            let (w, h) = v.shown_size();
            let (sw, sh) = v.stage_size();
            (
                item.clone(),
                v.current,
                v.size,
                v.rotation,
                v.flipped,
                v.gray,
                v.preferences.navigator,
                v.owner,
                v.model.read(cx).absolute(&item.src),
                library::viewer::larger(v.current, w, h, sw, sh),
            )
        };
        let colors = *::ui::colors(cx);
        window.paint_quad(fill(bounds, colors.document));
        // Image pixels to window points: centre, then offset, turn, mirror and scale.
        let (cx0, cy0) =
            (f64::from(bounds.origin.x + bounds.size.width / 2.) + view.x, f64::from(bounds.origin.y + bounds.size.height / 2.) + view.y);
        let angle = (rotation as f64).to_radians();
        let (sin, cos) = angle.sin_cos();
        let flip = if flipped { -1. } else { 1. };
        let z = view.zoom;
        // p ↦ R·(F·(p − natural/2))·z + centre.
        let (a, b, c, d) = (cos * flip * z, sin * flip * z, -sin * z, cos * z);
        let (hx, hy) = (size.0 / 2., size.1 / 2.);
        let affine = Affine([a, b, c, d, cx0 - (a * hx + c * hy), cy0 - (b * hx + d * hy)]);
        let lod = z * window.scale_factor() as f64;
        let more = window.with_content_mask(Some(ContentMask { bounds }), |window| match mips().get(&path, lod, false) {
            Lookup::Ready { level, exact, .. } => {
                let placement = Placement {
                    natural: size,
                    crop: [0., 0., size.0, size.1],
                    to_window: affine,
                    opacity: 1.,
                    grayscale: gray,
                    nearest: z >= 2.,
                };
                if !level_resident(&level, cx)
                    && let Some(under) = mips().ready_levels(&path).into_iter().find(|l| l.level != level.level && level_resident(l, cx))
                {
                    paint_level(&under, &placement, bounds, owner, window, cx);
                }
                !paint_level(&level, &placement, bounds, owner, window, cx) || !exact
            }
            Lookup::Loading => true,
            Lookup::Missing => false,
        });
        mips().tick();
        if more {
            window.request_animation_frame();
        }
        // The navigator: the picture small, the visible part outlined; drag it to pan.
        let nav_bounds = (navigator && larger).then(|| {
            let (w, h) = if rotation % 180 != 0 { (size.1, size.0) } else { size };
            let ((mw, mh), (rx, ry, rw, rh)) =
                library::viewer::navigator(view, w, h, f64::from(bounds.size.width), f64::from(bounds.size.height));
            let origin = point(
                bounds.origin.x + bounds.size.width - px(mw as f32 + 16.),
                bounds.origin.y + bounds.size.height - px(mh as f32 + 16.),
            );
            let frame = Bounds { origin, size: gpui_kit::size(px(mw as f32), px(mh as f32)) };
            window.paint_quad(quad(
                Bounds {
                    origin: point(origin.x - px(4.), origin.y - px(4.)),
                    size: gpui_kit::size(frame.size.width + px(8.), frame.size.height + px(8.)),
                },
                px(8.),
                colors.surface,
                px(1.),
                colors.border,
                BorderStyle::Solid,
            ));
            if let Lookup::Ready { level, .. } = mips().get(&path, 160. / size.0.max(size.1), false) {
                let scale = mw / w;
                let (a, b, c, d) = (cos * flip * scale, sin * flip * scale, -sin * scale, cos * scale);
                let (ncx, ncy) = (f64::from(origin.x) + mw / 2., f64::from(origin.y) + mh / 2.);
                let small = Affine([a, b, c, d, ncx - (a * hx + c * hy), ncy - (b * hx + d * hy)]);
                paint_level(
                    &level,
                    &Placement {
                        natural: size,
                        crop: [0., 0., size.0, size.1],
                        to_window: small,
                        opacity: 1.,
                        grayscale: gray,
                        nearest: false,
                    },
                    frame,
                    owner,
                    window,
                    cx,
                );
            }
            let shown = Bounds {
                origin: point(origin.x + px(rx as f32), origin.y + px(ry as f32)),
                size: gpui_kit::size(px(rw as f32), px(rh as f32)),
            };
            window.paint_quad(quad(shown, px(0.), transparent_black(), px(1.5), colors.accent, BorderStyle::Solid));
            (frame, w, h)
        });
        let _ = item;
        window.on_mouse_event({
            let (viewer, hitbox) = (viewer.clone(), hitbox.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) || event.button != MouseButton::Left {
                    return;
                }
                viewer.update(cx, |v, cx| {
                    window.focus(&v.focus.clone(), cx);
                    if let Some((frame, w, h)) = nav_bounds
                        && frame.contains(&event.position)
                    {
                        let fx = f64::from((event.position.x - frame.origin.x) / frame.size.width);
                        let fy = f64::from((event.position.y - frame.origin.y) / frame.size.height);
                        let (x, y) = library::viewer::navigator_pan(fx, fy, w, h, v.target.zoom);
                        let next = View { x, y, ..v.target };
                        v.go(next, true, cx);
                        v.drag = Some((event.position, View { zoom: -1., ..v.target }));
                        return;
                    }
                    if event.click_count == 2 {
                        // On the picture: 100% and back to fit; elsewhere: back to the grid.
                        let (w, h) = v.shown_size();
                        let (sw, sh) = v.stage_size();
                        let at = v.from_centre(event.position);
                        let half = (w * v.current.zoom / 2., h * v.current.zoom / 2.);
                        let on_picture = (at.0 - v.current.x).abs() <= half.0 && (at.1 - v.current.y).abs() <= half.1;
                        let _ = (sw, sh);
                        if !on_picture {
                            v.close(cx);
                        } else if (v.target.zoom - 1.).abs() < 0.01 {
                            let mode = session().lock().unwrap().last_mode;
                            v.set_mode(mode, cx);
                        } else {
                            v.zoom_at(1., at, cx);
                        }
                        return;
                    }
                    v.drag = Some((event.position, v.target));
                });
            }
        });
        window.on_mouse_event({
            let viewer = viewer.clone();
            move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || event.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                viewer.update(cx, |v, cx| {
                    let Some((start, from)) = v.drag else { return };
                    if from.zoom < 0. {
                        // Dragging in the navigator.
                        if let Some((frame, w, h)) = nav_bounds {
                            let fx = f64::from((event.position.x - frame.origin.x) / frame.size.width);
                            let fy = f64::from((event.position.y - frame.origin.y) / frame.size.height);
                            let (x, y) = library::viewer::navigator_pan(fx, fy, w, h, v.target.zoom);
                            let next = View { x, y, ..v.target };
                            v.go(next, true, cx);
                        }
                        return;
                    }
                    let next = View {
                        x: from.x + f64::from(event.position.x - start.x),
                        y: from.y + f64::from(event.position.y - start.y),
                        ..from
                    };
                    v.go(next, true, cx);
                });
            }
        });
        window.on_mouse_event({
            let viewer = viewer.clone();
            move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    viewer.update(cx, |v, _| v.drag = None);
                }
            }
        });
        window.on_mouse_event({
            let (viewer, hitbox) = (viewer.clone(), hitbox.clone());
            move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    viewer.update(cx, |v, cx| v.wheel(event, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let (viewer, hitbox) = (viewer.clone(), hitbox.clone());
            move |event: &PinchEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && (hitbox.is_hovered(window) || hitbox.bounds.contains(&event.position)) {
                    viewer.update(cx, |v, cx| v.pinch(event, cx));
                    cx.stop_propagation();
                }
            }
        });
    }
}
