//! The drawing's floating chrome, after tldraw's layout (`DrawingView.tsx`,
//! `drawings.css`): the top bar (main menu, page switcher, undo and redo),
//! the style panel (only the styles the active tool or selection uses), zoom
//! controls and the tool bar at the bottom, the context menu, the shortcuts
//! dialog, the link editor and status lines. Colours are palette roles.

use super::DrawingView;
use super::canvas::DrawingCanvas;
use ::ui::InputState;
use ::ui::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use drawing::editor::{Align, Axis, Reorder, StyleKey, StylePatch, Toggle, Tool};
use drawing::model::{Arrowhead, DARK_PALETTE, DrawColor, DrawDash, DrawFill, DrawFont, DrawSize, GeoKind, Spline, TextAlign};
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ui::StyledExt as _;

fn title(value: &str) -> String {
    let spaced = value.replace('-', " ");
    let mut chars = spaced.chars();
    chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
}

fn ink(color: DrawColor) -> Hsla {
    let c = canvas_core::raster::Rgba::parse(DARK_PALETTE.ink(color)).unwrap_or_default();
    gpui_kit::Rgba { r: c.r as f32 / 255., g: c.g as f32 / 255., b: c.b as f32 / 255., a: 1. }.into()
}

pub(super) fn geo_icon(kind: GeoKind) -> &'static str {
    match kind {
        GeoKind::Rectangle | GeoKind::Rhombus | GeoKind::Trapezoid => "square",
        GeoKind::Ellipse => "circle",
        GeoKind::Triangle => "triangle",
        GeoKind::Diamond => "diamond",
        GeoKind::Pentagon => "pentagon",
        GeoKind::Hexagon => "hexagon",
        GeoKind::Octagon => "octagon",
        GeoKind::Star => "star",
        GeoKind::Oval => "squircle",
        GeoKind::Cloud => "cloud",
        GeoKind::Heart => "heart",
        GeoKind::XBox => "square-x",
        GeoKind::CheckBox => "square-check",
        GeoKind::ArrowRight => "arrow-big-right",
        GeoKind::ArrowLeft => "arrow-big-left",
        GeoKind::ArrowUp => "arrow-big-up",
        GeoKind::ArrowDown => "arrow-big-down",
    }
}

const TOOLS: &[(Tool, &str, &str, &str)] = &[
    (Tool::Select, "Select", "V", "mouse-pointer-2"),
    (Tool::Hand, "Hand", "H", "hand"),
    (Tool::Draw, "Draw", "D", "pencil"),
    (Tool::Eraser, "Eraser", "E", "eraser"),
    (Tool::Arrow, "Arrow", "A", "move-up-right"),
    (Tool::Text, "Text", "T", "type"),
    (Tool::Note, "Note", "N", "sticky-note"),
];
const MORE_TOOLS: &[(Tool, &str, &str, &str)] = &[
    (Tool::Line, "Line", "L", "minus"),
    (Tool::Highlight, "Highlighter", "⇧D", "highlighter"),
    (Tool::Frame, "Frame", "F", "frame"),
    (Tool::Laser, "Laser pointer", "K", "wand-sparkles"),
];

/// Runs an editor command and gives the canvas its focus back.
fn act(view: &Entity<DrawingCanvas>, window: &mut Window, cx: &mut App, f: impl FnOnce(&mut drawing::editor::Editor)) {
    view.update(cx, |canvas, cx| {
        f(&mut canvas.editor);
        canvas.after(cx);
    });
    let focus = view.read(cx).focus_handle().clone();
    window.focus(&focus, cx);
}

/// A tool or action: pressed tools are filled in the accent; the tip is
/// the action and its keys.
fn icon_button(
    id: impl Into<ElementId>,
    icon: &str,
    side: f32,
    _glyph: f32,
    pressed: bool,
    disabled: bool,
    tip: String,
    _: ::ui::Colors,
) -> ::ui::Button {
    let tip = match tip.rsplit_once(' ').filter(|(_, keys)| !keys.chars().all(char::is_alphanumeric) || keys.len() <= 2) {
        Some((label, keys)) => ::ui::Tip::new(label.to_owned()).shortcut(keys.to_owned()),
        None => ::ui::Tip::new(tip),
    };
    ::ui::Button::new(id)
        .icon(icon)
        .quiet()
        .when(side >= 34., |b| b.large())
        .when(pressed, |b| b.primary())
        .disabled(disabled)
        .tooltip_with(tip)
}

fn panel(p: ::ui::Colors) -> Div {
    ::ui::floating_surface(&p)
}

