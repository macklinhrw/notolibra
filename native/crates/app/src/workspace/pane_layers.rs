//! The panes' composition layers: floating panes, and translucency.
//!
//! A browser page is a native surface between GPUI's base drawing and its
//! overlays (`browser_pane`; vendor/gpui-fast, `fast::composition`). Some
//! panes need surfaces of their own above the base:
//!
//! - **Floating panes** (`floats`) always: drawn on the base they would sit
//!   under every tiled page, and drawn as overlays their own pages would
//!   cover menus and tooltips.
//! - **Translucency** (`crate::look`): while any pane, or the app, is less
//!   than opaque, the window is transparent and nothing is drawn on the base.
//!   The chrome and every tiled pane at the default opacity draw on one
//!   `main` surface at that opacity; a tiled pane with an opacity of its own
//!   on a surface of its own. A surface's opacity (vendor/gpui-fast's
//!   `WindowComposition::set_opacity`) applies to it and the native views
//!   inside it as one image, as a compositor fades a window, so a pane's page
//!   fades with the pane and nothing shows twice where they overlap.
//!
//! A page is a child of the surface of the pane showing it, so it moves and
//! fades with it; pages of tiled panes stay at the root, under every layer
//! here, while nothing is translucent. A blur (`crate::backdrop`) is a native
//! surface: one behind everything, of what is behind the window, and one
//! under each translucent floating pane, of what is under it in the window.
//!
//! ```text
//! overlay       menus, tooltips, the drop preview, the drawer
//! float 2       its drawing, its page inside
//! blur 2        what is under float 2 (translucent)
//! float 1       …
//! pane          a tiled pane at its own opacity, its page inside
//! main          the chrome and the other tiled panes, their pages inside
//! window blur   the desktop behind the window (translucent, blur on)
//! base          nothing while translucent; else everything tiled
//! ```
//!
//! Input follows the stack: each surface takes the pointer within its own
//! hitboxes, and a page inside one within its bounds (a vendor patch to the
//! overlay view's hit test). The workspace describes the layers it drew each
//! frame ([`Plan`]); they are restacked only when that changes. A page
//! surface made later (a page's first layout) places itself
//! ([`page_created`]), since composition puts a new native surface just
//! below the overlay, over every layer here.

use crate::backdrop::Backdrop;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;

/// A layer the workspace drew this frame, bottom to top.
#[derive(Clone, Debug, PartialEq)]
pub enum Layer {
    /// A GPUI surface (`main`, or a group's id) at an opacity.
    Surface { key: String, opacity: f32 },
    /// A blur: of what is behind the window (`rect` `None`, the whole
    /// window), or of what is under `rect` in it, with rounded corners;
    /// `holes` (window points) stay unblurred, for panes whose blur is off.
    Blur { key: String, rect: Option<Bounds<Pixels>>, corner: f32, holes: Vec<Bounds<Pixels>> },
    /// The overlay surface (dialogs, deferred draws): the layers after it
    /// go above it. Menus, dropdowns and tooltips draw there when
    /// translucent, on `popups` over their blurs, so their blurs reach the
    /// dialogs under them (gpui-component's `floating::set_surface`).
    Overlay,
}

/// What the workspace drew: its layers, bottom to top; the pages inside
/// them (each `BrowserPane` entity with its surface's key, and whether that
/// is a floating pane); and the floating panes' rectangles in the window,
/// resize bands included, bottom to top.
#[derive(Clone, Default, PartialEq)]
pub struct Plan {
    pub layers: Vec<Layer>,
    pub pages: Vec<(EntityId, String, bool)>,
    pub floats: Vec<(String, Bounds<Pixels>)>,
}

#[derive(Default)]
struct Stack {
    /// Each page's surface, by its `BrowserPane` entity.
    pages: HashMap<EntityId, CompositionSurfaceId>,
    /// The surface each hosted page is inside, and whether it floats.
    hosts: HashMap<EntityId, (CompositionSurfaceId, bool)>,
    /// The lowest layer: pages at the root stay under it.
    lowest: Option<CompositionSurfaceId>,
    /// The floating panes' surfaces and rectangles, bottom to top.
    rects: Vec<(CompositionSurfaceId, Bounds<Pixels>)>,
}

