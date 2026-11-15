//! The ⌘K palette (`SearchDialog.tsx`), in the Minimal direction Macklin
//! chose on October 22, 2026 (after docs/design/launcher/r5-c-minimal.html,
//! as one column): one panel with two modes, search (⌘K; `lens`) and open
//! tabs (⇧⌘K; `open_tabs`), switched by the Tabs toggle at the field's
//! right, by ⇧⌘K, or by typing "!t ". ⌘K closes the palette from search
//! and goes back to it from tabs.
//!
//! - **Frame:** about 640 × 480 (wider by the Refine section while it is
//!   open), clamped to the window and centred, with 12 px corners, a hairline rim and a large soft shadow, over a scrim.
//! - **Entrance:** the panel fades in at its resting place while a faint
//!   rim and the shadow contract onto it from 14 px outside (180 ms, ease
//!   out), as `DialogEntrance::Settle` does for dialogs; reduced motion
//!   shows it at rest.
//! - **Tap ⌥** (alone) to show the selection's whole preview over the
//!   panel, and again (or Escape, or a click outside it) to close it (both
//!   modes). While it shows, it takes all input (the focus, keys and
//!   clicks); the search waits.
//! - **Keys** inside it: Tab and ⇧Tab cycle the kinds (search) or the scope
//!   (tabs); ⌘1–⌘9 open a row.
//! - It is drawn over the whole window as a root plugin's overlay (above
//!   browser pages). Checks can draw it in another palette (a light theme)
//!   with [`set_colors`].

use super::ToolEvent;
use super::lens::LensSearch;
use super::lens_chrome::{self as chrome, Look};
pub use super::open_tabs::{OpenTab, OpenTabsView, Scope, TabList, TabSource, WorkspaceInfo};
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::*;

pub use crate::board_commands::OpenBoardCommands;
actions!(
    tools,
    [
        SearchNotes,
        SearchTabs,
        OpenCommands,
        RecentlyClosed,
        QuickOpen,
        NextKind,
        PreviousKind,
        OpenResult1,
        OpenResult2,
        OpenResult3,
        OpenResult4,
        OpenResult5,
        OpenResult6,
        OpenResult7,
        OpenResult8,
        OpenResult9
    ]
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    All,
    Tabs,
    /// Commands (⌘P, ⇧⌘P; `commands`).
    Commands,
}

/// `SearchDialog`.
pub struct SearchPalette {
    pub mode: Mode,
    pub search: Entity<LensSearch>,
    pub tabs: Entity<OpenTabsView>,
    pub commands: Entity<super::commands::CommandsView>,
    focus_handle: FocusHandle,
    /// The settle's clock (a slow first frame doesn't skip it).
    opened: ui::motion::Clock,
    /// ⌥ is down, and so far alone (no key or other modifier with it): its
    /// release toggles the preview.
    alt_down: bool,
    alt_alone: bool,
    _subscriptions: Vec<Subscription>,
}

