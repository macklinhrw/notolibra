//! A new chat's hero and the pane's file drop target (T3 Code at
//! 67eebaca2: `DraftHeroHeadline`, `useDraftHeroLayoutTransition`,
//! `TimelineOverlays`' drop target).
//!
//! - **Hero.** An empty chat centres its composer in the pane under a
//!   headline (24 px, normal weight) and a muted line. When the first
//!   message goes, the space under the composer closes over 260 ms, so the
//!   composer slides down to its place at the bottom. Panes shorter than
//!   480 px keep the composer docked with the headline above it.
//! - **Drop target.** Files dragged over the pane show a dashed frame over
//!   the timeline with "Drop files to attach"; dropping there attaches them
//!   as a drop on the composer does.

use super::*;

/// The shortest pane that centres its composer.
const HERO_MIN_HEIGHT: f32 = 480.;

/// The hero's state across frames.
#[derive(Default)]
pub(super) struct Hero {
    /// The last frame showed the hero.
    shown: bool,
    /// The space under the hero's composer, as last drawn.
    spacer: Rc<Cell<Bounds<Pixels>>>,
    /// The first message went: the space to close, and how many times
    /// (each a fresh animation).
    closing: Option<(f32, usize)>,
    count: usize,
}

impl ChatPane {
    /// Whether an empty chat centres its composer now.
    pub(super) fn hero_centred(&self) -> bool {
        f32::from(self.bounds.get().size.height) >= HERO_MIN_HEIGHT
    }

    /// Notes whether the hero shows this frame; when it just went (the
    /// first message), the space under the composer starts closing.
    pub(super) fn track_hero(&mut self, shown: bool) {
        if self.hero.shown && !shown {
            let from = f32::from(self.hero.spacer.get().size.height);
            if from > 1. {
                self.hero.count += 1;
                self.hero.closing = Some((from, self.hero.count));
            }
        } else if shown {
            self.hero.closing = None;
        }
        self.hero.shown = shown;
    }

    /// The headline and line over an empty chat's composer.
    pub(super) fn render_headline(&self, pal: ::ui::Colors, cx: &App) -> Div {
        let agent = self.settings(cx).provider().name();
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .px(px(20.))
            .pb(px(24.))
            .child(
                div()
                    .text_center()
                    .text_size(::ui::Type::Display.size())
                    .line_height(::ui::Type::Display.line_height())
                    .font_weight(FontWeight::NORMAL)
                    .text_color(pal.document_foreground)
                    .child(format!("Think it through with {agent}")),
            )
            .child(
                div()
                    .max_w(px(440.))
                    .text_center()
                    .text_style(::ui::Type::Large)
                    .text_color(pal.document_muted)
                    .child(format!("Ask about your notes. {agent} can read your vault and the files you mention.")),
            )
    }

    /// The space under the hero's composer (the pane's lower half); files
    /// dropped there attach too.
    pub(super) fn hero_spacer(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Div {
        div().relative().flex_1().min_h_0().child(::ui::measure(self.hero.spacer.clone())).child(self.drop_target(
            "chat-drop-target-below",
            pal,
            cx,
        ))
    }

    /// The closing space under the composer after the first message.
    pub(super) fn hero_closing(&self) -> Option<AnyElement> {
        let (from, count) = self.hero.closing?;
        Some(
            div()
                .flex_none()
                .with_animation(
                    ("chat-hero-closing", count),
                    Animation::new(::ui::motion::SLOW).with_easing(ease_out_quint()),
                    move |d, t| d.h(px(from * (1. - t))),
                )
                .into_any_element(),
        )
    }

    /// The pane-wide drop target, shown only while files are dragged over
    /// the timeline: inset 8, a 2 px dashed frame in the primary colour at
    /// 60 %, a 3.5 % tint, and a pill naming what a drop does.
    pub(super) fn drop_target(&self, id: &'static str, pal: ::ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id(id)
            .absolute()
            .inset_0()
            .p(px(8.))
            .invisible()
            .drag_over::<ExternalPaths>(|style, _, _, _| style.visible())
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.attach_paths(paths.paths(), cx)))
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(16.))
                    .border_2()
                    .border_dashed()
                    .border_color(pal.primary.opacity(0.6))
                    .bg(pal.primary.opacity(0.035))
                    .child(
                        ::ui::floating_surface(&pal)
                            .rounded_full()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(16.))
                            .py(px(10.))
                            .text_style(::ui::Type::Large)
                            .font_weight(::ui::tokens::CONTROL_WEIGHT)
                            .child(::ui::Icon::new("paperclip").size(::ui::IconSize::Md).color(pal.foreground))
                            .child("Drop files to attach"),
                    ),
            )
    }
}