thread_local! {
    static STACK: RefCell<Stack> = RefCell::new(Stack::default());
}

/// A floating page leaves the pointer to its pane's resize bands along its
/// sides and foot (`floats::GRAB`); a tiled one to the divider at its left
/// (`browser_pane`).
const FLOATING_INSETS: [f32; 4] = [super::floats::GRAB, 0., super::floats::GRAB, super::floats::GRAB];

fn tiled_insets() -> [f32; 4] {
    [f32::from(crate::browser_pane::DIVIDER_CLEARANCE), 0., 0., 0.]
}

/// A page's surface was made (`BrowserPane`'s first layout): it goes inside
/// its pane's surface, or under every layer.
pub fn page_created(window: &Window, page: EntityId, surface: CompositionSurfaceId) {
    let (host, lowest) = STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        stack.pages.insert(page, surface);
        (stack.hosts.get(&page).copied(), stack.lowest)
    });
    let Ok(composition) = window.enable_window_composition() else { return };
    let placed = match (host, lowest) {
        (Some((host, floating)), _) => composition
            .reparent(surface, Some(host))
            .and_then(|()| composition.set_input_insets(surface, if floating { FLOATING_INSETS } else { tiled_insets() })),
        (None, Some(lowest)) => composition.place_below(surface, lowest),
        (None, None) => Ok(()),
    };
    if let Err(error) = placed {
        log::warn!("pane layers: placing a new page: {error:#}");
    }
}

/// Whether a floating pane above `page` covers `point` (window
/// coordinates). A page's element hears presses by its bounds, so it asks
/// before taking one (`browser_pane`).
pub fn covers(page: EntityId, point: Point<Pixels>) -> bool {
    STACK.with(|stack| {
        let stack = stack.borrow();
        let above = match stack.hosts.get(&page) {
            Some((host, true)) => stack.rects.iter().position(|(s, _)| s == host).map_or(0, |at| at + 1),
            _ => 0,
        };
        stack.rects[above.min(stack.rects.len())..].iter().any(|(_, rect)| rect.contains(&point))
    })
}

/// Whether the floating pane on `surface` is the topmost one at `point`
/// (window coordinates); without a surface, whether none is.
pub fn topmost_at(surface: Option<CompositionSurfaceId>, point: Point<Pixels>) -> bool {
    STACK.with(|stack| stack.borrow().rects.iter().rev().find(|(_, rect)| rect.contains(&point)).map(|(s, _)| *s) == surface)
}

/// A page's surface is gone (its tab closed).
pub fn page_closed(page: EntityId) {
    STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        stack.pages.remove(&page);
        stack.hosts.remove(&page);
    });
}

struct Blur {
    surface: WindowCompositionSurface,
    backdrop: Backdrop,
    bounds: Option<Bounds<Pixels>>,
}

/// The layers' surfaces, kept by the workspace.
#[derive(Default)]
pub struct PaneLayers {
    surfaces: HashMap<String, WindowCompositionSurface>,
    blurs: HashMap<String, Blur>,
    /// The order and hosting last applied.
    applied: Option<(Vec<CompositionSurfaceId>, usize, Vec<(EntityId, CompositionSurfaceId)>)>,
    /// Whether the window was made transparent.
    transparent: bool,
    /// The plan last applied, with the look's generation and the window's
    /// size: an unchanged frame touches nothing.
    last: Option<(Plan, u64, Size<Pixels>)>,
}