impl SearchPalette {
    pub fn new(
        mode: Mode,
        search: Entity<LensSearch>,
        tabs: Entity<OpenTabsView>,
        commands: Entity<super::commands::CommandsView>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            cx.subscribe(&search, |_, _, event: &ToolEvent, cx| cx.emit(event.clone())),
            cx.subscribe(&tabs, |_, _, event: &ToolEvent, cx| cx.emit(event.clone())),
            cx.subscribe(&commands, |_, _, event: &ToolEvent, cx| cx.emit(event.clone())),
        ];
        // "!t " typed in search: to Open tabs, the rest as its query.
        let palette = cx.entity().downgrade();
        search.update(cx, |search, _| {
            search.on_tabs = Some(std::rc::Rc::new(move |rest, window, cx| {
                let _ = palette.update(cx, |palette, cx| {
                    palette.set_mode(Mode::Tabs, window, cx);
                    let field = palette.tabs.read(cx).field();
                    field.update(cx, |field, cx| field.set_text(&rest, window, cx));
                });
            }));
        });
        // Refine widens the panel: draw again as it changes.
        let mut subscriptions = subscriptions;
        subscriptions.push(cx.observe(&search, |_, _, cx| cx.notify()));
        SearchPalette {
            mode,
            search,
            tabs,
            commands,
            focus_handle: cx.focus_handle(),
            opened: ui::motion::Clock::start(),
            alt_down: false,
            alt_alone: false,
            _subscriptions: subscriptions,
        }
    }

    /// Focuses the current mode's field.
    pub fn focus_entity(palette: &Entity<SearchPalette>, window: &mut Window, cx: &mut App) {
        let field = palette.read(cx).field(cx);
        ui::focus_input(&field, window, cx);
    }

    fn field(&self, cx: &App) -> Entity<ui::TextInput> {
        match self.mode {
            Mode::All => self.search.read(cx).field(),
            Mode::Tabs => self.tabs.read(cx).field(),
            Mode::Commands => self.commands.read(cx).field(),
        }
    }

    /// A shortcut for `mode`: switches to it. Already there, ⌘K closes the
    /// palette and ⇧⌘K (the Tabs toggle) goes back to search.
    pub fn shortcut(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        match (self.mode == mode, mode) {
            (false, _) => self.set_mode(mode, window, cx),
            (true, Mode::Tabs) => self.set_mode(Mode::All, window, cx),
            (true, Mode::All | Mode::Commands) => cx.emit(ToolEvent::Close),
        }
    }

    pub fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = mode;
        if mode == Mode::Tabs {
            self.tabs.update(cx, |tabs, cx| tabs.refresh(cx));
        }
        let field = self.field(cx);
        ui::focus_input(&field, window, cx);
        cx.notify();
    }

    /// ⌘O: search, scoped to notes and files.
    pub fn quick_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_kind(super::lens_model::Kind::Pages, cx));
        self.set_mode(Mode::All, window, cx);
    }

    /// The current mode's preview over the panel, on or off.
    fn set_peek(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            Mode::All => self.search.update(cx, |s, cx| s.set_peek(on, window, cx)),
            Mode::Tabs => self.tabs.update(cx, |t, cx| t.set_peek(on, window, cx)),
            Mode::Commands => {}
        }
    }

    fn peeking(&self, cx: &App) -> bool {
        match self.mode {
            Mode::All => self.search.read(cx).peeking(),
            Mode::Tabs => self.tabs.read(cx).peeking(),
            Mode::Commands => false,
        }
    }

    /// A tap of ⌥ alone (pressed and released with nothing between)
    /// toggles the preview; ⌥ used with a key or another modifier doesn't.
    fn modifiers_changed(&mut self, event: &ModifiersChangedEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = event.modifiers;
        let others = m.platform || m.control || m.shift || m.function;
        if m.alt && !self.alt_down {
            self.alt_alone = !others;
        } else if m.alt && others {
            self.alt_alone = false;
        }
        if !m.alt && self.alt_down && self.alt_alone {
            let on = !self.peeking(cx);
            self.set_peek(on, window, cx);
        }
        if !m.alt {
            self.alt_alone = false;
        }
        self.alt_down = m.alt;
    }

    fn cycle(&mut self, step: isize, cx: &mut Context<Self>) {
        match self.mode {
            Mode::All => self.search.update(cx, |s, cx| s.cycle_kind(step, cx)),
            Mode::Tabs => self.tabs.update(cx, |t, cx| t.cycle_scope(cx)),
            Mode::Commands => self.commands.update(cx, |c, cx| c.cycle_scope(step, cx)),
        }
    }

    /// The Commands mode in `scope` (Recently closed, the Artboard's).
    pub fn show_commands(&mut self, scope: super::commands::Scope, window: &mut Window, cx: &mut Context<Self>) {
        self.set_mode(Mode::Commands, window, cx);
        self.commands.update(cx, |c, cx| c.set_scope(scope, cx));
    }

    fn open_nth(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            Mode::All => self.search.update(cx, |s, cx| s.open_nth(n, cx)),
            Mode::Tabs => self.tabs.update(cx, |t, cx| t.open_nth(n, cx)),
            Mode::Commands => self.commands.update(cx, |c, cx| c.open_nth(n, window, cx)),
        }
    }
}

