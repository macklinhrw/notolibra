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
use crate::organize::ui::{Pal, UI_FONT};
use crate::icons;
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
        ReaderHeader { source: String::new(), title: String::new(), link: None, audio: None, player: None, duration: None, ticking: None, track: Default::default() }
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
            self.player = Player::new(&url, false);
            let probe = cx.background_executor().spawn(async move { crate::editor::platform::probe_media(&url, false).ok().map(|p| p.duration) });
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
        let pal = Pal::new(cx);
        let settings = crate::appearance::settings(cx);
        let note_size = settings.font_size;
        let family = crate::editor::theme::Theme::current(cx).body_family.clone();
        let colors = crate::appearance::colors(cx);
        let title_color = colors[note_model::palette::Var::NoteText];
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
                d.cursor_pointer().hover(|s| s.underline()).on_click(cx.listener(move |_, _, _, cx| cx.emit(FeedsEvent::OpenUrl(link.clone()))))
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
                .font_family(UI_FONT)
                .text_size(px(12.))
                .text_color(pal.text)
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
                        .child(icons::icon(if playing { "pause" } else { "play" }, 15., pal.text))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle(cx))),
                )
                .child(div().flex_none().font_features(crate::organize::ui::tabular()).child(label))
                .child(
                    div()
                        .id("feeds-audio-track")
                        .relative()
                        .flex_1()
                        .h(px(4.))
                        .rounded(px(2.))
                        .bg(crate::organize::ui::fade(pal.text, 0.25))
                        .cursor_pointer()
                        .child(crate::organize::ui::measure(track))
                        .child(div().absolute().top_0().left_0().h_full().rounded(px(2.)).bg(pal.text).w(relative(fraction)))
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| this.seek(event.position.x, cx))),
                )
        });
        div()
            .flex()
            .flex_col()
            .pb(px(4.))
            .child(div().mb(px(8.)).font_family(UI_FONT).text_size(px(13.)).text_color(pal.muted).child(self.source.clone()))
            .child(title)
            .children(player)
    }
}