pub fn render(view: &mut DrawingView, window: &mut Window, cx: &mut Context<DrawingView>) -> AnyElement {
    let p = *::ui::colors(cx);
    if let Some(error) = view.error.clone() {
        let this = cx.entity();
        return div()
            .size_full()
            .bg(p.document)
            .flex()
            .items_center()
            .justify_center()
            .child(::ui::EmptyState::new("This drawing couldn’t be opened").icon("file-exclamation-point").description(error).action(
                ::ui::Button::new("drawing-source").label("Open Markdown source").icon("code-xml").secondary().on_click(move |_, _, cx| {
                    this.update(cx, |_, cx| cx.emit(crate::note_applet::NoteAppletEvent::ShowSource));
                }),
            ))
            .into_any_element();
    }
    let canvas = view.canvas.clone();
    let ui = canvas.read(cx).editor.ui().clone();
    let this = cx.entity();
    let context = {
        let (this, canvas) = (this.clone(), canvas.clone());
        move |menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>| context_menu(menu, &this, &canvas, cx)
    };
    let mut root = div()
        .id("drawing-view")
        .relative()
        .size_full()
        .overflow_hidden()
        .bg(p.document)
        .child(div().id("drawing-surface").absolute().inset_0().child(canvas.clone()).context_menu(context));
    if ui.empty && !ui.readonly && ui.tool == Tool::Draw {
        root = root.child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(p.muted_foreground)
                .child("Draw anywhere · V select · R rectangle · A arrow · T text · ? shortcuts"),
        );
    }
    root = root.child(top_bar(view, &ui, p, window, cx));
    let shows_styles =
        !ui.readonly && (!ui.selection.is_empty() || !ui.styles.is_empty()) && !matches!(ui.tool, Tool::Eraser | Tool::Laser | Tool::Hand);
    if shows_styles {
        root = root.child(style_panel(&canvas, &ui, p));
    }
    root = root.child(bottom(view, &canvas, &ui, p, cx));
    if let Some((status, _)) = &view.status {
        root =
            root.child(div().absolute().bottom(px(64.)).left_0().right_0().flex().justify_center().child(::ui::Toast::new(status.clone())));
    }
    if let Some(input) = view.linking.clone() {
        root = root.child(link_editor(&this, &canvas, input, p));
    }
    if view.shortcuts {
        root = root.child(shortcuts(&this, p));
    }
    root.into_any_element()
}

fn top_bar(
    view: &mut DrawingView,
    ui: &drawing::editor::EditorUi,
    p: ::ui::Colors,
    _window: &mut Window,
    cx: &mut Context<DrawingView>,
) -> impl IntoElement {
    let canvas = view.canvas.clone();
    let this = cx.entity();
    let page_name = ui.pages.iter().find(|page| page.id == ui.page).map_or("Page".to_owned(), |page| page.name.clone());
    let main = {
        let (this, canvas) = (this.clone(), canvas.clone());
        ::ui::Button::new("drawing-menu").icon("menu").quiet().dropdown_menu(move |menu, _, cx| main_menu(menu, &this, &canvas, cx))
    };
    let pages = {
        let (this, canvas) = (this.clone(), canvas.clone());
        ::ui::Button::new("drawing-pages")
            .label(page_name)
            .trailing_icon("chevron-down")
            .ghost()
            .small()
            .dropdown_menu(move |menu, _, cx| page_menu(menu, &this, &canvas, cx))
    };
    let mut bar = panel(p).absolute().top(px(12.)).left(px(12.)).flex().items_center().gap(px(2.)).p(px(4.)).child(main);
    match view.renaming.clone() {
        Some((_, input)) => bar = bar.child(::ui::TextField::new(&input).small().w(px(160.))),
        None => bar = bar.child(pages),
    }
    if !ui.readonly {
        let (undo, redo) = (canvas.clone(), canvas.clone());
        bar = bar
            .child(::ui::vertical_separator(cx).mx(px(3.)))
            .child(
                icon_button("drawing-undo", "undo-2", 28., 15., false, !ui.can_undo, "Undo ⌘Z".into(), p)
                    .on_click(move |_, window, cx| act(&undo, window, cx, |e| e.undo())),
            )
            .child(
                icon_button("drawing-redo", "redo-2", 28., 15., false, !ui.can_redo, "Redo ⇧⌘Z".into(), p)
                    .on_click(move |_, window, cx| act(&redo, window, cx, |e| e.redo())),
            );
    }
    if ui.focused_group.is_some() {
        let exit = canvas.clone();
        bar = bar.child(::ui::Button::new("drawing-exit-group").label("Exit group").primary().xsmall().rounded_full().ml(px(4.)).on_click(
            move |_, window, cx| {
                act(&exit, window, cx, |e| {
                    e.key_down(drawing::editor::KeyInput::new("escape"));
                })
            },
        ));
    }
    bar
}

fn bottom(
    view: &DrawingView,
    canvas: &Entity<DrawingCanvas>,
    ui: &drawing::editor::EditorUi,
    p: ::ui::Colors,
    cx: &mut Context<DrawingView>,
) -> impl IntoElement {
    let (zoom_out, reset, zoom_in, fit) = (canvas.clone(), canvas.clone(), canvas.clone(), canvas.clone());
    let controls = panel(p)
        .flex()
        .items_center()
        .gap(px(1.))
        .p(px(3.))
        .child(
            icon_button("drawing-zoom-out", "zoom-out", 28., 15., false, false, "Zoom out ⌘−".into(), p)
                .on_click(move |_, window, cx| act(&zoom_out, window, cx, |e| e.zoom_by(0.8))),
        )
        .child(
            ::ui::Button::new("drawing-zoom")
                .label(format!("{}%", (ui.zoom * 100.0).round()))
                .quiet()
                .min_w(px(48.))
                .tooltip_with(::ui::Tip::new("Zoom to 100%").shortcut("⇧0"))
                .on_click(move |_, window, cx| act(&reset, window, cx, |e| e.reset_zoom())),
        )
        .child(
            icon_button("drawing-zoom-in", "zoom-in", 28., 15., false, false, "Zoom in ⌘+".into(), p)
                .on_click(move |_, window, cx| act(&zoom_in, window, cx, |e| e.zoom_by(1.25))),
        )
        .child(
            icon_button("drawing-fit", "scan", 28., 15., false, false, "Zoom to fit ⇧1".into(), p)
                .on_click(move |_, window, cx| act(&fit, window, cx, |e| e.zoom_to_fit(true))),
        );
    let mut row = div()
        .absolute()
        .left(px(12.))
        .right(px(12.))
        .bottom(px(12.))
        .flex()
        .items_end()
        .justify_between()
        .child(div().flex_1().flex().items_end().child(controls));
    if !ui.readonly {
        row = row.child(toolbar(view, canvas, ui, p, cx)).child(div().flex_1());
    }
    row
}

