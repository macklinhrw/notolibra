//! A theme scope: a subtree drawn with its own colours (a reader's Sepia
//! or Night page, a document surface), like CSS variables set on an
//! element. While the subtree lays out, prepaints and paints, [`colors`]
//! returns the scoped colours, so every component inside follows them.
//! Popovers the subtree defers draw later, in the window's theme.
//!
//! ```ignore
//! ui::themed(reader_colors, div().child(Button::new("close").icon("x").quiet()))
//! ```
//!
//! [`colors`]: crate::colors

use std::cell::{Cell, RefCell};

use gpui_kit::*;

use crate::theme::Colors;

thread_local! {
    static SCOPED: Cell<Option<&'static Colors>> = const { Cell::new(None) };
    /// Each distinct scoped palette, kept once (themes × reader pages).
    static INTERNED: RefCell<Vec<&'static Colors>> = const { RefCell::new(Vec::new()) };
}

/// The colours of the scope being drawn, if any.
pub(crate) fn scoped() -> Option<&'static Colors> {
    SCOPED.get()
}

fn intern(colors: Colors) -> &'static Colors {
    INTERNED.with_borrow_mut(|all| {
        if let Some(found) = all.iter().find(|c| ***c == colors) {
            return *found;
        }
        let leaked: &'static Colors = Box::leak(Box::new(colors));
        all.push(leaked);
        leaked
    })
}

/// `child` drawn with `colors`.
pub fn themed(colors: Colors, child: impl IntoElement) -> Themed {
    Themed { colors: Some(intern(colors)), child: child.into_any_element() }
}

/// `child` drawn with the floating material's colours
/// (`Colors::floating_scope`) of the colours around it, read as it lays
/// out: what a floating surface's content takes.
pub fn floating_themed(child: impl IntoElement) -> Themed {
    Themed { colors: None, child: child.into_any_element() }
}

pub struct Themed {
    /// `None`: the floating scope of the surrounding colours, resolved on
    /// layout.
    colors: Option<&'static Colors>,
    child: AnyElement,
}

impl Themed {
    fn resolve(&mut self, cx: &App) {
        if self.colors.is_none() {
            self.colors = Some(intern(crate::colors(cx).floating_scope()));
        }
    }

    fn within<R>(&mut self, f: impl FnOnce(&mut AnyElement) -> R) -> R {
        let previous = SCOPED.replace(self.colors);
        let result = f(&mut self.child);
        SCOPED.set(previous);
        result
    }
}

impl IntoElement for Themed {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Themed {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        self.resolve(cx);
        (self.within(|child| child.request_layout(window, cx)), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(|child| child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(|child| child.paint(window, cx));
    }
}
