//! Actions: buttons, icon buttons, segmented controls.

use std::time::Duration;

use gpui_kit::*;

use super::story::{caption, code, matrix, page, page_header, probe, row, section, specimen};
use super::{Gallery, readout};
use crate::components::*;
use crate::state::Interaction;
use crate::tokens::Size;

/// Activations of the matrices' disabled buttons: always 0 (the check
/// clicks one and presses Space on it).
pub static DISABLED_ACTIVATIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The state columns every action matrix shows.
pub(super) const STATES: [&str; 7] = ["Rest", "Hover", "Pressed", "Focus", "Disabled", "Loading", "Selected"];

pub(super) fn states_of(base: impl Fn(&str) -> Button) -> Vec<AnyElement> {
    vec![
        base("rest").into_any_element(),
        base("hover").force_state(Some(Interaction::Hover)).into_any_element(),
        base("pressed").force_state(Some(Interaction::Pressed)).into_any_element(),
        base("focus").force_state(Some(Interaction::FocusVisible)).into_any_element(),
        base("disabled")
            .disabled(true)
            .on_click(|_, _, _| {
                DISABLED_ACTIVATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            })
            .into_any_element(),
        base("loading").loading(true).into_any_element(),
        base("selected").selected(true).into_any_element(),
    ]
}

pub fn button(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let loading = gallery.demo.loading;
    let example = specimen(cx)
        .child(row(
            "Live",
            [
                probe(
                    "demo-save",
                    Button::new("demo-save").label(if loading { "Saving…" } else { "Save" }).primary().loading(loading).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.act("Save", cx);
                            this.demo.loading = true;
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(Duration::from_millis(1200)).await;
                                this.update(cx, |this, cx| {
                                    this.demo.loading = false;
                                    cx.notify();
                                })
                                .ok();
                            })
                            .detach();
                        }),
                    ),
                )
                .into_any_element(),
                Button::new("demo-secondary")
                    .label("Duplicate")
                    .secondary()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Duplicate", cx)))
                    .into_any_element(),
                probe(
                    "demo-outline",
                    Button::new("demo-outline")
                        .label("Export")
                        .icon("download")
                        .outline()
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Export", cx))),
                )
                .into_any_element(),
                probe(
                    "demo-ghost",
                    Button::new("demo-ghost")
                        .label("Cancel")
                        .ghost()
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Cancel", cx))),
                )
                .into_any_element(),
                Button::new("demo-danger")
                    .label("Delete")
                    .icon("trash")
                    .danger()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Delete", cx)))
                    .into_any_element(),
                Button::new("demo-link")
                    .label("Learn more")
                    .link()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Learn more", cx)))
                    .into_any_element(),
            ],
            cx,
        ))
        .child(readout(gallery, cx));
    let rows = Variant::ALL
        .into_iter()
        .map(|variant| {
            // One label for every variant (the row names it), so columns
            // hold the widest state, loading's spinner included.
            let label = if variant == Variant::Link { "Learn more" } else { "Continue" };
            let mut cells =
                states_of(|state| Button::new(SharedString::from(format!("btn-{}-{state}", variant.name()))).label(label).variant(variant));
            if variant == Variant::Primary {
                let disabled = cells.remove(4);
                cells.insert(4, probe("btn-disabled", disabled).into_any_element());
            }
            (variant.name().to_owned(), cells)
        })
        .collect();
    let sizes = Size::ALL.into_iter().map(|size| {
        Button::new(SharedString::from(format!("btn-size-{}", size.name())))
            .label(format!("Size {}", size.name()))
            .outline()
            .with_size(size)
            .into_any_element()
    });
    let content = specimen(cx)
        .child(row(
            "Leading icon",
            [
                Button::new("btn-lead").label("New note").icon("plus").primary().into_any_element(),
                Button::new("btn-lead2").label("Filter").icon("funnel").outline().into_any_element(),
            ],
            cx,
        ))
        .child(row(
            "Trailing icon",
            [
                Button::new("btn-trail").label("Sort").trailing_icon("chevron-down").outline().into_any_element(),
                Button::new("btn-trail2").label("Open").trailing_icon("external-link").ghost().into_any_element(),
            ],
            cx,
        ))
        .child(row(
            "Shortcut",
            [
                Button::new("btn-kbd").label("Search").icon("search").shortcut("⌘K").outline().into_any_element(),
                Button::new("btn-kbd2").label("Create").shortcut("⌘N").primary().into_any_element(),
            ],
            cx,
        ))
        .child(row(
            "Full width",
            [div().w(px(320.)).child(Button::new("btn-full").label("Continue").primary().w_full()).into_any_element()],
            cx,
        ))
        .child(row(
            "Held narrow",
            [probe(
                "btn-narrow",
                Button::new("btn-narrow")
                    .label("Continue Re-check Smooth n-gram counts with add-k")
                    .tooltip("Continue Re-check Smooth n-gram counts with add-k")
                    .icon("play")
                    .primary()
                    .max_w(px(240.)),
            )
            .into_any_element()],
            cx,
        ));
    page(cx)
        .child(page_header("Button", "An action. One primary per surface; secondary and outline beside it; ghost and quiet in toolbars and chrome; danger for what can't be undone. Click, Enter or Space activates; Tab focuses.", "ui::Button", cx))
        .child(section("Example", None, example, cx))
        .child(section("Variants and states", Some("Hover, pressed and focus are shown statically here. Loading shows a spinner and ignores clicks; disabled dims and ignores clicks, Enter and Space."), specimen(cx).child(matrix(&STATES, rows, px(110.), cx)), cx))
        .child(section("Sizes", None, specimen(cx).child(div().flex().items_center().gap(px(10.)).children(sizes)), cx))
        .child(section("Content", None, content, cx))
        .child(section(
            "Usage",
            None,
            code(
                "Button::new(\"save\")\n    .label(\"Save\")\n    .primary()                 // .secondary() .outline() .ghost() .quiet() .danger() .link()\n    .with_size(Size::Lg)            // Xs Sm Md (default) Lg Xl\n    .icon(\"check\")             // leading; .trailing_icon(..), .shortcut(\"⌘S\")\n    .loading(saving)\n    .disabled(!dirty)\n    .tooltip(\"Save the note\")\n    .on_click(cx.listener(|this, _, _, cx| this.save(cx)))\n    .w_full()                  // any Styled call overrides the component's style",
                cx,
            ),
            cx,
        ))
}