fn toolbar(
    _view: &DrawingView,
    canvas: &Entity<DrawingCanvas>,
    ui: &drawing::editor::EditorUi,
    p: ::ui::Colors,
    cx: &mut Context<DrawingView>,
) -> impl IntoElement {
    let mut bar = panel(p).flex().flex_wrap().justify_center().gap(px(2.)).p(px(4.));
    for (tool, label, key, icon) in TOOLS {
        let canvas = canvas.clone();
        let tool = *tool;
        bar = bar.child(
            icon_button(
                SharedString::from(format!("drawing-tool-{}", tool.as_str())),
                icon,
                34.,
                16.,
                ui.tool == tool,
                false,
                format!("{label} {key}"),
                p,
            )
            .on_click(move |_, window, cx| act(&canvas, window, cx, |e| e.set_tool(tool, None))),
        );
    }
    // Geo shapes: the last kind, with a menu of all nineteen.
    let geo = ui.style.geo;
    let set_geo = canvas.clone();
    let geo_menu = canvas.clone();
    bar = bar.child(
        div()
            .flex()
            .items_center()
            .child(
                icon_button(
                    "drawing-tool-geo",
                    geo_icon(geo),
                    34.,
                    16.,
                    ui.tool == Tool::Geo,
                    false,
                    format!("{} R", title(geo.as_str())),
                    p,
                )
                .on_click(move |_, window, cx| act(&set_geo, window, cx, |e| e.set_tool(Tool::Geo, None))),
            )
            .child(::ui::Button::new("drawing-geo-menu").icon("chevron-down").quiet().xsmall().dropdown_menu(move |mut menu, _, _| {
                for kind in GeoKind::ALL {
                    let canvas = geo_menu.clone();
                    let kind = *kind;
                    menu = menu.item(
                        PopupMenuItem::new(title(kind.as_str()))
                            .icon(Icon::empty().path(SharedString::from(format!("icons/{}.svg", geo_icon(kind)))))
                            .checked(geo == kind)
                            .on_click(move |_, window, cx| act(&canvas, window, cx, |e| e.set_tool(Tool::Geo, Some(kind)))),
                    );
                }
                menu
            })),
    );
    let extra = MORE_TOOLS.iter().find(|(tool, ..)| *tool == ui.tool);
    let more = canvas.clone();
    let this = cx.entity();
    let more_menu = move |mut menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        for (tool, label, key, icon) in MORE_TOOLS {
            let canvas = more.clone();
            let tool = *tool;
            menu = menu.item(
                PopupMenuItem::new(format!("{label}  {key}"))
                    .icon(Icon::empty().path(SharedString::from(format!("icons/{icon}.svg"))))
                    .on_click(move |_, window, cx| act(&canvas, window, cx, |e| e.set_tool(tool, None))),
            );
        }
        let this = this.clone();
        menu.item(
            PopupMenuItem::new("Image…")
                .icon(Icon::empty().path("icons/image-plus.svg"))
                .on_click(move |_, _, cx| this.update(cx, |view, cx| view.insert_image(cx))),
        )
    };
    match extra {
        Some((tool, label, key, icon)) => {
            let canvas = canvas.clone();
            let tool = *tool;
            bar = bar.child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        icon_button("drawing-tool-extra", icon, 34., 16., true, false, format!("{label} {key}"), p)
                            .on_click(move |_, window, cx| act(&canvas, window, cx, |e| e.set_tool(tool, None))),
                    )
                    .child(::ui::Button::new("drawing-more-menu").icon("chevron-down").quiet().xsmall().dropdown_menu(more_menu)),
            );
        }
        None => bar = bar.child(::ui::Button::new("drawing-more").icon("plus").quiet().large().dropdown_menu(more_menu)),
    }
    let insert = cx.entity();
    bar = bar.child(
        icon_button("drawing-insert-image", "image-plus", 34., 16., false, false, "Insert image".into(), p)
            .on_click(move |_, _, cx| insert.update(cx, |view, cx| view.insert_image(cx))),
    );
    if ui.tool_lock {
        bar = bar.child(div().w(px(22.)).flex().justify_center().child(::ui::Icon::new("lock").size_px(px(13.)).color(p.accent)));
    }
    bar
}

