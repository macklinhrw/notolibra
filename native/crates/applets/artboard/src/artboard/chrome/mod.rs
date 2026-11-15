//! The board's floating chrome, as `ArtboardCanvas` draws it
//! (`src/artboard/ArtboardView.tsx`, `artboard.css`): the top bar (menu,
//! undo, redo, palette, mode chips), the zoom controls and the tool bar at
//! the foot, the inspector, the slideshow bar, the colour and pixel
//! readouts, the status line, the empty board's prompt, the
//! main, Organize and context menus, the command palette and the shortcuts.
//!
//! Every menu row, palette entry and shortcut comes from the action
//! registry (`artboard::actions`), so none can be missing from any of them.
//! A view of its own: the board redraws without rebuilding it, and it
//! rebuilds when something it shows changes (`BoardEvent::Ui`).

pub mod export;
mod palette;

use super::canvas::BoardCanvas;
use ::ui::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use artboard::actions::{ACTIONS, Action, Category, Mode, action, format_binding, shortcut};
use artboard::editor::{GridStyle, Readout, SlideOrder, Tool};
use artboard::model::{DrawColor, DrawDash, DrawSize, Item, Kind};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::Duration;

actions!(artboard, [PasteImages]);

/// Actions that only run from their keys (`section`'s exclusions).
const KEY_ONLY: [&str; 5] = ["exit-draw", "finish-crop", "slideshow-pause", "slideshow-stop", "eraser"];

pub(super) enum Dialog {
    Palette(Entity<palette::Palette>),
    Shortcuts,
}

pub struct BoardChrome {
    pub board: Entity<BoardCanvas>,
    status: Option<SharedString>,
    status_task: Option<Task<()>>,
    pub(super) dialog: Option<Dialog>,
    on_top: bool,
    window_opacity: f64,
    /// The zoom label last drawn, to rebuild only when it changes.
    zoom_label: i64,
}

impl BoardChrome {
    pub fn new(board: Entity<BoardCanvas>, _: &mut Context<Self>) -> Self {
        BoardChrome { board, status: None, status_task: None, dialog: None, on_top: false, window_opacity: 1., zoom_label: 100 }
    }

    /// The status line (`setStatus`): shown for 2.6 s.
    pub fn toast(&mut self, message: String, cx: &mut Context<Self>) {
        if message.is_empty() {
            return;
        }
        self.status = Some(message.into());
        self.status_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2600)).await;
            let _ = this.update(cx, |this, cx| {
                this.status = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn open_palette(&mut self, cx: &mut Context<Self>) {
        let board = self.board.clone();
        let chrome = cx.entity().downgrade();
        let palette = cx.new(|cx| palette::Palette::new(board, chrome, cx));
        self.dialog = Some(Dialog::Palette(palette));
        cx.notify();
    }

    pub fn open_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.dialog = Some(Dialog::Shortcuts);
        cx.notify();
    }

    pub fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog = None;
        let focus = self.board.read(cx).focus_handle().clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Keep on top (⇧⌘A) and window opacity (⇧⌘= / ⇧⌘−), for tracing over
    /// another app (`floatWindow`). Hidden runs only report them.
    pub fn float_window(&mut self, opacity: Option<f64>, cx: &mut Context<Self>) {
        match opacity {
            None => {
                self.on_top = !self.on_top;
                set_on_top(self.on_top);
                self.board.update(cx, |board, _| board.editor.set_on_top(self.on_top));
                let message = if self.on_top { "Window kept on top" } else { "Window no longer on top" };
                self.toast(message.into(), cx);
            }
            Some(delta) => {
                self.window_opacity = (self.window_opacity + delta).clamp(0.2, 1.);
                set_window_opacity(self.window_opacity);
                self.toast(format!("Window opacity {}%", (self.window_opacity * 100.).round()), cx);
            }
        }
    }

    fn run(&self, id: &str, cx: &mut App) {
        self.board.update(cx, |board, cx| {
            board.editor.run_by_id(id);
            board.changed(cx);
        });
    }

    /// A camera move: only the zoom label and what follows the camera redraw.
    pub fn camera_changed(&mut self, cx: &mut Context<Self>) {
        let editor = &self.board.read(cx).editor;
        let zoom = (editor.camera.z * 100.).round() as i64;
        if zoom != self.zoom_label || editor.readout().is_some() {
            cx.notify();
        }
    }
}

/// The app's key window (macOS), for keep-on-top and opacity.
#[cfg(target_os = "macos")]
fn with_key_window(f: impl FnOnce(*mut objc2::runtime::AnyObject)) {
    use objc2::{class, msg_send, runtime::AnyObject};
    // SAFETY: AppKit calls on the main thread; the window is only messaged
    // while AppKit holds it.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let window: *mut AnyObject = msg_send![app, keyWindow];
        if !window.is_null() {
            f(window);
        }
    }
}

fn set_on_top(on_top: bool) {
    #[cfg(target_os = "macos")]
    if !crate::app_clipboard::is_test() {
        with_key_window(|window| unsafe {
            use objc2::msg_send;
            // NSFloatingWindowLevel is 3, NSNormalWindowLevel 0.
            let _: () = msg_send![window, setLevel: if on_top { 3isize } else { 0isize }];
        });
    }
    let _ = on_top;
}

fn set_window_opacity(opacity: f64) {
    #[cfg(target_os = "macos")]
    if !crate::app_clipboard::is_test() {
        with_key_window(|window| unsafe {
            use objc2::msg_send;
            let _: () = msg_send![window, setAlphaValue: opacity];
        });
    }
    let _ = opacity;
}

/// `swatch`: a note colour, or the card for none.
pub fn note_fill(color: Option<DrawColor>, card: Hsla) -> Hsla {
    match color.and_then(|c| drawing::model::DrawColor::parse(c.as_str())) {
        Some(c) => hex(drawing::model::DARK_PALETTE.note(c)),
        None => card,
    }
}

