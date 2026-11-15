//! A modal dialog: gpui-base's `Dialog` (a layer over the window, focus
//! trapped inside, Escape cancels, Enter confirms, a press on the backdrop
//! cancels) drawn as a panel with a title, a description, content and a row
//! of actions.
//!
//! The caller owns whether it's open; `on_close` reports a request to close
//! (Escape, the backdrop, the × button), `on_confirm` Enter.
//!
//! A modal dialog takes the floating panes' opacity ([`set_dialog_opacity`];
//! Macklin, October 27, 2026: "all floating modals with backgrounds should do
//! the same"), and reports where its panel is ([`dialog_frames`]) so the app
//! can blur what is under it. [`Dialog::opaque`] keeps one solid (a lightbox's
//! image).
//!
//! ```ignore
//! Dialog::new("delete").open(self.confirming).title("Delete note?")
//!     .description("It moves to the Trash.")
//!     .action(Button::new("cancel").label("Cancel").outline().on_click(..))
//!     .action(Button::new("delete").label("Delete").danger().on_click(..))
//!     .on_close(cx.listener(|this, _: &DismissEvent, _, cx| this.confirming = false))
//! ```

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::base::Dialog as BaseDialog;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::button::Button;
use crate::styled::StyledExt as _;
use crate::tokens::{Elevation, FONT, Size, Type, radius};

type Handler = Rc<dyn Fn(&DismissEvent, &mut Window, &mut App)>;
type ConfirmHandler = Rc<dyn Fn(&Confirmed, &mut Window, &mut App)>;

/// Enter in a dialog, for `on_confirm`.
#[derive(Clone, Copy, Debug)]
pub struct Confirmed;

type FramesHook = Rc<dyn Fn(&mut Window, &mut App)>;

thread_local! {
    static OPACITY: Cell<f32> = const { Cell::new(1.) };
    /// Each window's modal panels drawn: a key, the bounds, the corners.
    static FRAMES: RefCell<HashMap<WindowId, Vec<(SharedString, Bounds<Pixels>, Pixels)>>> = RefCell::new(HashMap::new());
    static HOOKS: RefCell<HashMap<WindowId, FramesHook>> = RefCell::new(HashMap::new());
}

/// The opacity modal dialogs draw at (the app's floating panes').
pub fn set_dialog_opacity(opacity: f32) {
    OPACITY.with(|o| o.set(opacity.clamp(0., 1.)));
    // Menus, popovers and tooltips take it too (`floating`).
    gpui_kit::component::floating::set_opacity(opacity);
}

/// The opacity modal dialogs draw at.
pub fn dialog_opacity() -> f32 {
    OPACITY.with(Cell::get)
}

/// The modal panels last drawn in `window`, bottom to top: their bounds and
/// corner radius.
pub fn dialog_frames(window: &Window) -> Vec<(Bounds<Pixels>, Pixels)> {
    let id = window.window_handle().window_id();
    let mut frames: Vec<_> = FRAMES.with(|f| f.borrow().get(&id).map(|v| v.iter().map(|(_, b, r)| (*b, *r)).collect()).unwrap_or_default());
    // Menus, popovers and tooltips drawn translucent (`floating`), above.
    frames.extend(gpui_kit::component::floating::frames(window));
    frames
}

/// The modal panels (dialogs, palettes, pickers) last drawn in `window`,
/// bottom to top: on the overlay, blurred beneath it.
pub fn modal_frames(window: &Window) -> Vec<(Bounds<Pixels>, Pixels)> {
    let id = window.window_handle().window_id();
    FRAMES.with(|f| f.borrow().get(&id).map(|v| v.iter().map(|(_, b, r)| (*b, *r)).collect()).unwrap_or_default())
}

/// The menus, popovers and tooltips drawn translucent in `window`
/// (`floating`): above the overlay, blurred beneath them, over the dialogs.
pub fn popup_frames(window: &Window) -> Vec<(Bounds<Pixels>, Pixels)> {
    gpui_kit::component::floating::frames(window)
}

/// The surface above the overlay that translucent menus, popovers and
/// tooltips draw on in `window` (gpui-component's `floating::set_surface`);
/// `None` keeps them on the overlay.
pub fn set_popup_surface(window: &Window, surface: Option<CompositionSurfaceId>) {
    gpui_kit::component::floating::set_surface(window, surface);
}