/// One row of style choices.
fn choice<T: Copy + PartialEq + 'static>(
    id: &str,
    options: &[T],
    value: T,
    columns: usize,
    p: ::ui::Colors,
    name: impl Fn(T) -> String,
    render: impl Fn(T) -> AnyElement,
    apply: impl Fn(T) -> StylePatch + 'static,
    canvas: &Entity<DrawingCanvas>,
) -> impl IntoElement {
    let apply = std::rc::Rc::new(apply);
    // The panel's inner width: 176 less padding and borders.
    let width = (158.0 / columns as f32 - 0.5).floor();
    div().flex().flex_wrap().children(options.iter().enumerate().map(|(i, option)| {
        let (canvas, apply, option) = (canvas.clone(), apply.clone(), *option);
        let selected = option == value;
        let tip = name(option);
        let mut button = div()
            .id(SharedString::from(format!("{id}-{i}")))
            .w(px(width))
            .h(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .child(render(option))
            .rounded(px(6.))
            .cursor_pointer()
            .tooltip(move |window, cx| ::ui::Tip::new(tip.clone()).build(window, cx))
            .on_click(move |_, window, cx| {
                let patch = apply(option);
                act(&canvas, window, cx, |e| e.set_style(patch));
            });
        if selected {
            button = button.bg(p.accent.opacity(0.2)).border_1().border_color(p.accent.opacity(0.55));
        } else {
            button = button.hover(move |s| s.bg(p.hover));
        }
        button
    }))
}

fn style_panel(canvas: &Entity<DrawingCanvas>, ui: &drawing::editor::EditorUi, p: ::ui::Colors) -> impl IntoElement {
    let style = ui.style;
    let show = |key: StyleKey| ui.styles.contains(&key);
    let count = ui.selection.len();
    let mut panel = panel(p).absolute().top(px(12.)).right(px(12.)).w(px(176.)).p(px(8.)).flex().flex_col().gap(px(8.));
    let rule = || div().h(px(1.)).bg(p.border);
    if show(StyleKey::Color) {
        panel = panel.child(choice(
            "drawing-color",
            DrawColor::ALL,
            style.color,
            4,
            p,
            |c| title(c.as_str()),
            |c| div().size(px(18.)).rounded_full().bg(ink(c)).into_any_element(),
            |color| StylePatch { color: Some(color), ..Default::default() },
            canvas,
        ));
    }
    if show(StyleKey::Opacity) {
        let steps: Vec<u8> = (1..=10).collect();
        let value = (style.opacity * 10.0).round() as u8;
        panel = panel.child(rule()).child(choice(
            "drawing-opacity",
            &steps,
            value,
            10,
            p,
            |s| format!("Opacity {}%", s as u32 * 10),
            move |s| div().w(px(10.)).h(px(10.)).rounded(px(2.)).bg(if s <= value { p.accent } else { p.border }).into_any_element(),
            |s| StylePatch { opacity: Some(s as f64 / 10.0), ..Default::default() },
            canvas,
        ));
    }
    if show(StyleKey::Fill) {
        let color = ink(style.color);
        panel = panel.child(rule()).child(choice(
            "drawing-fill",
            DrawFill::ALL,
            style.fill,
            4,
            p,
            |f| {
                match f {
                    DrawFill::None => "No fill",
                    DrawFill::Semi => "Tinted",
                    DrawFill::Solid => "Solid",
                    DrawFill::Pattern => "Pattern",
                }
                .into()
            },
            move |f| {
                let swatch = div().size(px(16.)).rounded(px(4.)).border_2().border_color(color);
                match f {
                    DrawFill::None => swatch,
                    DrawFill::Semi => swatch.bg(color.opacity(0.28)),
                    DrawFill::Solid => swatch.bg(color),
                    DrawFill::Pattern => {
                        swatch.flex().items_center().justify_center().child(::ui::Icon::new("hash").size_px(px(10.)).color(color))
                    }
                }
                .into_any_element()
            },
            |fill| StylePatch { fill: Some(fill), ..Default::default() },
            canvas,
        ));
    }
    if show(StyleKey::Dash) {
        let muted = p.muted_foreground;
        panel = panel.child(rule()).child(choice(
            "drawing-dash",
            DrawDash::ALL,
            style.dash,
            3,
            p,
            |d| {
                match d {
                    DrawDash::Draw => "Solid",
                    DrawDash::Dashed => "Dashed",
                    DrawDash::Dotted => "Dotted",
                }
                .into()
            },
            move |d| {
                let (parts, width) = match d {
                    DrawDash::Draw => (1, 18.),
                    DrawDash::Dashed => (3, 4.),
                    DrawDash::Dotted => (4, 2.5),
                };
                div()
                    .flex()
                    .gap(px(3.))
                    .children((0..parts).map(|_| div().w(px(width)).h(px(2.5)).rounded(px(1.)).bg(muted)))
                    .into_any_element()
            },
            |dash| StylePatch { dash: Some(dash), ..Default::default() },
            canvas,
        ));
    }
    if show(StyleKey::Size) {
        let text = p.muted_foreground;
        panel = panel.child(rule()).child(choice(
            "drawing-size",
            DrawSize::ALL,
            style.size,
            4,
            p,
            |s| {
                match s {
                    DrawSize::S => "Small",
                    DrawSize::M => "Medium",
                    DrawSize::L => "Large",
                    DrawSize::Xl => "Extra large",
                }
                .into()
            },
            move |s| {
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(text)
                    .child(s.as_str().to_uppercase())
                    .into_any_element()
            },
            |size| StylePatch { size: Some(size), ..Default::default() },
            canvas,
        ));
    }
    if show(StyleKey::Geo) && count > 0 {
        let muted = p.muted_foreground;
        panel = panel.child(rule()).child(choice(
            "drawing-geo",
            GeoKind::ALL,
            style.geo,
            5,
            p,
            |g| title(g.as_str()),
            move |g| ::ui::Icon::new(geo_icon(g)).color(muted).into_any_element(),
            |geo| StylePatch { geo: Some(geo), ..Default::default() },
            canvas,
        ));
    }
    if show(StyleKey::Font) {
        let text = p.muted_foreground;
        panel = panel.child(rule()).child(choice(
            "drawing-font",
            DrawFont::ALL,
            style.font,
            4,
            p,
            |f| {
                match f {
                    DrawFont::Draw => "Hand-drawn",
                    DrawFont::Sans => "Sans serif",
                    DrawFont::Serif => "Serif",
                    DrawFont::Mono => "Monospace",
                }
                .into()
            },
            move |f| {
                let family = match f {
                    DrawFont::Draw => "Shantell Sans",
                    DrawFont::Sans => "Inter",
                    DrawFont::Serif => "New York",
                    DrawFont::Mono => "Menlo",
                };
                div().text_size(px(15.)).font_family(family).text_color(text).child("Aa").into_any_element()
            },
            |font| StylePatch { font: Some(font), ..Default::default() },
            canvas,
        ));
    }
    if show(StyleKey::Align) {
        let muted = p.muted_foreground;
        panel = panel.child(rule()).child(choice(
            "drawing-align",
            TextAlign::ALL,
            style.align,
            3,
            p,
            |a| {
                match a {
                    TextAlign::Start => "Align start",
                    TextAlign::Middle => "Align middle",
                    TextAlign::End => "Align end",
                }
                .into()
            },
            move |a| {
                ::ui::Icon::new(match a {
                    TextAlign::Start => "text-align-start",
                    TextAlign::Middle => "text-align-center",
                    TextAlign::End => "text-align-end",
                })
                .color(muted)
                .into_any_element()
            },
            |align| StylePatch { align: Some(align), ..Default::default() },
            canvas,
        ));
    }
    if show(StyleKey::VerticalAlign) {
        let muted = p.muted_foreground;
        panel = panel.child(rule()).child(choice(
            "drawing-valign",
            TextAlign::ALL,
            style.vertical_align,
            3,
            p,
            |a| {
                match a {
                    TextAlign::Start => "Top",
                    TextAlign::Middle => "Middle",
                    TextAlign::End => "Bottom",
                }
                .into()
            },
            move |a| {
                ::ui::Icon::new(match a {
                    TextAlign::Start => "align-vertical-justify-start",
                    TextAlign::Middle => "align-vertical-justify-center",
                    TextAlign::End => "align-vertical-justify-end",
                })
                .color(muted)
                .into_any_element()
            },
            |vertical_align| StylePatch { vertical_align: Some(vertical_align), ..Default::default() },
            canvas,
        ));
    }
    if show(StyleKey::StartHead) {
        let muted = p.muted_foreground;
        let glyph = |h: Arrowhead| match h {
            Arrowhead::None => "—",
            Arrowhead::Arrow => "→",
            Arrowhead::Triangle => "▶",
            Arrowhead::Square => "■",
            Arrowhead::Dot => "●",
            Arrowhead::Diamond => "◆",
            Arrowhead::Bar => "⊢",
        };
        panel = panel
            .child(rule())
            .child(choice(
                "drawing-start-head",
                Arrowhead::ALL,
                style.start_head,
                7,
                p,
                |h| format!("Start: {}", title(h.as_str())),
                move |h| div().text_size(px(11.)).text_color(muted).child(glyph(h)).into_any_element(),
                |head| StylePatch { start_head: Some(head), ..Default::default() },
                canvas,
            ))
            .child(choice(
                "drawing-end-head",
                Arrowhead::ALL,
                style.end_head,
                7,
                p,
                |h| format!("End: {}", title(h.as_str())),
                move |h| div().text_size(px(11.)).text_color(muted).child(glyph(h)).into_any_element(),
                |head| StylePatch { end_head: Some(head), ..Default::default() },
                canvas,
            ));
    }
    if show(StyleKey::Spline) {
        let muted = p.muted_foreground;
        panel = panel.child(rule()).child(choice(
            "drawing-spline",
            &[Spline::Line, Spline::Cubic],
            style.spline,
            2,
            p,
            |s| if s == Spline::Line { "Straight segments".into() } else { "Smooth curve".into() },
            move |s| ::ui::Icon::new(if s == Spline::Line { "minus" } else { "spline" }).color(muted).into_any_element(),
            |spline| StylePatch { spline: Some(spline), ..Default::default() },
            canvas,
        ));
    }
    let action = |id: &'static str, icon: &'static str, tip: &'static str, disabled: bool, f: fn(&mut drawing::editor::Editor)| {
        let canvas = canvas.clone();
        icon_button(id, icon, 28., 16., false, disabled, tip.into(), p).on_click(move |_, window, cx| act(&canvas, window, cx, f))
    };
    if count > 1 {
        panel = panel.child(rule()).child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(2.))
                .child(action("drawing-align-left", "align-start-vertical", "Align left ⌥A", false, |e| e.align(Align::Left)))
                .child(action("drawing-align-center", "align-center-vertical", "Align center ⌥H", false, |e| e.align(Align::CenterX)))
                .child(action("drawing-align-right", "align-end-vertical", "Align right ⌥D", false, |e| e.align(Align::Right)))
                .child(action("drawing-distribute-x", "align-horizontal-distribute-center", "Distribute horizontally", count < 3, |e| {
                    e.distribute(Axis::X)
                }))
                .child(action("drawing-align-top", "align-start-horizontal", "Align top ⌥W", false, |e| e.align(Align::Top)))
                .child(action("drawing-align-middle", "align-center-horizontal", "Align middle ⌥V", false, |e| e.align(Align::CenterY)))
                .child(action("drawing-align-bottom", "align-end-horizontal", "Align bottom ⌥S", false, |e| e.align(Align::Bottom)))
                .child(action("drawing-distribute-y", "align-vertical-distribute-center", "Distribute vertically", count < 3, |e| {
                    e.distribute(Axis::Y)
                })),
        );
    }
    if count > 0 {
        panel = panel.child(rule()).child(
            div()
                .flex()
                .justify_end()
                .gap(px(2.))
                .child(action("drawing-flip-h", "flip-horizontal-2", "Flip horizontal ⇧H", false, |e| e.flip(Axis::X)))
                .child(action("drawing-flip-v", "flip-vertical-2", "Flip vertical ⇧V", false, |e| e.flip(Axis::Y)))
                .child(action("drawing-duplicate", "copy-plus", "Duplicate ⌘D", false, |e| e.duplicate_selection()))
                .child(action("drawing-delete", "trash", "Delete ⌫", false, |e| e.delete_selection())),
        );
    }
    panel.id("drawing-styles").occlude()
}

