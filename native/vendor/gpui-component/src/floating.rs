//! Notolibra patch: floating surfaces (menus, popovers, tooltips, pickers)
//! take the app's floating opacity and ask for a blur under them.
//!
//! [`floating`] wraps a surface. Drawn on the overlay (a deferred or
//! window-level draw, above every native surface) while the opacity is under
//! 1, it fades the surface as one, drops its soft shadows (a shadow fills its
//! whole rectangle, so it would show through the surface) and reports where
//! the surface is ([`frames`]); the app blurs what is under it there. Drawn
//! anywhere else (a find bar inside a pane), or inside something already
//! faded, it draws the surface unchanged.
//!
//! A surface reports again each time it draws. After each draw of the
//! window, surfaces that weren't drawn are forgotten, and [`on_frames`]'s
//! hook runs when the list changed: no owner has to say a menu closed.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior,
    HitboxId, InspectorElementId, IntoElement, LayoutId, Pixels, Window, WindowId,
};

type Hook = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Default)]
struct Frames {
    /// Surfaces drawn: the hitbox each reported under, its bounds, its corners.
    live: Vec<(HitboxId, Bounds<Pixels>, Pixels)>,
    /// What the hook last heard.
    reported: Vec<(Bounds<Pixels>, Pixels)>,
    hook: Option<Hook>,
    listening: bool,
}

thread_local! {
    /// Each window's popups surface ([`set_surface`]).
    static SURFACES: RefCell<HashMap<WindowId, gpui::CompositionSurfaceId>> = RefCell::new(HashMap::new());
    static OPACITY: Cell<f32> = const { Cell::new(1.) };
    static ROWS: Cell<Option<(gpui::Hsla, gpui::Hsla)>> = const { Cell::new(None) };
    static FRAMES: RefCell<HashMap<WindowId, Frames>> = RefCell::new(HashMap::new());
}

/// The GPUI surface translucent floating surfaces draw on in `window`: one
/// above the overlay, with their blurs between the two. On the overlay
/// itself a blur could only go under everything there, so a menu over a
/// dialog showed the dialog through it unblurred (Macklin, October 31, 2026:
/// "some dropdowns in the settings menu do not get their blurred applied").
/// `None` keeps them on the overlay.
pub fn set_surface(window: &Window, surface: Option<gpui::CompositionSurfaceId>) {
    let id = window.window_handle().window_id();
    SURFACES.with(|s| match surface {
        Some(surface) => {
            s.borrow_mut().insert(id, surface);
        }
        None => {
            s.borrow_mut().remove(&id);
        }
    });
}

fn surface(window: &Window) -> Option<gpui::CompositionSurfaceId> {
    let id = window.window_handle().window_id();
    SURFACES.with(|s| s.borrow().get(&id).copied())
}

/// The opacity floating surfaces draw at.
pub fn set_opacity(opacity: f32) {
    OPACITY.with(|o| o.set(opacity.clamp(0., 1.)));
}

/// The opacity floating surfaces draw at.
pub fn opacity() -> f32 {
    OPACITY.with(Cell::get)
}

/// The app's colours for a row under the pointer and the chosen row on a
/// floating surface (menus, dropdown lists, completion lists).
pub fn set_row_colors(hover: gpui::Hsla, selected: gpui::Hsla) {
    ROWS.with(|r| r.set(Some((hover, selected))));
}

/// A floating row under the pointer: the app's colour, else the theme's
/// accent (gpui-component's own).
pub fn row_hover(cx: &App) -> gpui::Hsla {
    ROWS.with(Cell::get).map_or_else(|| crate::ActiveTheme::theme(cx).tokens.accent.into(), |(hover, _)| hover)
}

/// A floating surface's chosen row.
pub fn row_selected(cx: &App) -> gpui::Hsla {
    ROWS.with(Cell::get).map_or_else(|| crate::ActiveTheme::theme(cx).tokens.accent.into(), |(_, selected)| selected)
}

/// The translucent floating surfaces drawn in `window`'s last frame: their
/// bounds and corner radius, bottom to top.
pub fn frames(window: &Window) -> Vec<(Bounds<Pixels>, Pixels)> {
    let id = window.window_handle().window_id();
    FRAMES.with(|f| f.borrow().get(&id).map(|f| f.reported.clone()).unwrap_or_default())
}

