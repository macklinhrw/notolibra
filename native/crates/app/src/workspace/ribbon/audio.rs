//! The Audio button's panel: the app's one audio control surface
//! (`crate::audio`, docs/audio.md).
//!
//! - The master row: the master volume (slider and percentage) and Mute
//!   all, silencing everything, including sources that start later.
//! - What plays, grouped by pane: web pages, the Library viewer, a feed's
//!   episode, notes' embeds, a book read aloud, paused ones too, so they
//!   can be resumed. A pane with one source is one row (play or pause, the
//!   pane's mute and volume); a pane with several has a header with the
//!   pane's mute and volume, and a row per source with its play or pause
//!   and its own mute. A title shows the pane it plays in.
//! - Pause all stops everything at once.
//!
//! The list refreshes twice a second while open, and at once when a level
//! changes anywhere (`audio::Revision`).

use super::{PaneWorkspace, Ribbon};
use crate::audio::{self, Control, Level, PaneKey, Source, Target};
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
    _levels: Subscription,
}

/// A pane's group in the list.
struct Group {
    pane: PaneKey,
    level: Level,
    title: Option<String>,
    sources: Vec<Source>,
}

/// The speaker icon for a level.
pub(super) fn speaker(level: Level) -> &'static str {
    if level.muted || level.volume == 0 {
        "volume-x"
    } else if level.volume < 50 {
        "volume-1"
    } else {
        "volume-2"
    }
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
        let levels = cx.observe_global::<audio::Revision>(|_, cx| cx.notify());
        AudioPanel { workspace, ribbon, focus: cx.focus_handle(), _refresh: refresh, _levels: levels }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.audio_closed(cx));
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.audio_changed(cx));
        cx.notify();
    }

    fn control(&mut self, key: &str, control: Control, cx: &mut Context<Self>) {
        audio::control(key, control, cx);
        self.changed(cx);
    }

    fn pause_all(&mut self, cx: &mut Context<Self>) {
        audio::play(&Target::Master, false, cx);
        self.changed(cx);
    }

    /// A single source's row mute: the pane's, and an unmute also clears
    /// the source's own (its player's, or the panel's on it).
    fn toggle_row_mute(&mut self, source: &Source, pane: &PaneKey, here: bool, cx: &mut Context<Self>) {
        if here {
            audio::set_muted(&Target::Pane(pane.clone()), false, cx);
            audio::control(&source.key, Control::Mute(false), cx);
        } else {
            audio::set_muted(&Target::Pane(pane.clone()), true, cx);
        }
        self.changed(cx);
    }

    /// Shows the pane the source plays in, and closes the panel.
    fn show(&mut self, owner: Option<EntityId>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = owner else { return };
        let shown = self.workspace.update(cx, |ws, cx| ws.reveal_entity(owner, window, cx)).unwrap_or(false);
        if shown {
            self.close(cx);
        }
    }

    /// The panel's list: sources grouped by pane, in the order they came.
    fn groups(&self, cx: &mut Context<Self>) -> Vec<Group> {
        let mut groups: Vec<Group> = Vec::new();
        for source in audio::sources(cx) {
            let pane = source.pane.clone().unwrap_or(PaneKey::View(source.owner.unwrap_or(cx.entity_id())));
            match groups.iter_mut().find(|g| g.pane == pane) {
                Some(group) => group.sources.push(source),
                None => {
                    let level = audio::pane_level(&pane, cx);
                    let title = audio::pane_title(&pane, cx);
                    groups.push(Group { pane, level, title, sources: vec![source] });
                }
            }
        }
        groups
    }

    /// A volume slider and its percentage, for the master or a pane.
    fn volume(&self, id: SharedString, target: Target, level: Level, cx: &mut Context<Self>) -> Div {
        volume_slider(id, target, level, cx)
    }

    fn master_row(&self, cx: &mut Context<Self>) -> Div {
        let c = *ui::colors(cx);
        let level = audio::master(cx);
        let (tip, label) = if level.muted { ("Unmute all", "All audio muted") } else { ("Mute all", "All audio") };
        let mute = Button::new("audio-master-mute").icon(speaker(level)).quiet().small().tooltip(tip).accessibility_label(tip).on_click(
            cx.listener(move |this, _, _, cx| {
                audio::set_muted(&Target::Master, !level.muted, cx);
                this.changed(cx);
            }),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .py(px(8.))
            .pl(px(10.))
            .pr(px(12.))
            .border_b_1()
            .border_color(c.border)
            .child(div().flex().items_center().gap(px(6.)).child(mute).child(div().flex_1().text_style(Type::BodyStrong).child(label)))
            .child(div().pl(px(34.)).child(self.volume("audio-master-volume".into(), Target::Master, level, cx)))
    }

    /// One source: its icon, title (Show) and state, play or pause, and a
    /// mute. `pane` is set when the row is its pane's only one: the mute
    /// and the slider beneath are then the pane's.
    fn row(&self, source: Source, showable: bool, pane: Option<(&PaneKey, Level)>, cx: &mut Context<Self>) -> Div {
        let c = *ui::colors(cx);
        let key = source.key.clone();
        let leading = match &source.favicon {
            Some(png) => div()
                .flex_none()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .child(img(crate::browsing::page_icon(&format!("audio:{key}"), png)).size(px(16.)))
                .into_any_element(),
            None => {
                IconTile::new(source.kind.icon()).tone(Tone::Accent).round().box_size(px(24.)).icon_size(IconSize::Sm).into_any_element()
            }
        };
        let pane_muted = pane.is_some_and(|(_, level)| level.muted);
        // Muted here: by its own player, on its own, or (alone in it) by its pane.
        let here = source.own_muted || source.source_muted || pane_muted;
        let all = source.output.muted && !here;
        let mut state = if source.playing { "Playing".to_owned() } else { "Paused".to_owned() };
        if here {
            state.push_str(", muted");
        } else if all {
            state.push_str(", all audio muted");
        }
        let detail = if source.detail.is_empty() { state } else { format!("{} · {state}", source.detail) };
        let owner = source.owner;
        let title = div()
            .id(SharedString::from(format!("audio-title-{key}")))
            .text_style(Type::BodyStrong)
            .truncate()
            .child(source.title.clone())
            .when(showable, |t| {
                t.cursor_pointer()
                    .hover(move |s| s.text_color(c.accent))
                    .on_click(cx.listener(move |this, _, window, cx| this.show(owner, window, cx)))
            });
        let play = {
            let key = key.clone();
            let (icon, tip, control) = if source.playing { ("pause", "Pause", Control::Pause) } else { ("play", "Play", Control::Play) };
            Button::new(SharedString::from(format!("audio-play-{key}")))
                .icon(icon)
                .quiet()
                .small()
                .tooltip(tip)
                .on_click(cx.listener(move |this, _, _, cx| this.control(&key, control, cx)))
        };
        let mute = source.can_mute.then(|| {
            let (icon, tip) = if here { ("volume-x", "Unmute") } else { (if all { "volume-x" } else { "volume-2" }, "Mute") };
            let button = Button::new(SharedString::from(format!("audio-mute-{key}"))).icon(icon).quiet().small().tooltip(tip);
            match pane {
                Some((pane, _)) => {
                    let (pane, source) = (pane.clone(), source.clone());
                    button.on_click(cx.listener(move |this, _, _, cx| this.toggle_row_mute(&source, &pane, here, cx)))
                }
                None => {
                    let key = key.clone();
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        audio::set_muted(&Target::Source(key.clone()), !here, cx);
                        this.changed(cx);
                    }))
                }
            }
        });
        let line = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(leading)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(title)
                    .child(div().text_style(Type::Small).text_color(c.muted_foreground).truncate().child(detail)),
            )
            .child(play)
            .children(mute);
        let slider = pane.map(|(pane, level)| {
            div().pl(px(34.)).pr(px(4.)).child(self.volume(format!("audio-volume-{key}").into(), Target::Pane(pane.clone()), level, cx))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .py(px(8.))
            .pl(px(14.))
            .pr(px(8.))
            .border_b_1()
            .border_color(c.border)
            .child(line)
            .children(slider)
    }

    /// A pane with several sources: its title (Show), its mute and its volume.
    fn group_header(&self, group: &Group, owner: Option<EntityId>, showable: bool, cx: &mut Context<Self>) -> Div {
        let c = *ui::colors(cx);
        let id = match &group.pane {
            PaneKey::Pane(id) => id.clone(),
            PaneKey::View(view) => view.as_u64().to_string(),
        };
        let title = group.title.clone().unwrap_or_else(|| "This pane".to_owned());
        let title = div()
            .id(SharedString::from(format!("audio-pane-title-{id}")))
            .flex_1()
            .min_w_0()
            .text_style(Type::Small)
            .text_color(c.muted_foreground)
            .truncate()
            .child(title)
            .when(showable, |t| {
                t.cursor_pointer()
                    .hover(move |s| s.text_color(c.accent))
                    .on_click(cx.listener(move |this, _, window, cx| this.show(owner, window, cx)))
            });
        let (level, pane) = (group.level, group.pane.clone());
        let tip = if level.muted { "Unmute this pane" } else { "Mute this pane" };
        let mute =
            Button::new(SharedString::from(format!("audio-pane-mute-{id}"))).icon(speaker(level)).quiet().small().tooltip(tip).on_click(
                cx.listener(move |this, _, _, cx| {
                    audio::set_muted(&Target::Pane(pane.clone()), !level.muted, cx);
                    this.changed(cx);
                }),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .pt(px(8.))
            .pb(px(4.))
            .pl(px(14.))
            .pr(px(8.))
            .bg(c.surface_sunken)
            .border_b_1()
            .border_color(c.border)
            .child(div().flex().items_center().gap(px(6.)).child(title).child(mute))
            .child(self.volume(format!("audio-pane-volume-{id}").into(), Target::Pane(group.pane.clone()), level, cx))
    }

    /// What the panel lists, for verification runs: each source's key,
    /// pane, and whether the row shows it muted; the master's level.
    pub fn rows_for_test(&self, cx: &mut Context<Self>) -> (Level, Vec<(String, PaneKey, bool)>) {
        let rows = self.groups(cx).into_iter().flat_map(|g| g.sources.into_iter().map(move |s| (s.key, g.pane.clone(), s.muted))).collect();
        (audio::master(cx), rows)
    }
}

/// A volume slider and its percentage, for the master or a pane, in any
/// view (the Audio panel, the control centre's master row), which redraws
/// as it moves.
pub(super) fn volume_slider<V: 'static>(id: SharedString, target: Target, level: Level, cx: &mut Context<V>) -> Div {
    let c = *ui::colors(cx);
    let (moved, released) = (target.clone(), target);
    let this = cx.entity().downgrade();
    let again = this.clone();
    let slider = Slider::new(id, f32::from(level.volume))
        .range(0., 100.)
        .step(1.)
        .w_full()
        .on_change(move |value: &f32, _, cx| {
            audio::set_volume(&moved, value.round() as i32, false, cx);
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .on_commit(move |value: &f32, _, cx| {
            audio::set_volume(&released, value.round() as i32, true, cx);
            let _ = again.update(cx, |_, cx| cx.notify());
        });
    div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().child(slider)).child(
        div()
            .flex_none()
            .w(px(34.))
            .text_right()
            .text_style(Type::Caption)
            .font_features(ui::tabular())
            .text_color(if level.muted { c.muted_foreground } else { c.foreground })
            .child(format!("{}%", level.volume)),
    )
}

impl Focusable for AudioPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AudioPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let groups = self.groups(cx);
        let any_playing = groups.iter().flat_map(|g| &g.sources).any(|s| s.playing);
        let height = (window.viewport_size().height - px(24.)).min(px(560.));
        let header = div()
            .flex()
            .items_center()
            .h(px(48.))
            .pl(px(16.))
            .pr(px(10.))
            .border_b_1()
            .border_color(c.border)
            .gap(px(4.))
            .child(div().flex_1().text_style(Type::Title).child("Audio"))
            .when(any_playing, |h| {
                h.child(
                    Button::new("audio-pause-all")
                        .label("Pause all")
                        .icon("pause")
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.pause_all(cx))),
                )
            });
        let master = self.master_row(cx);
        let mut list = div().id("audio-scroll").flex().flex_col().min_h_0().overflow_y_scroll();
        if groups.is_empty() {
            list = list.child(
                EmptyState::new("Nothing is playing")
                    .icon("volume-x")
                    .description("Pages, videos, podcasts and books read aloud show here while they play.")
                    .py(px(28.)),
            );
        }
        for group in groups {
            let owner = group.sources.first().and_then(|s| s.owner);
            let showable = matches!(group.pane, PaneKey::Pane(_))
                && owner.is_some_and(|owner| self.workspace.upgrade().is_some_and(|ws| ws.read(cx).pane_of_entity(owner, cx).is_some()));
            if group.sources.len() == 1 {
                let source = group.sources.into_iter().next().expect("one source");
                list = list.child(self.row(source, showable, Some((&group.pane, group.level)), cx));
            } else {
                list = list.child(self.group_header(&group, owner, showable, cx));
                for source in group.sources.clone() {
                    list = list.child(self.row(source, showable, None, cx));
                }
            }
        }
        div()
            .id("audio-panel")
            .relative()
            .track_focus(&self.focus)
            // A press elsewhere closes it; the button's own press toggles it (`activate`).
            // press-outside: the ribbon button is excluded by its bounds and toggles it itself.
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                let on_button = this
                    .ribbon
                    .upgrade()
                    .is_some_and(|r| r.read(cx).button_bounds("audio", cx).is_some_and(|b| b.contains(&event.position)));
                if !on_button {
                    this.close(cx);
                }
            }))
            .child(Panel::popover().p_0().w(px(360.)).max_h(height).overflow_hidden().child(header).child(master).child(list))
    }
}