fn item(
    label: &str,
    shortcut: &str,
    disabled: bool,
    canvas: &Entity<DrawingCanvas>,
    f: impl Fn(&mut drawing::editor::Editor) + 'static,
) -> PopupMenuItem {
    let canvas = canvas.clone();
    let text = if shortcut.is_empty() { label.to_owned() } else { format!("{label}    {shortcut}") };
    PopupMenuItem::new(text).disabled(disabled).on_click(move |_, window, cx| act(&canvas, window, cx, &f))
}

fn check(label: &str, shortcut: &str, checked: bool, canvas: &Entity<DrawingCanvas>, toggle: Toggle) -> PopupMenuItem {
    item(label, shortcut, false, canvas, move |e| e.toggle(toggle)).checked(checked)
}

fn selection_items(menu: PopupMenu, ui: &drawing::editor::EditorUi, canvas: &Entity<DrawingCanvas>) -> PopupMenu {
    let count = ui.selection.len();
    let grouped = ui.grouped && count > 0;
    menu.item(item("Duplicate", "⌘D", count == 0, canvas, |e| e.duplicate_selection()))
        .item(if grouped {
            item("Ungroup", "⇧⌘G", count == 0, canvas, |e| e.ungroup())
        } else {
            item("Group", "⌘G", count < 2, canvas, |e| e.group())
        })
        .item(item(if ui.locked { "Unlock" } else { "Lock" }, "⇧L", count == 0, canvas, |e| e.toggle_lock()))
        .item(item("Flip horizontal", "⇧H", count == 0, canvas, |e| e.flip(Axis::X)))
        .item(item("Flip vertical", "⇧V", count == 0, canvas, |e| e.flip(Axis::Y)))
}