/// Runs `hook` (deferred) when [`frames`] changes in `window`.
pub fn on_frames(window: &Window, hook: impl Fn(&mut Window, &mut App) + 'static) {
    let id = window.window_handle().window_id();
    FRAMES.with(|f| f.borrow_mut().entry(id).or_default().hook = Some(Rc::new(hook)));
}

fn record(window: &mut Window, hitbox: HitboxId, bounds: Bounds<Pixels>, corner: Pixels) {
    let id = window.window_handle().window_id();
    let listen = FRAMES.with(|f| {
        let mut f = f.borrow_mut();
        let frames = f.entry(id).or_default();
        if !frames.live.iter().any(|(h, _, _)| *h == hitbox) {
            frames.live.push((hitbox, bounds, corner));
        }
        !std::mem::replace(&mut frames.listening, true)
    });
    if listen {
        window.on_drawn(move |window, cx| {
            let hook = FRAMES.with(|f| {
                let mut f = f.borrow_mut();
                let frames = f.get_mut(&id)?;
                frames.live.retain(|(h, _, _)| window.hitbox_drawn(*h));
                let now: Vec<_> = frames.live.iter().map(|(_, b, c)| (*b, *c)).collect();
                if now == frames.reported {
                    return None;
                }
                frames.reported = now;
                frames.hook.clone()
            });
            if let Some(hook) = hook {
                window.defer(cx, move |window, cx| hook(window, cx));
            }
        });
    }
}

/// `child`, a floating surface with corners of `corner`, at the floating
/// opacity where it floats (module docs).
pub fn floating(child: impl IntoElement, corner: Pixels) -> Floating {
    Floating { child: child.into_any_element(), corner }
}

pub struct Floating {
    child: AnyElement,
    corner: Pixels,
}

impl IntoElement for Floating {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// What a floating surface does this frame, decided as it prepaints.
pub struct Placed {
    /// Marks it drawn (translucent only).
    hitbox: Option<Hitbox>,
    /// Translucent where it floats: faded, blurred beneath.
    fade: bool,
    /// The popups surface it draws on (`set_surface`).
    lifted: Option<gpui::CompositionSurfaceId>,
}

impl Element for Floating {
    type RequestLayoutState = ();
    type PrepaintState = Placed;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Placed {
        let translucent = opacity() < 0.999;
        // Marks the surface as drawn in this frame (it never blocks the
        // pointer), so a frame drawn from a view's cache still counts.
        let hitbox = translucent.then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal));
        let fade = translucent && window.element_opacity() >= 0.999 && window.drawing_on_overlay();
        let lifted = fade.then(|| surface(window)).flatten();
        let child = &mut self.child;
        match lifted {
            Some(surface) if window.with_composition_surface(surface, |window| { child.prepaint(window, cx); }).is_ok() => {}
            _ => {
                child.prepaint(window, cx);
            }
        }
        Placed { hitbox, fade, lifted }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), placed: &mut Placed, window: &mut Window, cx: &mut App) {
        // The floating guard (vendor/gpui-fast, `fast::floating_guard`):
        // fills drawn over the window outside such a surface are faults.
        window.declare_floating(bounds);
        let child = &mut self.child;
        match (&placed.hitbox, placed.fade) {
            (Some(hitbox), true) => {
                record(window, hitbox.id, bounds, self.corner);
                let mut paint = |window: &mut Window| window.with_element_opacity(Some(opacity()), |window| window.with_soft_shadows_hidden(|window| child.paint(window, cx)));
                match placed.lifted {
                    Some(surface) => {
                        let mut paint = Some(paint);
                        let lifted = window.with_composition_surface(surface, |window| {
                            if let Some(mut paint) = paint.take() {
                                paint(window);
                            }
                        });
                        if lifted.is_err() && let Some(mut paint) = paint.take() {
                            paint(window);
                        }
                    }
                    None => paint(window),
                }
            }
            _ => child.paint(window, cx),
        }
    }
}