pub fn ink_fill(color: DrawColor) -> Hsla {
    hex(drawing::model::DrawColor::parse(color.as_str()).map_or("#888888", |c| drawing::model::DARK_PALETTE.ink(c)))
}

pub fn hex(value: &str) -> Hsla {
    let c = canvas_core::raster::Rgba::parse(value).unwrap_or(canvas_core::raster::Rgba::rgb(128, 128, 128));
    Rgba { r: c.r as f32 / 255., g: c.g as f32 / 255., b: c.b as f32 / 255., a: c.a as f32 / 255. }.into()
}

/// A menu row from the registry: its label, its shortcut, checked and enabled as the board is now.
fn action_row(id: &'static str, label: Option<&'static str>, board: &Entity<BoardCanvas>, cx: &App) -> PopupMenuItem {
    let Some(action) = action(id) else { return PopupMenuItem::label(id) };
    let editor = &board.read(cx).editor;
    let enabled = editor.enabled(action);
    let checked = editor.checked(action);
    let keys = shortcut(action, true);
    let label = label.unwrap_or(action.label);
    let board = board.clone();
    let muted = ::ui::colors(cx).muted_foreground;
    PopupMenuItem::element(move |_, _| {
        h_flex()
            .w_full()
            .gap(px(16.))
            .justify_between()
            .child(label)
            .children(keys.clone().map(|keys| div().text_color(muted).text_size(px(11.)).child(keys)))
    })
    .checked(checked.unwrap_or(false))
    .disabled(!enabled)
    .on_click(move |_, _, cx| {
        board.update(cx, |board, cx| {
            board.editor.close_menu();
            board.editor.run_by_id(id);
            board.changed(cx);
        });
    })
}

/// A category's rows (`section`).
fn section(menu: PopupMenu, category: Category, skip: &[&str], board: &Entity<BoardCanvas>, cx: &App) -> PopupMenu {
    ACTIONS
        .iter()
        .filter(|a| a.category == category && !KEY_ONLY.contains(&a.id) && !skip.contains(&a.id))
        .fold(menu, |menu, a| menu.item(action_row(a.id, None, board, cx)))
}

fn grid_items(menu: PopupMenu, board: &Entity<BoardCanvas>, cx: &App) -> PopupMenu {
    let current = board.read(cx).editor.preferences().grid;
    let mut menu = menu;
    for (style, label) in [(GridStyle::None, "No grid"), (GridStyle::Lines, "Lines"), (GridStyle::Dots, "Dots")] {
        let board = board.clone();
        menu = menu.item(PopupMenuItem::new(label).checked(current == style).on_click(move |_, _, cx| {
            board.update(cx, |board, cx| {
                board.editor.set_grid_style(style);
                super::save_preferences(board.editor.preferences());
                board.changed(cx);
            });
        }));
    }
    menu.separator().item(action_row("grid-snap", None, board, cx)).item(action_row("item-snap", None, board, cx))
}

/// The main menu (`kind: 'main'`).
fn main_menu(menu: PopupMenu, board: Entity<BoardCanvas>, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let b = board.clone();
    let mut menu = menu.item(action_row("undo", None, &board, cx)).item(action_row("redo", None, &board, cx)).separator();
    for (label, categories) in [
        ("Edit", &[Category::Edit][..]),
        ("Select", &[Category::Select]),
        ("Add", &[Category::Create]),
        ("Image", &[Category::Image]),
        ("Arrange", &[Category::Arrange, Category::Align, Category::Normalize]),
    ] {
        let b = b.clone();
        let categories = categories.to_vec();
        menu = menu.submenu(label, window, cx, move |menu, _, cx| {
            let mut menu = menu;
            for (i, category) in categories.iter().enumerate() {
                if i > 0 {
                    menu = menu.separator();
                }
                menu = section(menu, *category, &[], &b, cx);
            }
            menu
        });
    }
    let view_board = b.clone();
    menu = menu.submenu("View", window, cx, move |menu, _, cx| section(menu, Category::View, &["grid-snap", "item-snap"], &view_board, cx));
    let grid_board = b.clone();
    menu = menu.submenu("Grid", window, cx, move |menu, _, cx| grid_items(menu, &grid_board, cx));
    let window_board = b.clone();
    menu = menu.submenu("Window", window, cx, move |menu, _, cx| section(menu, Category::Window, &[], &window_board, cx));
    menu.separator().item(action_row("palette", None, &board, cx)).item(action_row("shortcuts", None, &board, cx))
}

/// The Organize menu (`kind: 'organize'`).
fn organize_menu(menu: PopupMenu, board: Entity<BoardCanvas>, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let count = board.read(cx).editor.selection().len();
    let note = if count > 0 { format!("{count} selected") } else { "Everything on the board".to_owned() };
    let menu = section(menu.label(note), Category::Arrange, &[], &board, cx).separator();
    let menu = section(menu, Category::Align, &[], &board, cx).separator();
    section(menu, Category::Normalize, &[], &board, cx)
}

