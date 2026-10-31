//! The Audio button's panel: everything in the app playing sound
//! (`crate::audio`): web pages, the Library viewer, a feed's episode,
//! notes' embeds, a book read aloud. Each row pauses or resumes and mutes
//! or unmutes its source; its title shows the pane it plays in. Pause all
//! stops everything at once. The list refreshes twice a second while open.

use super::{PaneWorkspace, Ribbon};
use crate::audio::{self, Control, Source};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::time::Duration;
use ui::prelude::*;

/// How often the open panel asks again what is playing.
const REFRESH: Duration = Duration::from_millis(500);

pub struct AudioPanel {
    workspace: WeakEntity<PaneWorkspace>,
    ribbon: WeakEntity<Ribbon>,
    focus: FocusHandle,
    _refresh: Task<()>,
}

impl AudioPanel {
    pub fn new(workspace: WeakEntity<PaneWorkspace>, ribbon: WeakEntity<Ribbon>, cx: &mut Context<Self>) -> Self {
        let refresh = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        AudioPanel { workspace, ribbon, focus: cx.focus_handle(), _refresh: refresh }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.audio_closed(cx));
    }

    fn control(&mut self, key: &str, control: Control, cx: &mut Context<Self>) {
        audio::control(key, control, cx);
        let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.audio_changed(cx));
        cx.notify();
    }

    fn pause_all(&mut self, cx: &mut Context<Self>) {
        for source in audio::sources(cx).into_iter().filter(|s| s.playing) {
            audio::control(&source.key, Control::Pause, cx);
        }
        let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.audio_changed(cx));
        cx.notify();
    }

    /// Shows the pane the source plays in, and closes the panel.
    fn show(&mut self, source: &Source, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = source.owner else { return };
        let shown = self.workspace.update(cx, |ws, cx| ws.reveal_entity(owner, window, cx)).unwrap_or(false);
        if shown {
            self.close(cx);
        }
    }

    fn row(&self, source: Source, showable: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let key = source.key.clone();
        let leading = match &source.favicon {
            Some(png) => div().flex_none().size(px(24.)).flex().items_center().justify_center().child(img(crate::browsing::page_icon(&format!("audio:{key}"), png)).size(px(16.))).into_any_element(),
            None => IconTile::new(source.kind.icon()).tone(Tone::Accent).round().box_size(px(24.)).icon_size(IconSize::Sm).into_any_element(),
        };
        let state = match (source.playing, source.muted) {
            (true, true) => "Playing, muted",
            (true, false) => "Playing",
            (false, true) => "Paused, muted",
            (false, false) => "Paused",
        };
        let detail = if source.detail.is_empty() { state.to_owned() } else { format!("{} · {state}", source.detail) };
        let title = div()
            .id(SharedString::from(format!("audio-title-{key}")))
            .text_style(Type::BodyStrong)
            .truncate()
            .child(source.title.clone())
            .when(showable, |t| {
                let source = source.clone();
                t.cursor_pointer().hover(move |s| s.text_color(c.accent)).on_click(cx.listener(move |this, _, window, cx| this.show(&source, window, cx)))
            });
        let play = {
            let key = key.clone();
            let (icon, tip, control) = if source.playing { ("pause", "Pause", Control::Pause) } else { ("play", "Play", Control::Play) };
            Button::new(SharedString::from(format!("audio-play-{key}"))).icon(icon).quiet().small().tooltip(tip).on_click(cx.listener(move |this, _, _, cx| this.control(&key, control, cx)))
        };
        let mute = source.can_mute.then(|| {
            let key = key.clone();
            let (icon, tip) = if source.muted { ("volume-x", "Unmute") } else { ("volume-2", "Mute") };
            let muted = source.muted;
            Button::new(SharedString::from(format!("audio-mute-{key}"))).icon(icon).quiet().small().tooltip(tip).on_click(cx.listener(move |this, _, _, cx| this.control(&key, Control::Mute(!muted), cx)))
        });
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .py(px(8.))
            .pl(px(14.))
            .pr(px(8.))
            .border_b_1()
            .border_color(c.border)
            .child(leading)
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(title).child(div().text_style(Type::Small).text_color(c.muted_foreground).truncate().child(detail)))
            .child(play)
            .children(mute)
    }
}

impl Focusable for AudioPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AudioPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let sources = audio::sources(cx);
        let showable: Vec<bool> = sources
            .iter()
            .map(|s| s.owner.is_some_and(|owner| self.workspace.upgrade().is_some_and(|ws| ws.read(cx).pane_of_entity(owner, cx).is_some())))
            .collect();
        let any_playing = sources.iter().any(|s| s.playing);
        let height = (window.viewport_size().height - px(24.)).min(px(520.));
        let header = div()
            .flex()
            .items_center()
            .h(px(48.))
            .pl(px(16.))
            .pr(px(10.))
            .border_b_1()
            .border_color(c.border)
            .child(div().flex_1().text_style(Type::Title).child("Audio"))
            .when(any_playing, |h| h.child(Button::new("audio-pause-all").label("Pause all").icon("pause").ghost().small().on_click(cx.listener(|this, _, _, cx| this.pause_all(cx)))));
        let mut list = div().id("audio-scroll").flex().flex_col().min_h_0().overflow_y_scroll();
        if sources.is_empty() {
            list = list.child(EmptyState::new("Nothing is playing").icon("volume-x").description("Pages, videos, podcasts and books read aloud show here while they play.").py(px(28.)));
        }
        for (source, showable) in sources.into_iter().zip(showable) {
            list = list.child(self.row(source, showable, cx));
        }
        div()
            .id("audio-panel")
            .relative()
            .track_focus(&self.focus)
            // A press elsewhere closes it; the button's own press toggles it (`activate`).
            // press-outside: the ribbon button is excluded by its bounds and toggles it itself.
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                let on_button = this.ribbon.upgrade().is_some_and(|r| r.read(cx).button_bounds("audio", cx).is_some_and(|b| b.contains(&event.position)));
                if !on_button {
                    this.close(cx);
                }
            }))
            .child(Panel::popover().p_0().w(px(360.)).max_h(height).overflow_hidden().child(header).child(list))
    }
}