/// Forgets `window`'s dialogs' panels (dialogs opened or closed); those
/// still open report again as they draw. Panels of other overlays
/// ([`modal_frame`]) are kept: they forget their own.
pub fn clear_dialog_frames(window: &Window) {
    let id = window.window_handle().window_id();
    FRAMES.with(|f| {
        if let Some(frames) = f.borrow_mut().get_mut(&id) {
            frames.retain(|(k, _, _)| !k.starts_with(DIALOG_KEY));
        }
    });
}

/// What a dialog's panel key starts with.
const DIALOG_KEY: &str = "dialog:";

/// Runs `f` (deferred) whenever a modal panel in `window` moves, resizes or
/// first draws.
pub fn on_dialog_frames(window: &Window, f: impl Fn(&mut Window, &mut App) + 'static) {
    let id = window.window_handle().window_id();
    let f: FramesHook = Rc::new(f);
    let floating = f.clone();
    gpui_kit::component::floating::on_frames(window, move |window, cx| floating(window, cx));
    HOOKS.with(|h| h.borrow_mut().insert(id, f));
}

/// The scrim behind a modal: the theme's dim while modals are opaque; clear
/// while they are translucent, so what is under one shows as under a
/// floating pane (Macklin, October 27, 2026: "regular floating panes are much
/// much more translucent").
pub fn modal_scrim(colors: &crate::Colors) -> Hsla {
    if dialog_opacity() < 0.999 { gpui_kit::transparent_black() } else { colors.backdrop() }
}

/// Inside a modal panel of its own (a palette, a picker; `relative`), it
/// reports where the panel is under `key`, for the blur under it. Call
/// [`forget_modal_frame`] when the panel closes.
pub fn modal_frame(key: impl Into<SharedString>, corner: Pixels) -> impl IntoElement {
    let key = key.into();
    canvas(move |bounds, window, cx| record_frame(&key, bounds, corner, window, cx), |_, _, _, _| {}).absolute().inset_0()
}

/// Inside a surface drawn over the window (`relative`), it tells the
/// floating guard (vendor/gpui-fast, `fast::floating_guard`) the surface is
/// the floating material's on purpose, without a blur: a dragged tab's
/// ghost, a solid lightbox. Menus, popovers and dialogs get the material
/// from [`crate::floating`], [`crate::Panel`], [`crate::popover_at`] or
/// [`Dialog`] instead.
pub fn declared_floating() -> impl IntoElement {
    canvas(|bounds, window, _| window.declare_floating(bounds), |_, _, _, _| {}).absolute().inset_0()
}

/// A panel reported with [`modal_frame`] closed: its blur goes.
pub fn forget_modal_frame(key: &str, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let removed = FRAMES.with(|f| {
        let mut f = f.borrow_mut();
        let Some(frames) = f.get_mut(&id) else { return false };
        let before = frames.len();
        frames.retain(|(k, _, _)| k.as_ref() != key);
        frames.len() != before
    });
    if removed && let Some(hook) = HOOKS.with(|h| h.borrow().get(&id).cloned()) {
        window.defer(cx, move |window, cx| hook(window, cx));
    }
}

fn record_frame(key: &SharedString, bounds: Bounds<Pixels>, corner: Pixels, window: &mut Window, cx: &mut App) {
    window.declare_floating(bounds);
    let id = window.window_handle().window_id();
    let changed = FRAMES.with(|f| {
        let mut f = f.borrow_mut();
        let frames = f.entry(id).or_default();
        match frames.iter_mut().find(|(k, _, _)| k == key) {
            Some(frame) if frame.1 == bounds && frame.2 == corner => false,
            Some(frame) => {
                *frame = (key.clone(), bounds, corner);
                true
            }
            None => {
                frames.push((key.clone(), bounds, corner));
                true
            }
        }
    });
    if changed && let Some(hook) = HOOKS.with(|h| h.borrow().get(&id).cloned()) {
        window.defer(cx, move |window, cx| hook(window, cx));
    }
}