pub fn icon_button(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let icons = ["panel-left", "search", "plus", "ellipsis", "x", "settings-2"];
    let live = icons.iter().map(|name| {
        let name = *name;
        Button::new(SharedString::from(format!("ib-live-{name}")))
            .icon(name)
            .quiet()
            .tooltip(name.replace('-', " "))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.act(name, cx)))
            .into_any_element()
    });
    let rows = [Variant::Quiet, Variant::Ghost, Variant::Outline, Variant::Secondary, Variant::Primary]
        .into_iter()
        .map(|variant| {
            let cells = states_of(|state| {
                Button::new(SharedString::from(format!("ib-{}-{state}", variant.name()))).icon("star").variant(variant).tooltip("Star")
            });
            (variant.name().to_owned(), cells)
        })
        .collect();
    let sizes = Size::ALL.into_iter().map(|size| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .child(
                div().h(px(40.)).flex().items_center().child(
                    Button::new(SharedString::from(format!("ib-size-{}", size.name())))
                        .icon("ellipsis")
                        .outline()
                        .with_size(size)
                        .tooltip("More"),
                ),
            )
            .child(caption(format!("{} · {}px", size.name(), f32::from(size.height())), cx))
            .into_any_element()
    });
    page(cx)
        .child(page_header("Icon button", "A button that's only an icon: square, named by its tooltip (also its accessible name). Quiet in pane chrome, so headers stay calm until hovered.", "ui::Button::new(..).icon(..)", cx))
        .child(section("Example", None, specimen(cx).child(row("Pane header", live, cx)).child(readout(gallery, cx)), cx))
        .child(section("Variants and states", None, specimen(cx).child(matrix(&STATES, rows, px(64.), cx)), cx))
        .child(section("Sizes", None, specimen(cx).child(div().flex().items_center().gap(px(16.)).children(sizes)), cx))
        .child(section("Usage", None, code("Button::new(\"close\").icon(\"x\").quiet().with_size(Size::Sm).tooltip(\"Close\")\nButton::new(\"bold\").icon(\"bold\").tooltip_with(Tip::new(\"Bold\").shortcut(\"⌘B\")).selected(bold)", cx), cx))
}

