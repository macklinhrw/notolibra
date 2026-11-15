//! The reader's header, drawn by the note editor above the article
//! (`.feeds-reader-page`'s source line, title and `<audio>`): the feed,
//! author and date in the interface font, the title in the note font at
//! 1.7em linking to the original, and a podcast episode's player.
//!
//! **The player** stands in for Chromium's `<audio controls preload="none">`:
//! nothing loads until Play, then the platform's player
//! (`editor::platform::Player`, AVFoundation) streams the enclosure; it
//! stops when another article opens. Play/Pause, the time, and the track,
//! which seeks on a click.

use super::FeedsEvent;
use crate::editor::platform::Player;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::Duration;

pub struct ReaderHeader {
    pub source: String,
    pub title: String,
    pub link: Option<String>,
    /// The episode's address.
    pub audio: Option<String>,
    player: Option<Player>,
    duration: Option<f64>,
    ticking: Option<Task<()>>,
    track: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
}

impl EventEmitter<FeedsEvent> for ReaderHeader {}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.).floor() as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

impl ReaderHeader {
    pub fn new() -> ReaderHeader {
        ReaderHeader {
            source: String::new(),
            title: String::new(),
            link: None,
            audio: None,
            player: None,
            duration: None,
            ticking: None,
            track: Default::default(),
        }
    }

    /// Shows another article; any playing episode stops.
    pub fn show(&mut self, source: String, title: String, link: Option<String>, audio: Option<String>, cx: &mut Context<Self>) {
        if self.audio != audio {
            if let Some(player) = self.player.take() {
                player.pause();
            }
            self.duration = None;
            self.ticking = None;
        }
        self.source = source;
        self.title = title;
        self.link = link;
        self.audio = audio;
        cx.notify();
    }

    /// Whether the episode is playing, for verification runs (which never press Play).
    pub fn playing(&self) -> bool {
        self.player.as_ref().is_some_and(Player::playing)
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        let Some(url) = self.audio.clone() else { return };
        if self.player.is_none() {
            crate::audio::register(cx, Self::audio_sources, Self::control_audio, Self::apply_audio);
            self.player = Player::new(&url, false);
            // At its pane's and the master's volume.
            crate::audio::reapply(cx.entity_id(), cx);
            let probe =
                cx.background_executor().spawn(async move { crate::editor::platform::probe_media(&url, false).ok().map(|p| p.duration) });
            cx.spawn(async move |this, cx| {
                let duration = probe.await;
                let _ = this.update(cx, |this, cx| {
                    this.duration = duration.filter(|d| d.is_finite() && *d > 0.);
                    cx.notify();
                });
            })
            .detach();
        }
        let Some(player) = &self.player else { return };
        if player.playing() {
            player.pause();
            self.ticking = None;
        } else {
            player.play();
            // The time, four times a second while it plays.
            self.ticking = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(250)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
        cx.notify();
    }

    /// The episode, once started (the ribbon's Audio panel).
    fn audio_sources(&self, _: &App) -> Vec<crate::audio::Source> {
        let Some(player) = &self.player else { return Vec::new() };
        let mut source = crate::audio::Source::new("episode", crate::audio::Kind::Podcast, self.title.clone(), self.source.clone());
        source.playing = player.playing();
        source.muted = player.muted();
        vec![source]
    }

    fn control_audio(&mut self, _: &str, control: crate::audio::Control, cx: &mut Context<Self>) {
        let Some(player) = &self.player else { return };
        match control {
            crate::audio::Control::Mute(on) => player.set_muted(on),
            crate::audio::Control::Play if !player.playing() => self.toggle(cx),
            crate::audio::Control::Pause if player.playing() => self.toggle(cx),
            _ => {}
        }
        cx.notify();
    }

    /// The volume and mutes the audio model works out (`crate::audio`).
    fn apply_audio(&mut self, mix: &crate::audio::Mix, cx: &mut Context<Self>) {
        if let Some(player) = &self.player {
            player.set_output(mix.output("episode"));
        }
        cx.notify();
    }

    fn seek(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let (Some(player), Some(duration)) = (&self.player, self.duration) else { return };
        let bounds = self.track.get();
        if bounds.size.width <= px(0.) {
            return;
        }
        let fraction = ((x - bounds.left()) / bounds.size.width).clamp(0., 1.);
        player.seek(duration * fraction as f64);
        cx.notify();
    }
}

impl Default for ReaderHeader {
    fn default() -> Self {
        ReaderHeader::new()
    }
}

impl Render for ReaderHeader {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let settings = crate::appearance::settings(cx);
        let note_size = settings.font_size;
        let family = crate::editor::theme::Theme::current(cx).body_family.clone();
        let colors = ::ui::colors(cx);
        let title_color = colors.document_foreground;
        let link = self.link.clone();
        let title = div()
            .id("feeds-reader-title")
            .mb(px(20.))
            .font_family(family)
            .text_size(px(note_size * 1.7))
            .line_height(relative(1.2))
            .font_weight(FontWeight::BOLD)
            .text_color(title_color)
            .child(self.title.clone())
            .when_some(link, |d, link| {
                d.cursor_pointer()
                    .hover(|s| s.underline())
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(FeedsEvent::OpenUrl(link.clone()))))
            });
        let player = self.audio.as_ref().map(|_| {
            let playing = self.playing();
            let time = self.player.as_ref().map_or(0., Player::time);
            let fraction = self.duration.map_or(0., |d| (time / d).clamp(0., 1.)) as f32;
            let label = match self.duration {
                Some(d) => format!("{} / {}", clock(time), clock(d)),
                None => clock(time),
            };
            let track = self.track.clone();
            div()
                .id("feeds-audio")
                .mb(px(20.))
                .h(px(40.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(20.))
                .bg(pal.hover)
                .font_family(::ui::FONT)
                .text_size(px(12.))
                .text_color(pal.foreground)
                .child(
                    div()
                        .id("feeds-audio-play")
                        .size(px(26.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.tool_hover))
                        .child(::ui::Icon::new(if playing { "pause" } else { "play" }).size_px(px(15.)).color(pal.foreground))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle(cx))),
                )
                .child(div().flex_none().font_features(::ui::tabular()).child(label))
                .child(
                    div()
                        .id("feeds-audio-track")
                        .relative()
                        .flex_1()
                        .h(px(4.))
                        .rounded(px(2.))
                        .bg(pal.foreground.opacity(0.25))
                        .cursor_pointer()
                        .child(::ui::measure(track))
                        .child(div().absolute().top_0().left_0().h_full().rounded(px(2.)).bg(pal.foreground).w(relative(fraction)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| this.seek(event.position.x, cx)),
                        ),
                )
        });
        div()
            .flex()
            .flex_col()
            .pb(px(4.))
            .child(div().mb(px(8.)).font_family(::ui::FONT).text_size(px(13.)).text_color(pal.muted_foreground).child(self.source.clone()))
            .child(title)
            .children(player)
    }
}