fn link_items(mut menu: PopupMenu, view: &Entity<DrawingView>, canvas: &Entity<DrawingCanvas>, cx: &App) -> PopupMenu {
    let editor = &canvas.read(cx).editor;
    let link = editor.selection().first().and_then(|id| editor.store().get(id)).and_then(|s| s.link.clone());
    let count = editor.selection().len();
    let view = view.clone();
    let current = link.clone().map(|l| l.trim_start_matches("[[").trim_end_matches("]]").to_owned()).unwrap_or_default();
    menu = menu.item(PopupMenuItem::new(if link.is_some() { "Edit link…" } else { "Add link…" }).disabled(count == 0).on_click(
        move |_, window, cx| {
            let value = current.clone();
            view.update(cx, |view, cx| view.edit_link(value, window, cx));
        },
    ));
    if link.is_some() {
        menu = menu.item(item("Remove link", "", false, canvas, |e| e.set_link(None)));
    }
    menu
}

fn export_items(menu: PopupMenu, view: &Entity<DrawingView>, empty: bool, all: bool) -> PopupMenu {
    let export = |label: &'static str, kind: super::Export| {
        let view = view.clone();
        PopupMenuItem::new(label).disabled(empty).on_click(move |_, _, cx| view.update(cx, |view, cx| view.export(kind, cx)))
    };
    let menu = menu.item(export("Copy as PNG", super::Export::CopyPng)).item(export("Copy as SVG", super::Export::CopySvg));
    if all {
        menu.item(export("Export as PNG…", super::Export::SavePng)).item(export("Export as SVG…", super::Export::SaveSvg))
    } else {
        menu
    }
}