pub fn segmented(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let modes = Segmented::new("seg-live").segments(["Read", "Write", "Source"]).selected(gallery.demo.segment).on_change(cx.listener(
        |this, index: &usize, _, cx| {
            this.demo.segment = *index;
            this.act(["Read", "Write", "Source"][*index], cx);
        },
    ));
    let views = Segmented::new("seg-icons")
        .segment(Segment::icon_only("list", "List"))
        .segment(Segment::icon_only("layout-grid", "Grid"))
        .segment(Segment::icon_only("columns-3", "Columns"))
        .selected(gallery.demo.icon_segment)
        .on_change(cx.listener(|this, index: &usize, _, cx| {
            this.demo.icon_segment = *index;
            this.act(["List", "Grid", "Columns"][*index], cx);
        }));
    let labelled = Segmented::new("seg-labelled")
        .segment(Segment::new("Day").icon("calendar-days"))
        .segment(Segment::new("Week").icon("calendar-range"))
        .segment(Segment::new("Month").icon("calendar"))
        .selected(1);
    let states = specimen(cx)
        .child(row(
            "Hover",
            [Segmented::new("seg-hover").segments(["One", "Two", "Three"]).force_state(Some((2, Interaction::Hover))).into_any_element()],
            cx,
        ))
        .child(row(
            "Pressed",
            [Segmented::new("seg-pressed")
                .segments(["One", "Two", "Three"])
                .force_state(Some((1, Interaction::Pressed)))
                .into_any_element()],
            cx,
        ))
        .child(row(
            "Focus",
            [Segmented::new("seg-focus")
                .segments(["One", "Two", "Three"])
                .force_state(Some((0, Interaction::FocusVisible)))
                .into_any_element()],
            cx,
        ))
        .child(row(
            "Disabled",
            [Segmented::new("seg-disabled").segment("One").segment(Segment::new("Two").disabled(true)).segment("Three").into_any_element()],
            cx,
        ))
        .child(row(
            "Full width",
            [div().w(px(360.)).child(Segmented::new("seg-full").segments(["Notes", "Files", "Tags"]).full_width()).into_any_element()],
            cx,
        ));
    let sizes = Size::ALL.into_iter().map(|size| {
        Segmented::new(SharedString::from(format!("seg-size-{}", size.name())))
            .segments(["Read", "Write"])
            .with_size(size)
            .into_any_element()
    });
    page(cx)
        .child(page_header("Segmented control", "One of a few modes, all visible. Tab stops on the current segment; ← and → move and choose.", "ui::Segmented", cx))
        .child(section("Example", None, specimen(cx).child(row("Text", [probe("seg-live", modes).into_any_element()], cx)).child(row("Icons", [views.into_any_element()], cx)).child(row("Both", [labelled.into_any_element()], cx)).child(readout(gallery, cx)), cx))
        .child(section("States", None, states, cx))
        .child(section("Sizes", None, specimen(cx).child(div().flex().items_center().gap(px(12.)).children(sizes)), cx))
        .child(section("Usage", None, code("Segmented::new(\"mode\")\n    .segments([\"Read\", \"Write\", \"Source\"])\n    .selected(self.mode)\n    .on_change(cx.listener(|this, index: &usize, _, cx| this.set_mode(*index, cx)))", cx), cx))
}