/// The context menu (`kind: 'context'`): the selection's commands, or the board's.
pub fn context_menu(menu: PopupMenu, board: Entity<BoardCanvas>, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let state = board.read(cx).editor.action_state();
    let row = |id: &'static str, cx: &App| action_row(id, None, &board, cx);
    let mut menu = menu;
    if state.selection > 0 {
        menu = menu.item(row("cut", cx)).item(row("copy", cx)).item(row("duplicate", cx)).separator();
        if state.notes == 1 && state.selection == 1 {
            menu = menu.item(row("edit-note", cx));
        }
        menu = menu.item(row("group", cx));
        if state.groups > 0 {
            menu = menu.item(row("ungroup", cx));
        }
        menu = menu.item(row("lock", cx)).item(row("front", cx)).item(row("back", cx));
        if state.images > 0 {
            menu = menu.separator().item(row("crop", cx));
            if state.cropped > 0 {
                menu = menu.item(row("reset-crop", cx));
            }
            menu = menu
                .item(row("grayscale", cx))
                .item(row("pixelated", cx))
                .item(row("flip-x", cx))
                .item(row("flip-y", cx))
                .item(row("reset-transform", cx));
            if state.images == 1 {
                menu = menu.item(row("open-source", cx));
            }
        }
        menu = menu.separator();
        for (label, category) in [("Arrange", Category::Arrange), ("Align", Category::Align), ("Normalize", Category::Normalize)] {
            let b = board.clone();
            menu = menu.submenu(label, window, cx, move |menu, _, cx| section(menu, category, &[], &b, cx));
        }
        menu.separator()
            .item(row("focus", cx))
            .item(action_row("copy-png", Some("Copy selection as PNG"), &board, cx))
            .separator()
            .item(row("delete", cx))
    } else {
        menu = menu
            .item(row("note", cx))
            .item(row("insert-images", cx))
            .item(row("draw", cx))
            .separator()
            .item(row("select-all", cx))
            .item(row("unlock-all", cx))
            .separator();
        let b = board.clone();
        menu = menu.submenu("Arrange", window, cx, move |menu, _, cx| section(menu, Category::Arrange, &[], &b, cx));
        menu = menu.item(row("fit", cx)).item(row("slideshow", cx));
        let b = board.clone();
        menu.submenu("Grid", window, cx, move |menu, _, cx| grid_items(menu, &b, cx))
            .separator()
            .item(row("copy-png", cx))
            .item(row("export-png", cx))
    }
}

/// `.artboard-topbar` and friends: a floating panel.
fn panel(cx: &App) -> Div {
    let colors = ::ui::colors(cx);
    div().occlude().bg(colors.surface).border_1().border_color(colors.border).rounded(px(10.)).shadow(vec![BoxShadow {
        color: hsla(0., 0., 0., 0.28),
        offset: point(px(0.), px(6.)),
        blur_radius: px(20.),
        spread_radius: px(0.),
        inset: false,
    }])
}

/// An icon button with its tooltip: the label and the action's shortcut;
/// pressed tools are filled in the accent.
fn tool_button(
    id: &'static str,
    icon: &str,
    label: &str,
    keys: Option<String>,
    pressed: bool,
    disabled: bool,
    size: f32,
    _: &App,
) -> ::ui::Button {
    let tip = ::ui::Tip::new(label.to_owned()).when_some(keys, |tip, keys| tip.shortcut(keys));
    // `.artboard-glyph`: grayscale and pixel sampling are labelled, not drawn.
    let glyph = match id {
        "grayscale" => Some("B/W"),
        "pixelated" => Some("px"),
        _ => None,
    };
    let button = ::ui::Button::new(id).quiet().when(size >= 34., |b| b.large());
    let button = match glyph {
        Some(glyph) => button.child(div().text_size(px(10.)).font_weight(FontWeight::BOLD).line_height(px(10.)).child(glyph)),
        None => button.icon(icon),
    };
    button.when(pressed, |b| b.primary()).tooltip_with(tip).disabled(disabled)
}

fn keys_of(id: &str) -> Option<String> {
    action(id).and_then(|a| shortcut(a, true))
}