fn main_menu(menu: PopupMenu, view: &Entity<DrawingView>, canvas: &Entity<DrawingCanvas>, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let ui = canvas.read(cx).editor.ui().clone();
    let readonly = ui.readonly;
    let count = ui.selection.len();
    let mut menu = menu
        .item(item("Undo", "⌘Z", !ui.can_undo || readonly, canvas, |e| e.undo()))
        .item(item("Redo", "⇧⌘Z", !ui.can_redo || readonly, canvas, |e| e.redo()))
        .separator()
        .item(item("Select all", "⌘A", readonly, canvas, |e| e.select_all()))
        .item(item("Delete", "⌫", count == 0 || readonly, canvas, |e| e.delete_selection()));
    if !readonly {
        menu = selection_items(menu, &ui, canvas);
        menu = link_items(menu, view, canvas, cx);
    }
    let insert = view.clone();
    let shortcuts = view.clone();
    menu = menu
        .item(item("Unlock all", "", readonly, canvas, |e| e.unlock_all()))
        .separator()
        .item(
            PopupMenuItem::new("Insert image…")
                .disabled(readonly)
                .on_click(move |_, _, cx| insert.update(cx, |view, cx| view.insert_image(cx))),
        )
        .separator()
        .item(item("Zoom to fit", "⇧1", false, canvas, |e| e.zoom_to_fit(true)))
        .item(item("Zoom to selection", "⇧2", count == 0, canvas, |e| e.zoom_to_selection()))
        .item(item("Zoom to 100%", "⇧0", false, canvas, |e| e.reset_zoom()))
        .separator()
        .item(check("Show grid", "⌘'", ui.grid, canvas, Toggle::Grid))
        .item(check("Always snap", "", ui.snap, canvas, Toggle::Snap))
        .item(check("Tool lock", "Q", ui.tool_lock, canvas, Toggle::ToolLock))
        .separator();
    export_items(menu, view, ui.empty, true).separator().item(PopupMenuItem::new("Keyboard shortcuts    ?").on_click(move |_, _, cx| {
        shortcuts.update(cx, |view, cx| {
            view.shortcuts = true;
            cx.notify();
        })
    }))
}

fn page_menu(mut menu: PopupMenu, view: &Entity<DrawingView>, canvas: &Entity<DrawingCanvas>, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let ui = canvas.read(cx).editor.ui().clone();
    for page in &ui.pages {
        let id = page.id.clone();
        menu = menu.item(item(&page.name, "", false, canvas, move |e| e.set_page(&id)).checked(page.id == ui.page));
    }
    if ui.readonly {
        return menu;
    }
    let current = ui.page.clone();
    let name = ui.pages.iter().find(|p| p.id == current).map(|p| p.name.clone()).unwrap_or_default();
    let rename = view.clone();
    let delete = current.clone();
    menu.separator()
        .item(item("New page", "", false, canvas, |e| e.add_page()))
        .item(PopupMenuItem::new("Rename page…").on_click(move |_, window, cx| {
            let (id, name) = (current.clone(), name.clone());
            rename.update(cx, |view, cx| view.rename_page(id, name, window, cx));
        }))
        .item(item("Delete page", "", ui.pages.len() < 2, canvas, move |e| e.delete_page(&delete)))
}

fn context_menu(menu: PopupMenu, view: &Entity<DrawingView>, canvas: &Entity<DrawingCanvas>, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let ui = canvas.read(cx).editor.ui().clone();
    if ui.readonly {
        return menu;
    }
    let count = ui.selection.len();
    if count == 0 {
        let insert = view.clone();
        let menu = menu
            .item(item("Select all", "⌘A", false, canvas, |e| e.select_all()))
            .item(PopupMenuItem::new("Insert image…").on_click(move |_, _, cx| insert.update(cx, |view, cx| view.insert_image(cx))))
            .item(item("Zoom to fit", "⇧1", false, canvas, |e| e.zoom_to_fit(true)))
            .item(check("Show grid", "⌘'", ui.grid, canvas, Toggle::Grid))
            .separator();
        return export_items(menu, view, ui.empty, false);
    }
    let (cut, copy) = (canvas.clone(), canvas.clone());
    let mut menu = menu
        .item(PopupMenuItem::new("Cut    ⌘X").on_click(move |_, window, cx| {
            let text = cut.update(cx, |c, _| c.editor.copy());
            super::clipboard::write(&text, cx);
            act(&cut, window, cx, |e| e.delete_selection());
        }))
        .item(PopupMenuItem::new("Copy    ⌘C").on_click(move |_, _, cx| {
            let text = copy.update(cx, |c, _| c.editor.copy());
            super::clipboard::write(&text, cx);
        }));
    menu = selection_items(menu, &ui, canvas);
    menu = link_items(menu, view, canvas, cx)
        .separator()
        .item(item("Bring to front", "⇧]", false, canvas, |e| e.reorder_selection(Reorder::Front)))
        .item(item("Bring forward", "]", false, canvas, |e| e.reorder_selection(Reorder::Forward)))
        .item(item("Send backward", "[", false, canvas, |e| e.reorder_selection(Reorder::Backward)))
        .item(item("Send to back", "⇧[", false, canvas, |e| e.reorder_selection(Reorder::Back)));
    if count > 1 {
        menu = menu
            .separator()
            .item(item("Align left", "⌥A", false, canvas, |e| e.align(Align::Left)))
            .item(item("Align center", "⌥H", false, canvas, |e| e.align(Align::CenterX)))
            .item(item("Align right", "⌥D", false, canvas, |e| e.align(Align::Right)))
            .item(item("Align top", "⌥W", false, canvas, |e| e.align(Align::Top)))
            .item(item("Align middle", "⌥V", false, canvas, |e| e.align(Align::CenterY)))
            .item(item("Align bottom", "⌥S", false, canvas, |e| e.align(Align::Bottom)))
            .item(item("Distribute horizontally", "", count < 3, canvas, |e| e.distribute(Axis::X)))
            .item(item("Distribute vertically", "", count < 3, canvas, |e| e.distribute(Axis::Y)));
    }
    if ui.pages.len() > 1 {
        menu = menu.separator();
        for page in ui.pages.iter().filter(|p| p.id != ui.page) {
            let id = page.id.clone();
            menu = menu.item(item(&format!("Move to {}", page.name), "", false, canvas, move |e| e.move_selection_to_page(&id)));
        }
    }
    menu = export_items(menu.separator(), view, ui.empty, false)
        .item(item("Zoom to selection", "⇧2", false, canvas, |e| e.zoom_to_selection()));
    menu.separator().item(item("Delete", "⌫", false, canvas, |e| e.delete_selection()))
}