impl Render for SearchPalette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let look = Look::of(&c);
        let viewport = window.viewport_size();
        // One column; Refine widens it by its section, easing.
        let refine = if self.mode == Mode::All { self.search.read(cx).refine_width() } else { 0. };
        if self.mode == Mode::All && self.search.read(cx).refine_moving() {
            window.request_animation_frame();
        }
        let width = px((chrome::PANEL_WIDTH + refine).min(f32::from(viewport.width) - 48.));
        let height = px(chrome::PANEL_HEIGHT).min(viewport.height - px(48.));
        // The settle: 0 → 1 over 180 ms.
        let t = if crate::motion::reduce_motion() { 1. } else { self.opened.seconds() / chrome::SETTLE.as_secs_f32() };
        let settle = chrome::ease_out(t);
        if t < 1. {
            window.request_animation_frame();
        }
        let body: AnyView = match self.mode {
            Mode::All => self.search.clone().into(),
            Mode::Tabs => self.tabs.clone().into(),
            Mode::Commands => self.commands.clone().into(),
        };
        let panel = div()
            .id("search-dialog")
            .key_context("SearchPalette")
            .track_focus(&self.focus_handle)
            .relative()
            .w(width)
            .h(height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(12.))
            .bg(look.panel)
            .border_1()
            .border_color(c.floating_edge())
            // A shadow fills the panel's whole rectangle, so a translucent
            // panel would show its own dark shadow, not what is under it.
            .shadow(if ui::dialog_opacity() >= 0.999 { ui::tint::floating_shadow(&c, 1. - settle) } else { Vec::new() })
            // At the floating panes' opacity, blurred beneath as one is
            // (`ui::dialog`).
            .opacity(settle * ui::dialog_opacity())
            .text_color(look.fg)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(|this, _: &SearchNotes, window, cx| this.shortcut(Mode::All, window, cx)))
            .on_action(cx.listener(|this, _: &SearchTabs, window, cx| this.shortcut(Mode::Tabs, window, cx)))
            .on_action(cx.listener(|this, _: &OpenCommands, window, cx| this.shortcut(Mode::Commands, window, cx)))
            .on_action(cx.listener(|this, _: &QuickOpen, window, cx| this.quick_open(window, cx)))
            .on_action(cx.listener(|this, _: &NextKind, _, cx| this.cycle(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousKind, _, cx| this.cycle(-1, cx)))
            .on_action(cx.listener(|this, _: &OpenResult1, window, cx| this.open_nth(0, window, cx)))
            .on_action(cx.listener(|this, _: &OpenResult2, window, cx| this.open_nth(1, window, cx)))
            .on_action(cx.listener(|this, _: &OpenResult3, window, cx| this.open_nth(2, window, cx)))
            .on_action(cx.listener(|this, _: &OpenResult4, window, cx| this.open_nth(3, window, cx)))
            .on_action(cx.listener(|this, _: &OpenResult5, window, cx| this.open_nth(4, window, cx)))
            .on_action(cx.listener(|this, _: &OpenResult6, window, cx| this.open_nth(5, window, cx)))
            .on_action(cx.listener(|this, _: &OpenResult7, window, cx| this.open_nth(6, window, cx)))
            .on_action(cx.listener(|this, _: &OpenResult8, window, cx| this.open_nth(7, window, cx)))
            .on_action(cx.listener(|this, _: &OpenResult9, window, cx| this.open_nth(8, window, cx)))
            .child(ui::modal_frame(FRAME, px(12.)))
            .child(div().flex_1().min_h_0().child(body));
        // The rim contracting onto the panel's edge as it fades.
        let reach = 14. * (1. - settle);
        let rim = (settle < 1.).then(|| {
            div()
                .absolute()
                .top(px(-reach))
                .left(px(-reach))
                .right(px(-reach))
                .bottom(px(-reach))
                .rounded(px(22. + reach))
                .border_1()
                .border_color(c.foreground.opacity(look.a(0.22, 0.18) * (1. - settle)))
        });
        let scrim = ui::modal_scrim(&c).opacity(look.a(0.45, 1.) * settle);
        // ⌥ held: the preview, larger than the panel, over it.
        let peek_width = 780f32.min(f32::from(viewport.width) - 64.);
        let peek_height = 820f32.min(f32::from(viewport.height) - 96.);
        let peek = match self.mode {
            Mode::All => self.search.update(cx, |s, cx| s.render_peek(peek_width, peek_height, cx)),
            Mode::Tabs => self.tabs.update(cx, |t, cx| t.render_peek(peek_width, peek_height, cx)),
            Mode::Commands => None,
        };
        let settling = match self.mode {
            Mode::All => self.search.read(cx).peek_busy(),
            Mode::Tabs => self.tabs.read(cx).peek_busy(),
            Mode::Commands => false,
        };
        if settling {
            window.request_animation_frame();
        }
        div()
            .id("search-dialog-backdrop")
            .occlude()
            .w(viewport.width)
            .h(viewport.height)
            .bg(scrim)
            .flex()
            .justify_center()
            .items_center()
            .font_family(ui::FONT)
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(ToolEvent::Close)))
            // Tapping ⌥ alone toggles the selection's whole preview over the
            // panel. Here, above both, so the tap reaches it while the
            // preview holds the focus.
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, window, cx| this.modifiers_changed(event, window, cx)))
            // Any key while ⌥ is down makes it part of a shortcut or a
            // character (⌥A types å), not a tap.
            .capture_key_down(cx.listener(|this, _: &KeyDownEvent, _, _| this.alt_alone = false))
            .child(div().relative().child(panel).children(rim))
            // The preview takes every click too: one outside it closes the
            // preview, not the palette, and none reaches the panel.
            .children(peek.map(|sheet| {
                div()
                    .id("palette-peek-layer")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(sheet)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.set_peek(false, window, cx);
                        }),
                    )
            }))
    }
}