impl PaneLayers {
    /// The GPUI surface `key` draws on, made on first use.
    pub fn surface(&mut self, key: &str, window: &Window) -> Option<CompositionSurfaceId> {
        if let Some(surface) = self.surfaces.get(key) {
            return Some(surface.id());
        }
        let made = window.enable_window_composition().and_then(|composition| {
            let surface = composition.create_gpui_surface(None)?;
            composition.place_below(surface.id(), composition.overlay_surface())?;
            Ok(surface)
        });
        match made {
            Ok(surface) => {
                let id = surface.id();
                self.surfaces.insert(key.to_owned(), surface);
                self.applied = None;
                self.last = None;
                Some(id)
            }
            Err(error) => {
                log::warn!("pane layers: no surface for {key}: {error:#}");
                None
            }
        }
    }

    fn blur(&mut self, key: &str, behind_window: bool, window: &Window) -> Option<CompositionSurfaceId> {
        if let Some(blur) = self.blurs.get(key) {
            return Some(blur.surface.id());
        }
        let made = window.enable_window_composition().and_then(|composition| {
            let surface = composition.create_native_surface()?;
            let view = *surface.platform_surface()?.platform_handle()?.downcast::<usize>().map_err(|_| anyhow::anyhow!("not a view"))?;
            // A blur takes no input: its whole area is inset.
            composition.set_input_insets(surface.id(), [1e6; 4])?;
            let backdrop = Backdrop::new(view, behind_window).ok_or_else(|| anyhow::anyhow!("no backdrop layer"))?;
            Ok(Blur { surface, backdrop, bounds: None })
        });
        match made {
            Ok(blur) => {
                let id = blur.surface.id();
                self.blurs.insert(key.to_owned(), blur);
                self.applied = None;
                self.last = None;
                Some(id)
            }
            Err(error) => {
                log::warn!("pane layers: no blur for {key}: {error:#}");
                None
            }
        }
    }

    /// Makes the window transparent (or opaque again) for translucency.
    pub fn set_transparent(&mut self, transparent: bool, window: &mut Window, cx: &mut App) {
        if self.transparent != transparent {
            // The window's root fills an opaque window only (a vendor patch to
            // gpui-component's `Root`); it draws again to see the change.
            if let Some(Some(root)) = window.root::<gpui_kit::base::Root>() {
                cx.notify(root.entity_id());
            }
            self.transparent = transparent;
            window.set_background_appearance(if transparent { WindowBackgroundAppearance::Transparent } else { WindowBackgroundAppearance::Opaque });
            window.refresh();
        }
    }