fn link_editor(view: &Entity<DrawingView>, canvas: &Entity<DrawingCanvas>, input: Entity<InputState>, p: ::ui::Colors) -> impl IntoElement {
    let (save, canvas) = (view.clone(), canvas.clone());
    let save_input = input.clone();
    panel(p)
        .absolute()
        .bottom(px(72.))
        .left(px(12.))
        .right(px(12.))
        .mx_auto()
        .max_w(px(460.))
        .p(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(::ui::TextField::new(&input).leading_icon("link").small().flex_1())
        .child(::ui::Button::new("drawing-link-save").label("Save").primary().small().on_click(move |_, window, cx| {
            let value = save_input.read(cx).value().to_string();
            act(&canvas, window, cx, |e| e.set_link(Some(&value)));
            save.update(cx, |view, cx| {
                view.linking = None;
                cx.notify();
            });
        }))
}

const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Tools",
        &[
            ("Select", "V"),
            ("Hand", "H / Space"),
            ("Draw", "D"),
            ("Highlighter", "⇧D"),
            ("Eraser", "E"),
            ("Arrow", "A"),
            ("Line", "L"),
            ("Text", "T"),
            ("Note", "N"),
            ("Rectangle", "R"),
            ("Ellipse", "O"),
            ("Shape (last)", "G"),
            ("Frame", "F"),
            ("Laser pointer", "K"),
            ("Tool lock", "Q"),
        ],
    ),
    (
        "Edit",
        &[
            ("Undo / Redo", "⌘Z / ⇧⌘Z"),
            ("Cut / Copy / Paste", "⌘X / ⌘C / ⌘V"),
            ("Duplicate", "⌘D (or ⌥-drag)"),
            ("Delete", "⌫"),
            ("Select all", "⌘A"),
            ("Edit text or label", "Enter / double-click"),
            ("Group / Ungroup", "⌘G / ⇧⌘G"),
            ("Lock", "⇧L"),
            ("Flip", "⇧H / ⇧V"),
            ("Nudge", "Arrows (⇧ ×10)"),
        ],
    ),
    (
        "Arrange",
        &[
            ("Bring forward / to front", "] / ⇧]"),
            ("Send backward / to back", "[ / ⇧["),
            ("Align left / center / right", "⌥A / ⌥H / ⌥D"),
            ("Align top / middle / bottom", "⌥W / ⌥V / ⌥S"),
        ],
    ),
    (
        "View",
        &[
            ("Zoom in / out", "⌘+ / ⌘−"),
            ("Zoom to fit", "⇧1"),
            ("Zoom to selection", "⇧2"),
            ("Zoom to 100%", "⇧0"),
            ("Grid", "⌘'"),
            ("Snap while dragging", "Hold ⌘"),
            ("Constrain angle / aspect", "Hold ⇧"),
            ("Create from center", "Hold ⌥"),
        ],
    ),
];

fn shortcuts(view: &Entity<DrawingView>, p: ::ui::Colors) -> impl IntoElement {
    let close = view.clone();
    let groups = div().flex().flex_wrap().gap(px(18.)).children(SHORTCUTS.iter().map(|(group, items)| {
        div().w(px(280.)).flex().flex_col().gap(px(4.)).child(::ui::SectionHeader::new(*group).overline()).children(items.iter().map(
            |(label, keys)| {
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .text_style(::ui::Type::Small)
                    .child(div().text_color(p.foreground).child(*label))
                    .child(div().text_color(p.muted_foreground).tabular_nums().child(*keys))
            },
        ))
    }));
    ::ui::Dialog::new("drawing-shortcuts")
        .title("Keyboard shortcuts")
        .width(px(640.))
        .open(true)
        .on_close(move |_, _, cx| {
            close.update(cx, |view, cx| {
                view.shortcuts = false;
                cx.notify();
            })
        })
        .child(groups)
}