/// The key the panel reports its place under (`ui::modal_frame`).
pub const FRAME: &str = "search-palette";

/// The window's palette, if open.
pub struct PaletteLayer {
    pub palette: Option<Entity<SearchPalette>>,
    /// Colours to draw the palette in instead of the theme's (checks).
    pub colors: Option<ui::Colors>,
}

impl RootPlugin for PaletteLayer {}

impl Render for PaletteLayer {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let colors = self.colors;
        div().children(self.palette.clone().map(|palette| {
            let content = div().w(viewport.width).h(viewport.height).child(palette);
            let content = match colors {
                Some(colors) => ui::themed(colors, content).into_any_element(),
                None => content.into_any_element(),
            };
            deferred(anchored().position(point(px(0.), px(0.))).child(content)).with_priority(3)
        }))
    }
}

/// Mounts the palette's layer over every window (its keys are in the
/// shortcut registry, `crate::keymap`).
pub fn register(cx: &mut App) {
    Root::register_plugin(cx, |_, cx| {
        cx.observe_global::<crate::appearance::Appearance>(|layer: &mut PaletteLayer, cx| {
            if let Some(palette) = &layer.palette {
                palette.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
        PaletteLayer { palette: None, colors: None }
    });
}

pub fn layer(window: &Window, cx: &App) -> Option<Entity<PaletteLayer>> {
    Root::read(window, cx).plugin::<PaletteLayer>()
}

/// The open palette in `window`.
pub fn current(window: &Window, cx: &App) -> Option<Entity<SearchPalette>> {
    layer(window, cx).and_then(|layer| layer.read(cx).palette.clone())
}

/// Draws the palette in `colors` instead of the theme's (`None` restores
/// the theme), for checks that picture it in each theme.
pub fn set_colors(colors: Option<ui::Colors>, window: &mut Window, cx: &mut App) {
    if let Some(layer) = layer(window, cx) {
        let palette = layer.update(cx, |layer, cx| {
            layer.colors = colors;
            cx.notify();
            layer.palette.clone()
        });
        // Views draw again only when told: each of the palette's.
        if let Some(palette) = palette {
            palette.update(cx, |palette, cx| {
                cx.notify();
                let (search, tabs) = (palette.search.clone(), palette.tabs.clone());
                for field in [search.read(cx).field(), tabs.read(cx).field()] {
                    field.update(cx, |_, cx| cx.notify());
                }
                search.update(cx, |_, cx| cx.notify());
                tabs.update(cx, |_, cx| cx.notify());
            });
        }
    }
}