impl BoardChrome {
    fn topbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let editor = &self.board.read(cx).editor;
        let state = editor.action_state();
        let mode = editor.mode();
        let readonly = editor.readonly();
        let hold = editor.hold();
        let colors = ::ui::colors(cx);
        let board = self.board.clone();
        let chip = |label: &'static str, id: &'static str, quiet: bool, board: Entity<BoardCanvas>| {
            div()
                .id(label)
                .h(px(24.))
                .px(px(9.))
                .ml(px(4.))
                .rounded(px(12.))
                .flex()
                .items_center()
                .text_size(px(12.))
                .whitespace_nowrap()
                .text_color(if quiet { colors.muted_foreground } else { colors.accent_foreground })
                .bg(if quiet { colors.hover } else { colors.accent })
                .child(label)
                .when(!id.is_empty(), |this| {
                    this.cursor_pointer().on_click(move |_, _, cx| {
                        board.update(cx, |board, cx| {
                            board.editor.run_by_id(id);
                            board.changed(cx);
                        })
                    })
                })
        };
        panel(cx)
            .absolute()
            .top(px(12.))
            .left(px(12.))
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .child(tool_button("artboard-menu", "menu", "Menu", None, false, false, 28., cx).dropdown_menu({
                let board = board.clone();
                move |menu, window, cx| main_menu(menu, board.clone(), window, cx)
            }))
            .when(!readonly, |this| {
                this.child(
                    tool_button("artboard-undo", "undo-2", "Undo", keys_of("undo"), false, !state.can_undo, 28., cx)
                        .on_click(cx.listener(|this, _, _, cx| this.run("undo", cx))),
                )
                .child(
                    tool_button("artboard-redo", "redo-2", "Redo", keys_of("redo"), false, !state.can_redo, 28., cx)
                        .on_click(cx.listener(|this, _, _, cx| this.run("redo", cx))),
                )
            })
            .child(
                tool_button("artboard-palette", "command", "Command palette", keys_of("palette"), false, false, 28., cx)
                    .on_click(cx.listener(|this, _, _, cx| this.open_palette(cx))),
            )
            .when(mode == Mode::Crop, |this| this.child(chip("Cropping · Done", "finish-crop", false, board.clone())))
            .when(mode == Mode::Draw, |this| this.child(chip("Drawing · Done", "exit-draw", false, board.clone())))
            .when_some(hold, |this, hold| {
                let label = match hold {
                    "KeyZ" => "Zoom: drag left or right",
                    "KeyC" => "Crop: drag a region",
                    "KeyV" => "Drag to pan inside the crop (⇧ to zoom)",
                    "KeyS" => "Colour: click to copy",
                    _ => "Pixel coordinates: drag to measure",
                };
                this.child(chip(label, "", true, board.clone()))
            })
    }

    fn bottom(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let editor = &self.board.read(cx).editor;
        let state = editor.action_state();
        let tool = editor.tool();
        let mode = editor.mode();
        let readonly = editor.readonly();
        let zoom = (editor.camera.z * 100.).round() as i64;
        self.zoom_label = zoom;
        let colors = ::ui::colors(cx);
        let board = self.board.clone();
        let controls = panel(cx)
            .flex()
            .items_center()
            .gap(px(1.))
            .p(px(3.))
            .child(
                tool_button("artboard-zoom-out", "zoom-out", "Zoom out", keys_of("zoom-out"), false, false, 28., cx)
                    .on_click(cx.listener(|this, _, _, cx| this.run("zoom-out", cx))),
            )
            .child(
                div()
                    .id("artboard-zoom")
                    .min_w(px(48.))
                    .h(px(28.))
                    .px(px(6.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted_foreground)
                    .hover(|s| s.bg(colors.hover).text_color(colors.foreground))
                    .cursor_pointer()
                    .child(format!("{zoom}%"))
                    .on_click(cx.listener(|this, _, _, cx| this.run("zoom-reset", cx))),
            )
            .child(
                tool_button("artboard-zoom-in", "zoom-in", "Zoom in", keys_of("zoom-in"), false, false, 28., cx)
                    .on_click(cx.listener(|this, _, _, cx| this.run("zoom-in", cx))),
            )
            .child(
                tool_button("artboard-fit", "scan", "Fit everything", keys_of("fit"), false, false, 28., cx)
                    .on_click(cx.listener(|this, _, _, cx| this.run("fit", cx))),
            );
        let toolbar = (!readonly && mode != Mode::Slideshow).then(|| {
            panel(cx)
                .flex()
                .flex_wrap()
                .justify_center()
                .items_center()
                .gap(px(2.))
                .p(px(4.))
                .child(
                    tool_button(
                        "artboard-select",
                        "mouse-pointer-2",
                        "Select",
                        None,
                        tool == Tool::Select && mode != Mode::Crop,
                        false,
                        34.,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.board.update(cx, |board, cx| {
                            board.editor.set_tool(Tool::Select);
                            board.changed(cx);
                        })
                    })),
                )
                .child(tool_button("artboard-hand", "hand", "Pan", None, tool == Tool::Hand, false, 34., cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.board.update(cx, |board, cx| {
                            board.editor.set_tool(Tool::Hand);
                            board.changed(cx);
                        })
                    },
                )))
                .child(
                    tool_button("artboard-note", "sticky-note", "Add note", keys_of("note"), false, false, 34., cx)
                        .on_click(cx.listener(|this, _, _, cx| this.run("note", cx))),
                )
                .child(
                    tool_button("artboard-draw", "pencil", "Draw", keys_of("draw"), mode == Mode::Draw, false, 34., cx)
                        .on_click(cx.listener(|this, _, _, cx| this.run("draw", cx))),
                )
                .child(
                    tool_button("artboard-insert", "image-plus", "Insert images", keys_of("insert-images"), false, false, 34., cx)
                        .on_click(cx.listener(|this, _, _, cx| this.run("insert-images", cx))),
                )
                .child(div().w(px(1.)).h(px(20.)).mx(px(3.)).bg(colors.border))
                .child(tool_button("artboard-organize", "layout-grid", "Organize", None, false, false, 34., cx).dropdown_menu({
                    let board = board.clone();
                    move |menu, _, cx| organize_menu(menu, board.clone(), cx)
                }))
                .child(
                    tool_button("artboard-slideshow", "presentation", "Slideshow", keys_of("slideshow"), false, state.empty, 34., cx)
                        .on_click(cx.listener(|this, _, _, cx| this.run("slideshow", cx))),
                )
        });
        div()
            .absolute()
            .left(px(12.))
            .right(px(12.))
            .bottom(px(12.))
            .flex()
            .items_end()
            .child(div().flex_1().flex().justify_start().child(controls))
            .children(toolbar)
            .child(div().flex_1())
    }

    fn swatches(
        &self,
        value: Option<DrawColor>,
        none: bool,
        ink: bool,
        set: impl Fn(Option<DrawColor>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = ::ui::colors(cx);
        let set = std::rc::Rc::new(set);
        let options: Vec<Option<DrawColor>> = if none {
            std::iter::once(None).chain(DrawColor::ALL.iter().copied().map(Some)).collect()
        } else {
            DrawColor::ALL.iter().copied().map(Some).collect()
        };
        div()
            .grid()
            .grid_cols(7)
            .gap(px(3.))
            .children(options.into_iter().enumerate().map(move |(i, color)| {
                let fill = match (color, ink) {
                    (Some(color), true) => ink_fill(color),
                    (color, _) => note_fill(color, colors.surface),
                };
                let checked = value == color;
                let set = set.clone();
                div()
                    .id(("artboard-swatch", i))
                    .size(px(24.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(colors.hover))
                    .when(checked, |s| s.border_1().border_color(colors.accent))
                    .cursor_pointer()
                    .child(div().size(px(16.)).rounded_full().bg(fill).border_1().border_color(hsla(0., 0., 1., 0.18)))
                    .on_click(move |_, _, cx| set(color, cx))
            }))
            .into_any_element()
    }

    fn choice(&self, options: Vec<(&'static str, bool, Box<dyn Fn(&mut App)>)>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = ::ui::colors(cx);
        h_flex().gap(px(3.)).children(options.into_iter().enumerate().map(move |(i, (label, checked, run))| {
            div()
                .id(("artboard-choice", i))
                .flex_1()
                .min_w_0()
                .h(px(26.))
                .px(px(6.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if checked { colors.foreground } else { colors.muted_foreground })
                .when(checked, |s| s.bg(colors.accent.opacity(0.2)).border_1().border_color(colors.accent.opacity(0.55)))
                .hover(|s| s.bg(colors.hover).text_color(colors.foreground))
                .cursor_pointer()
                .child(label)
                .on_click(move |_, _, cx| run(cx))
        }))
    }

    fn check(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        run: impl Fn(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = ::ui::colors(cx);
        h_flex()
            .id(id)
            .gap(px(8.))
            .text_size(px(12.))
            .text_color(colors.foreground)
            .cursor_pointer()
            .child(
                div()
                    .size(px(14.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(if checked { colors.accent } else { colors.border })
                    .bg(if checked { colors.accent } else { transparent_black() })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |s| s.child(::ui::Icon::new("check").size_px(px(11.)).color(colors.accent_foreground))),
            )
            .child(label)
            .on_click(move |_, _, cx| run(cx))
            .into_any_element()
    }

    /// `Inspector`: the selection's properties and quick actions by kind, or the pen.
    fn inspector(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = &self.board.read(cx).editor;
        let mode = editor.mode();
        if editor.readonly() || mode == Mode::Slideshow || (editor.selection().is_empty() && mode != Mode::Draw) {
            return None;
        }
        let colors = *::ui::colors(cx);
        let state = editor.action_state();
        let tool = editor.tool();
        let pen = editor.preferences().pen;
        let selected: Vec<std::sync::Arc<Item>> = editor.selection().iter().filter_map(|id| editor.store.get(id)).collect();
        let notes: Vec<std::sync::Arc<Item>> = selected.iter().filter(|i| i.note().is_some()).cloned().collect();
        let groups: Vec<std::sync::Arc<Item>> = selected.iter().filter(|i| i.is_group()).cloned().collect();
        let opacity = editor.selection_opacity().unwrap_or(1.);
        let selection_len = editor.selection().len();
        let board = self.board.clone();
        let separator = || div().h(px(1.)).bg(colors.border);
        let mut body = v_flex().gap(px(8.));
        if mode == Mode::Draw {
            let b1 = board.clone();
            let b2 = board.clone();
            body = body.child(
                h_flex()
                    .gap(px(2.))
                    .child(tool_button("artboard-pen", "pencil", "Pen", keys_of("draw"), tool == Tool::Draw, false, 30., cx).on_click(
                        move |_, _, cx| {
                            b1.update(cx, |board, cx| {
                                board.editor.set_tool(Tool::Draw);
                                board.changed(cx);
                            })
                        },
                    ))
                    .child(
                        tool_button("artboard-eraser", "eraser", "Eraser", keys_of("eraser"), tool == Tool::Eraser, false, 30., cx)
                            .on_click(move |_, _, cx| {
                                b2.update(cx, |board, cx| {
                                    board.editor.set_tool(Tool::Eraser);
                                    board.changed(cx);
                                })
                            }),
                    ),
            );
            let set_pen = |board: Entity<BoardCanvas>, change: Box<dyn Fn(&mut artboard::editor::Preferences)>| {
                move |cx: &mut App| {
                    board.update(cx, |board, cx| {
                        let mut preferences = board.editor.preferences().clone();
                        change(&mut preferences);
                        board.editor.set_preferences(preferences);
                        super::save_preferences(board.editor.preferences());
                        board.changed(cx);
                    })
                }
            };
            let b = board.clone();
            body = body.child(separator()).child(self.swatches(
                Some(pen.color),
                false,
                true,
                move |color, cx| {
                    if let Some(color) = color {
                        set_pen(b.clone(), Box::new(move |p| p.pen.color = color))(cx)
                    }
                },
                cx,
            ));
            let sizes = [DrawSize::S, DrawSize::M, DrawSize::L, DrawSize::Xl]
                .into_iter()
                .map(|size| {
                    let run: Box<dyn Fn(&mut App)> = Box::new(set_pen(board.clone(), Box::new(move |p| p.pen.size = size)));
                    (
                        match size {
                            DrawSize::S => "S",
                            DrawSize::M => "M",
                            DrawSize::L => "L",
                            DrawSize::Xl => "XL",
                        },
                        pen.size == size,
                        run,
                    )
                })
                .collect();
            body = body.child(self.choice(sizes, cx));
            let dashes = [(DrawDash::Draw, "Solid"), (DrawDash::Dashed, "Dashed"), (DrawDash::Dotted, "Dotted")]
                .into_iter()
                .map(|(dash, label)| {
                    let run: Box<dyn Fn(&mut App)> = Box::new(set_pen(board.clone(), Box::new(move |p| p.pen.dash = dash)));
                    (label, pen.dash == dash, run)
                })
                .collect();
            body = body.child(self.choice(dashes, cx));
        } else {
            // One drag is one undo step: the value follows, then commits.
            let (b, c) = (board.clone(), board.clone());
            let slider = ::ui::Slider::new("artboard-opacity", opacity as f32)
                .range(0., 1.)
                .step(0.01)
                .flex_1()
                .w_auto()
                .on_change(move |value, _, cx| {
                    b.update(cx, |board, cx| {
                        board.editor.set_opacity(f64::from(*value), false);
                        board.changed(cx);
                    })
                })
                .on_commit(move |value, _, cx| {
                    c.update(cx, |board, cx| {
                        board.editor.set_opacity(f64::from(*value), false);
                        board.editor.commit_opacity();
                        board.changed(cx);
                    })
                });
            body = body.child(
                h_flex()
                    .gap(px(8.))
                    .text_size(px(11.))
                    .text_color(colors.muted_foreground)
                    .child("Opacity")
                    .child(slider)
                    .child(div().w(px(34.)).text_right().text_color(colors.foreground).child(format!("{}%", (opacity * 100.).round()))),
            );
            if state.images > 0 {
                let mut row = h_flex().flex_wrap().gap(px(2.));
                for (id, icon, label) in [
                    ("crop", "crop", "Crop"),
                    ("reset-crop", "square-dashed", "Reset crop"),
                    ("grayscale", "contrast", "Grayscale"),
                    ("pixelated", "grid-3x3", "Pixelated sampling"),
                    ("flip-x", "flip-horizontal-2", "Flip horizontally"),
                    ("flip-y", "flip-vertical-2", "Flip vertically"),
                    ("reset-transform", "rotate-ccw", "Reset transform"),
                    ("open-source", "folder-search", "Reveal image in Files"),
                ] {
                    if id == "open-source" && state.images != 1 {
                        continue;
                    }
                    let pressed = id == "crop" && mode == Mode::Crop;
                    let disabled = id == "reset-crop" && state.cropped == 0;
                    let b = board.clone();
                    row = row.child(tool_button(id, icon, label, keys_of(id), pressed, disabled, 30., cx).on_click(move |_, _, cx| {
                        b.update(cx, |board, cx| {
                            board.editor.run_by_id(id);
                            board.changed(cx);
                        })
                    }));
                }
                body = body.child(separator()).child(row);
            }
            if let Some(first) = notes.first().and_then(|n| n.note().cloned()) {
                let b = board.clone();
                body = body.child(separator()).child(self.swatches(
                    first.color,
                    true,
                    false,
                    move |color, cx| {
                        b.update(cx, |board, cx| {
                            board.editor.set_note_style(Some(color), None, None);
                            super::save_preferences(board.editor.preferences());
                            board.changed(cx);
                        })
                    },
                    cx,
                ));
                let (b1, b2) = (board.clone(), board.clone());
                body = body.child(self.choice(
                    vec![
                        (
                            "Comfortable",
                            !first.compact,
                            Box::new(move |cx: &mut App| {
                                b1.update(cx, |board, cx| {
                                    board.editor.set_note_style(None, Some(false), None);
                                    board.changed(cx);
                                })
                            }),
                        ),
                        (
                            "Compact",
                            first.compact,
                            Box::new(move |cx: &mut App| {
                                b2.update(cx, |board, cx| {
                                    board.editor.set_note_style(None, Some(true), None);
                                    board.changed(cx);
                                })
                            }),
                        ),
                    ],
                    cx,
                ));
                let b = board.clone();
                let fixed = first.fixed;
                body = body.child(self.check(
                    "artboard-auto-width",
                    "Auto width",
                    !fixed,
                    move |cx| {
                        b.update(cx, |board, cx| {
                            board.editor.set_note_style(None, None, Some(!fixed));
                            board.changed(cx);
                        })
                    },
                    cx,
                ));
            }
            if let Some(first) = groups.first().and_then(|g| g.group().cloned()) {
                let ids: Vec<String> = groups.iter().map(|g| g.id.clone()).collect();
                let b = board.clone();
                let ids2 = ids.clone();
                body = body.child(separator()).child(self.swatches(
                    first.color,
                    true,
                    false,
                    move |color, cx| {
                        b.update(cx, |board, cx| {
                            let items: Vec<Item> = ids2
                                .iter()
                                .filter_map(|id| board.editor.store.get(id))
                                .map(|g| {
                                    let mut next = (*g).clone();
                                    if let Kind::Group(group) = &mut next.kind {
                                        group.color = color;
                                    }
                                    next
                                })
                                .collect();
                            board.editor.store.batch(|store| store.put(items));
                            board.editor.store_changed();
                            board.changed(cx);
                        })
                    },
                    cx,
                ));
                let b = board.clone();
                let open = first.open;
                body = body.child(self.check(
                    "artboard-select-as-one",
                    "Select as one",
                    !open,
                    move |cx| {
                        b.update(cx, |board, cx| {
                            let items: Vec<Item> = ids
                                .iter()
                                .filter_map(|id| board.editor.store.get(id))
                                .map(|g| {
                                    let mut next = (*g).clone();
                                    if let Kind::Group(group) = &mut next.kind {
                                        group.open = !open;
                                    }
                                    next
                                })
                                .collect();
                            board.editor.store.batch(|store| store.put(items));
                            board.editor.store_changed();
                            board.changed(cx);
                        })
                    },
                    cx,
                ));
                if let Some(name) = first.name.clone() {
                    body = body.child(div().text_size(px(12.)).text_color(colors.muted_foreground).child(name));
                }
            }
            let ungroup = state.groups > 0 && selection_len == state.groups;
            let mut row = h_flex().flex_wrap().gap(px(2.));
            let entries: [(&'static str, &'static str, &'static str, bool); 6] = [
                (
                    if ungroup { "ungroup" } else { "group" },
                    if ungroup { "ungroup" } else { "group" },
                    if ungroup { "Ungroup" } else { "Group" },
                    selection_len < 2 && state.groups == 0,
                ),
                ("front", "arrow-up-to-line", "Bring to front", false),
                ("back", "arrow-down-to-line", "Send to back", false),
                ("arrange-optimal", "align-horizontal-justify-start", "Arrange optimally", selection_len < 2 && state.groups == 0),
                ("lock", "lock", "Lock", false),
                ("delete", "trash", "Delete", false),
            ];
            for (id, icon, label, disabled) in entries {
                let b = board.clone();
                row = row.child(tool_button(id, icon, label, keys_of(id), false, disabled, 30., cx).on_click(move |_, _, cx| {
                    b.update(cx, |board, cx| {
                        board.editor.run_by_id(id);
                        board.changed(cx);
                    })
                }));
            }
            body = body.child(separator()).child(row);
        }
        Some(panel(cx).absolute().top(px(12.)).right(px(12.)).w(px(212.)).p(px(8.)).child(body).into_any_element())
    }

    fn slideshow_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = &self.board.read(cx).editor;
        let slide = editor.slideshow()?.clone();
        let seconds = editor.preferences().slideshow_seconds;
        let order = editor.preferences().slideshow_order;
        let colors = ::ui::colors(cx);
        let board = self.board.clone();
        let step = |by: i32, board: Entity<BoardCanvas>| {
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                board.update(cx, |board, cx| {
                    board.editor.slideshow_step(by);
                    board.changed(cx);
                })
            }
        };
        let b = board.clone();
        let seconds_menu = {
            let b = board.clone();
            tool_button("artboard-slide-seconds", "timer", &format!("{seconds} s per image"), None, false, false, 30., cx).dropdown_menu(
                move |menu, _, _| {
                    [3., 5., 10., 20., 30., 60., 120.].into_iter().fold(menu, |menu, value| {
                        let b = b.clone();
                        menu.item(PopupMenuItem::new(format!("{value} s")).checked(seconds == value).on_click(move |_, _, cx| {
                            b.update(cx, |board, cx| {
                                board.editor.set_slideshow(Some(value), None);
                                super::save_preferences(board.editor.preferences());
                                board.changed(cx);
                            })
                        }))
                    })
                },
            )
        };
        let order_menu = {
            let b = board.clone();
            tool_button("artboard-slide-order", "shuffle", "Order", None, false, false, 30., cx).dropdown_menu(move |menu, _, _| {
                [(SlideOrder::Ordered, "In order"), (SlideOrder::Shuffle, "Shuffle"), (SlideOrder::Random, "Random")].into_iter().fold(
                    menu,
                    |menu, (value, label)| {
                        let b = b.clone();
                        menu.item(PopupMenuItem::new(label).checked(order == value).on_click(move |_, _, cx| {
                            b.update(cx, |board, cx| {
                                board.editor.set_slideshow(None, Some(value));
                                super::save_preferences(board.editor.preferences());
                                board.changed(cx);
                            })
                        }))
                    },
                )
            })
        };
        Some(
            panel(cx)
                .absolute()
                .bottom(px(14.))
                .left_1_2()
                .ml(px(-170.))
                .flex()
                .items_center()
                .gap(px(2.))
                .px(px(6.))
                .py(px(4.))
                .child(div().min_w(px(52.)).px(px(6.)).text_size(px(12.)).text_color(colors.muted_foreground).child(format!(
                    "{} / {}",
                    slide.index + 1,
                    slide.ids.len()
                )))
                .child(
                    tool_button("artboard-slide-previous", "chevron-left", "Previous image", Some("←".into()), false, false, 30., cx)
                        .on_click(step(-1, board.clone())),
                )
                .child(
                    tool_button(
                        "artboard-slide-play",
                        if slide.playing { "pause" } else { "play" },
                        if slide.playing { "Pause" } else { "Play" },
                        Some("Space".into()),
                        false,
                        false,
                        30.,
                        cx,
                    )
                    .on_click(move |_, _, cx| {
                        b.update(cx, |board, cx| {
                            board.editor.pause_slideshow();
                            board.changed(cx);
                        })
                    }),
                )
                .child(
                    tool_button("artboard-slide-next", "chevron-right", "Next image", Some("→".into()), false, false, 30., cx)
                        .on_click(step(1, board.clone())),
                )
                .child(seconds_menu)
                .child(order_menu)
                .child(
                    tool_button("artboard-slide-stop", "x", "Stop slideshow", Some("Esc".into()), false, false, 30., cx)
                        .on_click(cx.listener(|this, _, _, cx| this.run("slideshow-stop", cx))),
                )
                .into_any_element(),
        )
    }

    fn readout(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = &self.board.read(cx).editor;
        let readout = editor.readout()?.clone();
        let colors = ::ui::colors(cx);
        let chip = |x: f64, y: f64| {
            div()
                .absolute()
                .left(px((x + 16.) as f32))
                .top(px((y + 16.) as f32))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(9.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(colors.surface)
                .border_1()
                .border_color(colors.border)
                .text_size(px(11.))
                .text_color(colors.muted_foreground)
                .whitespace_nowrap()
        };
        Some(match readout {
            Readout::Color { x, y, rgba: Some(rgba), .. } => {
                let hex_text = format!("#{:02x}{:02x}{:02x}", rgba[0], rgba[1], rgba[2]);
                let (h, s, v) = hsv(rgba);
                chip(x, y)
                    .child(div().size(px(26.)).rounded(px(6.)).bg(Rgba {
                        r: rgba[0] as f32 / 255.,
                        g: rgba[1] as f32 / 255.,
                        b: rgba[2] as f32 / 255.,
                        a: 1.,
                    }))
                    .child(
                        v_flex()
                            .child(div().text_size(px(12.)).text_color(colors.foreground).child(hex_text))
                            .child(format!("RGB {}, {}, {}", rgba[0], rgba[1], rgba[2]))
                            .child(format!("HSV {h}°, {s}%, {v}%")),
                    )
                    .into_any_element()
            }
            Readout::Coords { x, y, pixel: Some(pixel), size, name } => chip(x, y)
                .child(
                    v_flex()
                        .child(div().text_size(px(12.)).text_color(colors.foreground).child(format!("{}, {}", pixel.x, pixel.y)))
                        .children(size.map(|(w, h)| format!("{w} × {h} px")))
                        .children(name),
                )
                .into_any_element(),
            Readout::Color { x, y, .. } | Readout::Coords { x, y, .. } => chip(x, y).child("Point at an image").into_any_element(),
        })
    }

    fn empty(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = &self.board.read(cx).editor;
        if !editor.store.is_empty() || editor.readonly() || editor.mode() != Mode::Board {
            return None;
        }
        let colors = ::ui::colors(cx);
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    v_flex()
                        .items_center()
                        .gap(px(10.))
                        .text_size(px(13.))
                        .text_color(colors.muted_foreground)
                        .child(div().text_size(px(15.)).text_color(colors.foreground).child("Drop, paste or insert images"))
                        .child(
                            h_flex()
                                .id("artboard-empty-insert")
                                .occlude()
                                .gap(px(6.))
                                .px(px(12.))
                                .py(px(7.))
                                .rounded(px(7.))
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.surface)
                                .text_color(colors.foreground)
                                .hover(|s| s.bg(colors.hover))
                                .cursor_pointer()
                                .child(::ui::Icon::new("image-plus").size_px(px(15.)).color(colors.foreground))
                                .child("Insert images…")
                                .on_click(cx.listener(|this, _, _, cx| this.run("insert-images", cx)))
                                // Drops on the button reach the board, as the DOM's bubble there.
                                .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                                    let position = window.mouse_position();
                                    this.board.update(cx, |board, cx| board.drop_paths(paths, position, cx));
                                })),
                        )
                        .child(format!("N note · B draw · {} shortcuts", format_binding("Shift+Slash", true))),
                )
                .into_any_element(),
        )
    }

    fn status_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let status = self.status.clone()?;
        let colors = ::ui::colors(cx);
        Some(
            div()
                .absolute()
                .top(px(14.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .px(px(12.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .bg(colors.surface)
                        .border_1()
                        .border_color(colors.border)
                        .text_size(px(12.))
                        .text_color(colors.foreground)
                        .child(status),
                )
                .into_any_element(),
        )
    }

    fn shortcuts_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = ::ui::colors(cx);
        let row = |label: String, keys: String| {
            h_flex()
                .justify_between()
                .gap(px(12.))
                .py(px(3.))
                .text_size(px(12.))
                .child(label)
                .child(div().text_color(colors.muted_foreground).child(keys))
        };
        let heading = |text: &'static str| {
            div()
                .mb(px(6.))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.muted_foreground)
                .child(text.to_uppercase())
        };
        let mut sections = vec![
            v_flex()
                .mb(px(14.))
                .child(heading("Gestures"))
                .children(artboard::actions::GESTURE_HELP.iter().map(|(label, keys)| row(label.to_string(), keys.to_string()))),
        ];
        for category in Category::ALL {
            let rows: Vec<_> = ACTIONS
                .iter()
                .filter(|a| a.category == category && !a.keys.is_empty())
                .map(|a: &Action| row(a.label.to_owned(), a.keys.iter().map(|k| format_binding(k, true)).collect::<Vec<_>>().join(" / ")))
                .collect();
            sections.push(v_flex().mb(px(14.)).child(heading(category.as_str())).children(rows));
        }
        let half = sections.len().div_ceil(2);
        let right: Vec<_> = sections.split_off(half);
        div()
            .id("artboard-shortcuts-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(hsla(0., 0., 0., 0.35))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, window, cx| this.close_dialog(window, cx)))
            .child(
                div()
                    .id("artboard-shortcuts")
                    .w(px(760.))
                    .max_h(relative(0.84))
                    .overflow_y_scroll()
                    .rounded(px(12.))
                    .bg(colors.surface)
                    .border_1()
                    .border_color(colors.border)
                    .text_color(colors.foreground)
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex()
                            .justify_between()
                            .px(px(16.))
                            .py(px(12.))
                            .border_b_1()
                            .border_color(colors.border)
                            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("Artboard shortcuts"))
                            .child(
                                tool_button("artboard-shortcuts-close", "x", "Close", None, false, false, 28., cx)
                                    .on_click(cx.listener(|this, _, window, cx| this.close_dialog(window, cx))),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_start()
                            .gap(px(24.))
                            .px(px(16.))
                            .pt(px(12.))
                            .pb(px(16.))
                            .child(v_flex().flex_1().children(sections))
                            .child(v_flex().flex_1().children(right)),
                    ),
            )
            .into_any_element()
    }
}

fn hsv(rgba: [u8; 4]) -> (i64, i64, i64) {
    let (r, g, b) = (rgba[0] as f64 / 255., rgba[1] as f64 / 255., rgba[2] as f64 / 255.);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let mut h = 0.;
    if d > 0. {
        h = if max == r {
            ((g - b) / d) % 6.
        } else if max == g {
            (b - r) / d + 2.
        } else {
            (r - g) / d + 4.
        };
    }
    (((h * 60. + 360.) % 360.).round() as i64, (if max > 0. { d / max * 100. } else { 0. }).round() as i64, (max * 100.).round() as i64)
}

impl Render for BoardChrome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        let dialog = match &self.dialog {
            Some(Dialog::Palette(palette)) => Some(palette.clone().into_any_element()),
            Some(Dialog::Shortcuts) => Some(self.shortcuts_dialog(cx)),
            None => None,
        };
        div()
            .size_full()
            .relative()
            .children(self.empty(cx))
            .child(self.topbar(cx))
            .children(self.inspector(cx))
            .child(self.bottom(cx))
            .children(self.slideshow_bar(cx))
            .children(self.readout(cx))
            .children(self.status_line(cx))
            .children(dialog)
    }
}