    /// Brings the layers to `plan`: makes and drops surfaces and blurs, sets
    /// opacities, places blurs and applies the look to them, and restacks
    /// when the order or the pages' hosts changed.
    pub fn apply(&mut self, plan: &Plan, window: &mut Window) {
        let generation = crate::look::generation();
        let viewport = window.viewport_size();
        // Most frames change nothing here; reaching the composition at all
        // synchronizes the platform's order, which costs every frame.
        if self.last.as_ref().is_some_and(|(last, g, v)| last == plan && *g == generation && *v == viewport) {
            return;
        }
        self.last = Some((plan.clone(), generation, viewport));
        let look = crate::look::current();
        let scale = window.scale_factor();
        // Surfaces and blurs, in order.
        let mut order = Vec::new();
        // Where the layers above the overlay start in `order`.
        let mut above = None;
        for layer in &plan.layers {
            match layer {
                Layer::Surface { key, .. } => order.extend(self.surface(key, window)),
                Layer::Blur { key, rect, .. } => order.extend(self.blur(key, rect.is_none(), window)),
                Layer::Overlay => above = Some(order.len()),
            }
        }
        let above = above.unwrap_or(order.len());
        let gone: Vec<String> = self.surfaces.keys().filter(|key| !plan.layers.iter().any(|l| matches!(l, Layer::Surface { key: k, .. } if k == *key))).cloned().collect();
        let gone_blurs: Vec<String> = self.blurs.keys().filter(|key| !plan.layers.iter().any(|l| matches!(l, Layer::Blur { key: k, .. } if k == *key))).cloned().collect();
        let Ok(composition) = window.enable_window_composition() else { return };
        // Pages inside a surface leaving go back to the root first.
        let leaving: Vec<CompositionSurfaceId> = gone.iter().filter_map(|key| self.surfaces.get(key).map(WindowCompositionSurface::id)).collect();
        for surface in &leaving {
            for child in composition.children(Some(*surface)).unwrap_or_default() {
                let _ = composition.reparent(child, None);
                let _ = composition.set_input_insets(child, tiled_insets());
            }
        }
        for key in gone {
            if let Some(surface) = self.surfaces.remove(&key)
                && let Err(error) = composition.remove_surface(surface.id())
            {
                log::warn!("pane layers: removing {key}: {error:#}");
            }
            self.applied = None;
        }
        for key in gone_blurs {
            if let Some(blur) = self.blurs.remove(&key) {
                let _ = composition.remove_surface(blur.surface.id());
            }
            self.applied = None;
        }
        // Opacities, and the blurs' places and looks.
        for layer in &plan.layers {
            match layer {
                Layer::Surface { key, opacity } => {
                    if let Some(surface) = self.surfaces.get(key)
                        && let Err(error) = composition.set_opacity(surface.id(), *opacity)
                    {
                        log::warn!("pane layers: opacity of {key}: {error:#}");
                    }
                }
                Layer::Blur { key, rect, corner, holes } => {
                    let Some(blur) = self.blurs.get_mut(key) else { continue };
                    let holes: Vec<(f64, f64, f64, f64)> = holes
                        .iter()
                        .map(|h| (f64::from(f32::from(h.origin.x)), f64::from(f32::from(h.origin.y)), f64::from(f32::from(h.size.width)), f64::from(f32::from(h.size.height))))
                        .collect();
                    blur.backdrop.set_holes(&holes);
                    let bounds = rect.unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), viewport));
                    // An empty rectangle is a kept blur with nothing over
                    // it (`DIALOG_BLURS`): hidden, not removed.
                    let shown = bounds.size.width > px(0.) && bounds.size.height > px(0.);
                    if let Ok(platform) = blur.surface.platform_surface() {
                        if shown && blur.bounds != Some(bounds) {
                            let _ = platform.set_bounds(bounds.to_device_pixels(scale));
                            blur.bounds = Some(bounds);
                        }
                        let _ = platform.set_visible(shown);
                    }
                    blur.backdrop.update(&look, generation, *corner as f64);
                }
                Layer::Overlay => {}
            }
        }
        // The pages' hosts.
        let hosts: Vec<(EntityId, CompositionSurfaceId, bool)> =
            plan.pages.iter().filter_map(|(page, key, floating)| Some((*page, self.surfaces.get(key)?.id(), *floating))).collect();
        let (pages, unhosted) = STACK.with(|stack| {
            let mut stack = stack.borrow_mut();
            let before: Vec<EntityId> = stack.hosts.keys().copied().collect();
            stack.hosts = hosts.iter().map(|(page, host, floating)| (*page, (*host, *floating))).collect();
            stack.lowest = order.first().copied().filter(|_| above > 0);
            stack.rects = plan.floats.iter().filter_map(|(key, rect)| Some((self.surfaces.get(key)?.id(), *rect))).collect();
            let pages: Vec<(EntityId, CompositionSurfaceId, CompositionSurfaceId, bool)> =
                hosts.iter().filter_map(|(page, host, floating)| Some((*page, *stack.pages.get(page)?, *host, *floating))).collect();
            let unhosted: Vec<CompositionSurfaceId> = before.iter().filter(|p| !stack.hosts.contains_key(*p)).filter_map(|p| stack.pages.get(p).copied()).collect();
            (pages, unhosted)
        });
        let signature = (order.clone(), above, pages.iter().map(|(entity, _, host, _)| (*entity, *host)).collect::<Vec<_>>());
        if self.applied.as_ref() == Some(&signature) && unhosted.is_empty() {
            return;
        }
        let overlay = composition.overlay_surface();
        let restacked = (|| -> anyhow::Result<()> {
            // Bottom to top, each just under the overlays; then those above
            // them, each over the last.
            for surface in &order[..above] {
                composition.place_below(*surface, overlay)?;
            }
            let mut under = overlay;
            for surface in &order[above..] {
                composition.place_above(*surface, under)?;
                under = *surface;
            }
            for (_, page, host, floating) in &pages {
                if composition.parent(*page)? != Some(*host) {
                    composition.reparent(*page, Some(*host))?;
                }
                composition.set_input_insets(*page, if *floating { FLOATING_INSETS } else { tiled_insets() })?;
            }
            // Pages no pane hosts now go to the root, under every layer.
            for page in &unhosted {
                if composition.parent(*page)?.is_some() {
                    composition.reparent(*page, None)?;
                }
                match order[..above].first() {
                    Some(lowest) => composition.place_below(*page, *lowest)?,
                    None => composition.place_below(*page, overlay)?,
                }
                composition.set_input_insets(*page, tiled_insets())?;
            }
            Ok(())
        })();
        match restacked {
            Ok(()) => self.applied = Some(signature),
            Err(error) => log::warn!("pane layers: restacking: {error:#}"),
        }
    }

    /// For checks: whether blur `key` is shown, and where.
    pub fn blur_shown_for_check(&self, key: &str) -> Option<Bounds<Pixels>> {
        self.last.as_ref()?.0.layers.iter().find_map(|l| match l {
            Layer::Blur { key: k, rect: Some(rect), .. } if k == key && rect.size.width > px(0.) && rect.size.height > px(0.) => Some(*rect),
            _ => None,
        })
    }

    /// For checks: the opacity a surface was last given.
    pub fn opacity_for_check(&self, key: &str) -> Option<f32> {
        self.last.as_ref()?.0.layers.iter().find_map(|l| match l {
            Layer::Surface { key: k, opacity } if k == key => Some(*opacity),
            _ => None,
        })
    }

    /// For checks: how many holes a blur has cut.
    pub fn holes_for_check(&self, key: &str) -> Option<usize> {
        self.blurs.get(key).map(|b| b.backdrop.holes_for_check())
    }

    /// For checks: a layer's surface.
    pub fn surface_for_check(&self, key: &str) -> Option<CompositionSurfaceId> {
        self.surfaces.get(key).map(WindowCompositionSurface::id).or_else(|| self.blurs.get(key).map(|b| b.surface.id()))
    }
}