#[derive(IntoElement)]
pub struct Dialog {
    id: ElementId,
    open: bool,
    title: Option<SharedString>,
    description: Option<SharedString>,
    width: Pixels,
    children: Vec<AnyElement>,
    actions: Vec<AnyElement>,
    close_button: bool,
    keyboard: bool,
    modal_backdrop: bool,
    hosted: bool,
    /// The content's corner radius, when it draws its own frame.
    unframed: Option<Pixels>,
    /// Drawn solid, not at the floating panes' opacity.
    opaque: bool,
    padding: Pixels,
    top: Option<Pixels>,
    on_close: Option<Handler>,
    on_confirm: Option<ConfirmHandler>,
    style: StyleRefinement,
}

impl Dialog {
    pub fn new(id: impl Into<ElementId>) -> Dialog {
        Dialog {
            id: id.into(),
            open: true,
            title: None,
            description: None,
            width: px(440.),
            children: Vec::new(),
            actions: Vec::new(),
            close_button: true,
            keyboard: true,
            modal_backdrop: true,
            hosted: false,
            unframed: None,
            opaque: false,
            padding: px(20.),
            top: None,
            on_close: None,
            on_confirm: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn open(mut self, open: bool) -> Dialog {
        self.open = open;
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Dialog {
        self.title = Some(title.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Dialog {
        self.description = Some(description.into());
        self
    }

    pub fn width(mut self, width: Pixels) -> Dialog {
        self.width = width;
        self
    }

    /// A button in the action row, right-aligned, in order.
    pub fn action(mut self, action: impl IntoElement) -> Dialog {
        self.actions.push(action.into_any_element());
        self
    }

    /// No × in the corner (the actions close it).
    pub fn without_close_button(mut self) -> Dialog {
        self.close_button = false;
        self
    }

    /// No header or close button, and only `padding` around the content: a
    /// palette, a picker.
    pub fn bare(mut self, padding: Pixels) -> Dialog {
        self.close_button = false;
        self.padding = padding;
        self
    }

    /// No surface or border: content that draws its own frame (a launcher,
    /// a lightbox), with corners of `radius`. The dialog's shadow and its
    /// entrance's rim follow those corners. Implies [`bare`](Self::bare)
    /// with no padding.
    pub fn unframed(mut self, radius: Pixels) -> Dialog {
        self.unframed = Some(radius);
        self.bare(px(0.))
    }

    /// Solid, not at the floating panes' opacity: content that must show as
    /// it is (a lightbox's image).
    pub fn opaque(mut self) -> Dialog {
        self.opaque = true;
        self
    }

    /// The dialog's distance from the window's top (centred otherwise).
    pub fn top(mut self, top: Pixels) -> Dialog {
        self.top = Some(top);
        self
    }

    /// Escape and Enter go to the content instead of closing or confirming
    /// (a dialog whose fields handle them).
    pub fn keyboard(mut self, keyboard: bool) -> Dialog {
        self.keyboard = keyboard;
        self
    }

    /// Escape, a press outside, or the ×. A dialog opened with
    /// [`open_dialog`] has already closed when it runs.
    pub fn on_close(mut self, handler: impl Fn(&DismissEvent, &mut Window, &mut App) + 'static) -> Dialog {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Enter, outside a control that takes it.
    pub fn on_confirm(mut self, handler: impl Fn(&Confirmed, &mut Window, &mut App) + 'static) -> Dialog {
        self.on_confirm = Some(Rc::new(handler));
        self
    }

    /// The panel alone, in the page's flow (the gallery shows it this way).
    pub fn inline(mut self) -> Dialog {
        self.modal_backdrop = false;
        self
    }
}

impl Styled for Dialog {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Dialog {
    fn panel(&mut self, cx: &App) -> Stateful<Div> {
        let c = crate::colors(cx);
        let on_close = self.on_close.clone();
        let hosted = self.hosted;
        let close_id = crate::components::focus::child_id(&self.id, "close");
        let header = (self.title.is_some() || self.description.is_some() || self.close_button).then(|| {
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .flex_1()
                        .min_w_0()
                        // T3 Code's dialog titles are 20 px semibold: the question leads.
                        .when_some(self.title.take(), |d, title| {
                            d.child(div().text_style(Type::Heading).text_color(c.foreground).child(title))
                        })
                        .when_some(self.description.take(), |d, description| {
                            d.child(div().text_style(Type::Body).text_color(c.muted_foreground).child(description))
                        }),
                )
                .when(self.close_button, |d| {
                    d.child(Button::new(close_id).icon("x").quiet().with_size(Size::Sm).tooltip("Close").mt(px(-2.)).mr(px(-6.)).on_click(
                        move |_, window, cx| {
                            if hosted {
                                // The host's own close runs `on_close`.
                                close_dialog(window, cx);
                            } else if let Some(on_close) = &on_close {
                                on_close(&DismissEvent, window, cx);
                            }
                        },
                    ))
                })
        });
        let actions = std::mem::take(&mut self.actions);
        // Actions sit in a footer band of their own across the panel's
        // foot (T3 Code's dialogs): a hairline, a faint wash, buttons at the
        // right. Not for bare or unframed content, which lays out its own.
        let pad = self.padding;
        let band = pad >= px(16.) && self.unframed.is_none();
        let footer = (!actions.is_empty()).then(|| {
            let row = div().flex().items_center().justify_end().gap(px(8.)).children(actions);
            if band {
                row.mx(-pad)
                    .mb(-pad)
                    .mt(px(4.))
                    .px(pad)
                    .py(px(12.))
                    .border_t_1()
                    .border_color(c.floating_edge())
                    .bg(c.foreground.opacity(crate::tint::alpha(c, 0.035, 0.04)))
            } else {
                row.pt(px(4.))
            }
        });
        // A modal panel reports where it is, for the blur under it.
        // An opaque one (a lightbox's image) is still the floating material's,
        // deliberately solid (`declared_floating`).
        let frame = if self.modal_backdrop && !self.opaque {
            modal_frame(format!("{DIALOG_KEY}{:?}", self.id), self.unframed.unwrap_or(radius::XL)).into_any_element()
        } else {
            declared_floating().into_any_element()
        };
        let mut panel = div()
            .id(crate::components::focus::child_id(&self.id, "panel"))
            .flex()
            .flex_col()
            .gap(px(16.))
            .relative()
            .w_full()
            .p(self.padding)
            .when(self.padding < px(12.), |d| d.gap(px(4.)))
            .when(!hosted, |d| {
                d.w(self.width).max_w_full().rounded_clip(radius::XL).border_1().border_color(c.floating_edge()).bg(c.floating())
            })
            // Hosted, the host draws the frame; the panel still clips its
            // footer band to the frame's corners.
            .when(hosted && band, |d| d.rounded_clip(radius::inside(radius::XL, px(1.))))
            // A shadow fills the panel's rectangle: a translucent modal panel
            // would show it through itself, so it has none.
            .when(!hosted && (!self.modal_backdrop || self.opaque || dialog_opacity() >= 0.999), |d| {
                d.shadow(crate::components::surface::lifted(Elevation::Lg, c))
            })
            .font_family(FONT)
            .text_style(Type::Body)
            .text_color(c.foreground)
            // Presses inside the panel never reach the backdrop.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(frame)
            .children(header)
            .children(std::mem::take(&mut self.children))
            .children(footer);
        panel.style().refine(&self.style);
        panel
    }
}

impl RenderOnce for Dialog {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if !self.modal_backdrop {
            return self.panel(cx).into_any_element();
        }
        if !self.open {
            return div().into_any_element();
        }
        let focus = crate::components::focus::keyed(&self.id, window, cx);
        // Focus moves into the dialog as it opens, so Tab, Escape and Enter
        // act on it.
        if !focus.contains_focused(window, cx) {
            let focus = focus.clone();
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        let backdrop = div().size_full().bg(if self.opaque { crate::colors(cx).backdrop() } else { modal_scrim(crate::colors(cx)) });
        let (on_close, on_confirm) = (self.on_close.clone(), self.on_confirm.clone());
        let opacity = if self.opaque { 1. } else { dialog_opacity() };
        let panel = self.panel(cx).when(opacity < 0.999, |d| d.opacity(opacity));
        BaseDialog::new(cx)
            .focus_handle(focus)
            .open(true)
            .backdrop(backdrop)
            .popup(crate::scope::floating_themed(panel))
            .on_cancel(move |_, window, cx| {
                if let Some(handler) = &on_close {
                    handler(&DismissEvent, window, cx);
                }
                // The caller closes it by no longer passing `open(true)`.
                false
            })
            .on_ok(move |_, window, cx| {
                if let Some(handler) = &on_confirm {
                    handler(&Confirmed, window, cx);
                }
                false
            })
            .into_any_element()
    }
}

/// Opens a dialog over the window, on gpui-component's dialog stack (a
/// layer per dialog, focus kept inside, Escape and a press outside
/// close it). `build` makes the dialog each time it draws, so it can show
/// the latest state. `on_close` runs once it has closed, however it closed.
///
/// ```ignore
/// ui::open_dialog(window, cx, move |_, cx| {
///     Dialog::new("rename").title("Rename").child(TextField::new(&name))
///         .action(Button::new("ok").label("Rename").primary().on_click(..))
/// });
/// ```
pub fn open_dialog(window: &mut Window, cx: &mut App, build: impl Fn(&mut Window, &mut App) -> Dialog + 'static) {
    use gpui_kit::component::WindowExt as _;
    window.open_dialog(cx, move |surface, window, cx| {
        let mut dialog = build(window, cx);
        dialog.hosted = true;
        let c = *crate::colors(cx);
        let (width, keyboard, top, unframed) = (dialog.width, dialog.keyboard, dialog.top, dialog.unframed);
        let opacity = if dialog.opaque { 1. } else { dialog_opacity() };
        let (on_close, on_confirm) = (dialog.on_close.clone(), dialog.on_confirm.clone());
        let panel = dialog.panel(cx);
        surface
            .w(width)
            // The host's 96 px minimum would leave a short dialog (a
            // palette with no results yet) with an empty band.
            .min_h(px(0.))
            .p_0()
            // The surface's shadow is the entrance's (gpui-component's
            // dialog), cut to the surface's corners.
            .when(unframed.is_none(), |s| s.bg(c.floating()).border_1().border_color(c.floating_edge()).rounded(radius::XL))
            .when_some(unframed, |s, corner| s.bg(gpui_kit::transparent_black()).border_0().rounded(corner))
            // At the floating panes' opacity, as one image: its fill,
            // content and shadow together.
            .when(opacity < 0.999, |s| s.opacity(opacity).overlay_tint(gpui_kit::transparent_black()).shadowless())
            .close_button(false)
            // Settles in place, centred, rather than sliding down from the
            // window's top (Macklin, October 22, 2026: like macOS, not from
            // the top).
            .entrance(gpui_kit::component::dialog::DialogEntrance::Settle)
            .when_some(top, |surface, top| surface.margin_top(top))
            .keyboard(keyboard)
            .on_close(move |_, window, cx| {
                if let Some(handler) = &on_close {
                    handler(&DismissEvent, window, cx);
                }
            })
            .on_ok(move |_, window, cx| {
                if let Some(handler) = &on_confirm {
                    handler(&Confirmed, window, cx);
                }
                false
            })
            .child(crate::scope::floating_themed(panel))
    });
}

/// Closes the topmost dialog opened with [`open_dialog`].
pub fn close_dialog(window: &mut Window, cx: &mut App) {
    use gpui_kit::component::WindowExt as _;
    window.close_dialog(cx);
}

/// Whether a dialog opened with [`open_dialog`] is showing.
pub fn has_dialog(window: &mut Window, cx: &mut App) -> bool {
    use gpui_kit::component::WindowExt as _;
    window.has_active_dialog(cx)
}

type Body = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;
type Action = Rc<dyn Fn(&mut Window, &mut App)>;

/// A question with two answers, as [`confirm`] asks it: a web page's
/// alert, confirm or prompt, a permission, a sign-in, a loss to confirm.
#[derive(Clone)]
pub struct Confirm {
    /// The buttons' ids are `<id>-confirm` and `<id>-cancel`.
    pub id: SharedString,
    pub title: SharedString,
    pub description: Option<SharedString>,
    pub confirm: SharedString,
    pub cancel: SharedString,
    /// The confirming action destroys something (in the danger colour).
    pub danger: bool,
    /// Enter keeps things as they are (the safe default for a loss).
    pub default_cancel: bool,
    /// Fields under the description (a prompt's answer, a sign-in).
    body: Option<Body>,
    /// One button only: a notice to acknowledge.
    alert: bool,
    /// A third button that changes nothing (Save / Don't Save / Cancel);
    /// the cancel button moves to the left, as macOS lays it out.
    keep: Option<SharedString>,
    on_cancel: Option<Action>,
    on_close: Option<Action>,
}

impl Confirm {
    pub fn new(id: impl Into<SharedString>, title: impl Into<SharedString>) -> Confirm {
        Confirm {
            id: id.into(),
            title: title.into(),
            description: None,
            confirm: "OK".into(),
            cancel: "Cancel".into(),
            danger: false,
            default_cancel: false,
            body: None,
            alert: false,
            keep: None,
            on_cancel: None,
            on_close: None,
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Confirm {
        self.title = title.into();
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Confirm {
        self.description = Some(description.into());
        self
    }

    /// The confirming button's label.
    pub fn confirm(mut self, label: impl Into<SharedString>) -> Confirm {
        self.confirm = label.into();
        self
    }

    pub fn cancel(mut self, label: impl Into<SharedString>) -> Confirm {
        self.cancel = label.into();
        self
    }

    pub fn danger(mut self) -> Confirm {
        self.danger = true;
        self
    }

    pub fn default_cancel(mut self) -> Confirm {
        self.default_cancel = true;
        self
    }

    /// Fields or detail under the description, built each time it draws.
    pub fn body(mut self, body: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> Confirm {
        self.body = Some(Rc::new(body));
        self
    }

    /// A third button, `label` (Cancel), that only closes the dialog: for
    /// questions whose cancel button is an answer of its own (Don't Save),
    /// which moves to the left.
    pub fn keep(mut self, label: impl Into<SharedString>) -> Confirm {
        self.keep = Some(label.into());
        self
    }

    /// Only the confirming button: a notice to acknowledge.
    pub fn alert(mut self) -> Confirm {
        self.alert = true;
        self
    }

    /// The cancel button was pressed (an answer of its own, as Block or
    /// Continue is), not just a dismissal.
    pub fn on_cancel(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Confirm {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    /// After it closes, however it closed (after `on_confirm` or `on_cancel`
    /// when a button closed it).
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Confirm {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

/// Asks `question` in a dialog; `on_confirm` runs if it's confirmed.
/// Escape, a press outside and the cancel button keep things as they are;
/// Enter takes the default.
pub fn confirm(window: &mut Window, cx: &mut App, question: Confirm, on_confirm: impl Fn(&mut Window, &mut App) + 'static) {
    let on_confirm = Rc::new(on_confirm);
    open_dialog(window, cx, move |window, cx| {
        let q = question.clone();
        let (yes, enter) = (on_confirm.clone(), on_confirm.clone());
        // Each answer runs before the dialog closes, so `on_close` comes last.
        let confirm_button =
            Button::new(SharedString::from(format!("{}-confirm", q.id))).label(q.confirm.clone()).on_click(move |_, window, cx| {
                yes(window, cx);
                close_dialog(window, cx);
            });
        let confirm_button = match (q.danger, q.default_cancel) {
            (true, true) => confirm_button.danger_outline(),
            (true, false) => confirm_button.danger(),
            (false, true) => confirm_button.outline(),
            (false, false) => confirm_button.primary(),
        };
        let cancelled = q.on_cancel.clone();
        let cancel_button =
            Button::new(SharedString::from(format!("{}-cancel", q.id))).label(q.cancel.clone()).on_click(move |_, window, cx| {
                if let Some(cancelled) = &cancelled {
                    cancelled(window, cx);
                }
                close_dialog(window, cx);
            });
        let cancel_button = if q.default_cancel { cancel_button.primary() } else { cancel_button.outline() };
        let default_cancel = q.default_cancel;
        let mut dialog = Dialog::new(q.id.clone()).title(q.title.clone()).width(px(420.)).without_close_button();
        if !q.alert {
            dialog = dialog.action(cancel_button);
        }
        // Don't Save at the left; Cancel beside the confirming button.
        if let Some(keep) = q.keep.clone().filter(|_| !q.alert) {
            let keep_button = Button::new(SharedString::from(format!("{}-keep", q.id)))
                .label(keep)
                .outline()
                .on_click(|_, window, cx| close_dialog(window, cx));
            dialog = dialog.action(div().flex_1()).action(keep_button);
        }
        let mut dialog = dialog.action(confirm_button).on_confirm(move |_, window, cx| {
            if !default_cancel {
                enter(window, cx);
            }
            close_dialog(window, cx);
        });
        if let Some(closed) = q.on_close.clone() {
            dialog = dialog.on_close(move |_, window, cx| closed(window, cx));
        }
        if let Some(description) = q.description.clone() {
            dialog = dialog.description(description);
        }
        if let Some(body) = &q.body {
            dialog = dialog.child(body(window, cx));
        }
        dialog
    });
}