/// For checks: the window's root surfaces, bottom to top.
pub fn order_for_check(window: &Window) -> Vec<CompositionSurfaceId> {
    window.enable_window_composition().and_then(|c| c.children(None)).unwrap_or_default()
}

/// For checks: the surface a surface is inside.
pub fn parent_for_check(window: &Window, surface: CompositionSurfaceId) -> Option<CompositionSurfaceId> {
    window.enable_window_composition().ok()?.parent(surface).ok().flatten()
}

/// For checks: a page's surface, by its `BrowserPane` entity.
pub fn page_surface_for_check(page: EntityId) -> Option<CompositionSurfaceId> {
    STACK.with(|stack| stack.borrow().pages.get(&page).copied())
}

/// Paints its child on a GPUI composition surface, with its hitboxes there
/// too, so the pointer follows the stack. Without a surface, where it is.
pub struct OnSurface {
    surface: Option<CompositionSurfaceId>,
    child: AnyElement,
}

pub fn on_surface(surface: Option<CompositionSurfaceId>, child: impl IntoElement) -> OnSurface {
    OnSurface { surface, child: child.into_any_element() }
}

impl Element for OnSurface {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        let child = &mut self.child;
        match self.surface {
            Some(surface) => {
                if window.with_composition_surface(surface, |window| child.prepaint(window, cx)).is_err() {
                    child.prepaint(window, cx);
                }
            }
            None => {
                child.prepaint(window, cx);
            }
        }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        let child = &mut self.child;
        match self.surface {
            Some(surface) => {
                if window.with_composition_surface(surface, |window| child.paint(window, cx)).is_err() {
                    child.paint(window, cx);
                }
            }
            None => {
                child.paint(window, cx);
            }
        }
    }
}

impl IntoElement for OnSurface {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}
