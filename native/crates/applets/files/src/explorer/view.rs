//! How the explorer looks, measured from the Electron Files pane
//! (`archive/electron/scripts/native-editor/capture-electron-explorer.mjs`): `@pierre/trees`
//! at its compact density (24 px rows, 12 px system text) inside
//! `.explorer-sidebar`'s toolbar, filter field and forms (src/styles.css).
//! Colours are the theme's roles named after the Electron CSS variables
//! (`--tool-active-surface` for selected rows, `--list-hover` for hover,
//! `--tool-hover` for the drop destination, `--border` for indent guides).

use super::*;
use gpui_kit::component::{
    input::Escape as InputEscape,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
};
use gpui_kit::prelude::FluentBuilder as _;
use ui::StyledExt as _;

/// `@pierre/trees` compact rows.
pub const ROW_HEIGHT: f32 = 24.;
/// The row box's inset from the pane's sides.
const ROW_INSET_LEFT: f32 = 16.;
const ROW_INSET_RIGHT: f32 = 16.5;
/// Text and icons start this far into the row (`--trees-item-padding-x` × 0.8).
const ROW_PADDING: f32 = 6.4;
/// Each level's indent (spacing cell, guide and gap).
const INDENT: f32 = 18.6;
const ICON: f32 = 16.;
const ICON_GAP: f32 = 5.;
const ROW_RADIUS: f32 = 4.8;

/// `color-mix(in srgb, a p%, b)`.
fn mix(a: Hsla, b: Hsla, p: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    Rgba { r: a.r * p + b.r * (1. - p), g: a.g * p + b.g * (1. - p), b: a.b * p + b.b * (1. - p), a: a.a * p + b.a * (1. - p) }.into()
}

impl Explorer {
    /// The name a row shows: a note's basename without `.md`
    /// (case-insensitively) unless `showMarkdownExtensions`.
    pub fn row_label(&self, entry: &vault_ops::Entry) -> String {
        if !entry.folder && is_markdown(&entry.path) && !self.settings.show_markdown_extensions {
            let name = entry.file_name();
            name[..name.len() - 3].to_owned()
        } else {
            entry.file_name().to_owned()
        }
    }

    fn render_row(&self, row: usize, explorer: &Entity<Self>, cx: &App) -> AnyElement {
        let Some(&index) = self.rows.get(row) else { return div().into_any_element() };
        let entry = &self.tree.entries[index];
        let c = ::ui::colors(cx);
        let path = entry.path.clone();
        let depth = entry.depth();
        let selected = self.selection.iter().any(|p| *p == path);
        let drop = self.drag.target.as_deref() == Some(path.as_str()) && entry.folder;
        let cut = self.clipboard.as_ref().is_some_and(|(paths, cut)| *cut && paths.iter().any(|p| within(&path, p)));
        let markdown = !entry.folder && is_markdown(&path);
        let icon = if entry.folder {
            Some(if self.expanded.contains(&path) || !self.filter_text.is_empty() { "chevron-down" } else { "chevron-right" })
        } else if !markdown || self.settings.show_markdown_icons {
            Some("file-text")
        } else {
            None
        };
        // `--trees-fg-muted` sits a little below `--muted`.
        let icon_color = if selected { c.selected_foreground } else { mix(c.muted_foreground, c.surface_sunken, 0.8) };
        // `[data-item-context-hover]`: the row whose menu is open shows the
        // hover text colour, on its selected surface if selected.
        let context_hover = self.menu_open.as_deref() == Some(path.as_str());
        let text = if drop {
            c.tool_hover_foreground
        } else if context_hover {
            c.list_hover_foreground
        } else if selected {
            c.selected_foreground
        } else {
            c.muted_foreground
        };
        let background = if selected {
            Some(c.selected)
        } else if drop {
            Some(c.tool_hover)
        } else if context_hover {
            Some(c.list_hover)
        } else {
            None
        };
        // Hierarchy guides under each ancestor's chevron, while the pointer
        // is over the tree (`[data-item-section='spacing-item']`).
        let guides = (self.tree_hovered && depth > 1).then(|| {
            let guide = c.border.opacity(0.75);
            (1..depth).map(move |level| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(ROW_PADDING + ICON / 2. - 0.5 + INDENT * (level - 1) as f32))
                    .w(px(1.))
                    .bg(guide)
            })
        });
        let label = self.row_label(entry);
        let (hover_bg, hover_text) = (c.list_hover, c.list_hover_foreground);
        let click_path = path.clone();
        let menu_path = path.clone();
        let drag = self.drag_payload(&path);
        let ghost = if drag.paths.len() == 1 { label.clone() } else { format!("{} items", drag.paths.len()) };
        let explorer_click = explorer.clone();
        let explorer_menu = explorer.clone();
        let row = div()
            .id(SharedString::from(format!("explorer-row-{path}")))
            .relative()
            .h(px(ROW_HEIGHT))
            .pl(px(ROW_PADDING + INDENT * (depth - 1) as f32))
            .pr(px(ROW_PADDING))
            .flex()
            .items_center()
            .rounded(px(ROW_RADIUS))
            .text_style(::ui::Type::Small)
            .text_color(text)
            .when_some(background, |row, bg| row.bg(bg))
            // Hover: `--list-hover` behind unselected rows; every row takes
            // `--list-hover-text` (NoteTree's injected CSS), selected ones on
            // their own surface.
            .when(background.is_none(), |row| row.hover(move |style| style.bg(hover_bg).text_color(hover_text)))
            .when(selected, |row| row.hover(move |style| style.text_color(hover_text)))
            .when(cut, |row| row.opacity(0.55))
            .children(guides.into_iter().flatten())
            .when_some(icon, |row, name| {
                row.child(
                    div()
                        .w(px(ICON))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .mr(px(ICON_GAP))
                        .child(::ui::Icon::new(name).color(icon_color)),
                )
            })
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label))
            .on_click(move |event, _, cx| {
                let clicks = match event {
                    // Right clicks open the context menu only.
                    ClickEvent::Mouse(mouse) if mouse.down.button != MouseButton::Left => return,
                    ClickEvent::Mouse(mouse) => mouse.down.click_count,
                    _ => 1,
                };
                let modifiers = event.modifiers();
                explorer_click.update(cx, |this, cx| this.click_row(&click_path, modifiers, clicks, cx));
            })
            .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                // Right-clicking an unselected row selects it; a selected
                // one keeps the selection (the menu opens next frame).
                explorer_menu.update(cx, |this, cx| {
                    if !this.selection.iter().any(|p| *p == menu_path) {
                        this.select(&menu_path, false, false, cx);
                    }
                    this.menu_target = Some(menu_path.clone());
                });
            })
            .on_drag(drag, move |_, _, _, cx| cx.new(|_| ::ui::DragGhost::new("file-text", ghost.clone())));
        // The list lays items out edge to edge; the row box sits inset.
        div().pl(px(ROW_INSET_LEFT)).pr(px(ROW_INSET_RIGHT)).child(row).into_any_element()
    }

    fn icon_button(&self, id: &'static str, icon: &'static str, tooltip: impl Into<::ui::Tip>, enabled: bool, _: &App) -> ::ui::Button {
        // Auto-reveal on shows the reveal button pressed.
        let on = id == "explorer-reveal" && self.settings.auto_reveal_files;
        ::ui::Button::new(id).icon(icon).quiet().small().disabled(!enabled).selected(on).tooltip_with(tooltip.into())
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let busy = self.busy;
        let (undo, redo) = self.history.clone();
        let entity = cx.entity();
        let sort_entity = entity.clone();
        let sort = self.sort;
        let auto = self.settings.auto_reveal_files;
        let sort_menu = move |menu: PopupMenu, entity: Entity<Explorer>| {
            let mut menu = menu;
            for order in SortOrder::ALL {
                let entity = entity.clone();
                menu = menu.item(PopupMenuItem::new(order.label()).checked(order == sort).on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| this.set_sort(order, cx));
                }));
            }
            let toggle = entity.clone();
            menu.separator().item(
                PopupMenuItem::new("Auto-reveal current file")
                    .checked(auto)
                    .on_click(move |_, _, cx| toggle.update(cx, |this, cx| this.toggle_auto_reveal(cx))),
            )
        };
        let reveal_menu = sort_menu.clone();
        let reveal_entity = entity.clone();
        // Create, history, view. A narrow Files pane wraps the buttons
        // rather than clipping them.
        ::ui::Toolbar::new()
            .justify_center()
            .flex_wrap()
            .h_auto()
            .pt(px(8.))
            .pb(px(4.))
            .child(
                self.icon_button(
                    "explorer-new-note",
                    "file-plus-corner",
                    ::ui::Tip::new("New note in selected folder").shortcut("⌘N"),
                    !busy,
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    let folder = this.current_folder();
                    this.start_form(Form::NewNote { folder }, window, cx)
                })),
            )
            .child(self.icon_button("explorer-new-folder", "folder-plus", ::ui::Tip::new("New folder"), !busy, cx).on_click(cx.listener(
                |this, _, window, cx| {
                    let parent = this.current_folder();
                    this.start_form(Form::NewFolder { parent }, window, cx)
                },
            )))
            .separator()
            .child(
                self.icon_button(
                    "explorer-undo",
                    "undo-2",
                    ::ui::Tip::new(undo.as_ref().map_or("Undo file operation".to_owned(), |label| format!("Undo {label}"))).shortcut("⌘Z"),
                    !busy && undo.is_some(),
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.undo(window, cx))),
            )
            .child(
                self.icon_button(
                    "explorer-redo",
                    "redo-2",
                    ::ui::Tip::new(redo.as_ref().map_or("Redo file operation".to_owned(), |label| format!("Redo {label}"))).shortcut("⇧⌘Z"),
                    !busy && redo.is_some(),
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.redo(window, cx))),
            )
            .separator()
            .child(
                self.icon_button("explorer-sort", "arrow-down-a-z", ::ui::Tip::new("Change sort order"), true, cx)
                    .dropdown_menu(move |menu, _, _| sort_menu(menu, sort_entity.clone())),
            )
            .child(
                div().context_menu(move |menu, _, _| reveal_menu(menu, reveal_entity.clone())).child(
                    self.icon_button(
                        "explorer-reveal",
                        "locate-fixed",
                        ::ui::Tip::new("Reveal current file").detail("Right-click for auto-reveal"),
                        self.active.is_some(),
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.reveal_active(cx))),
                ),
            )
            .child(
                self.icon_button(
                    "explorer-collapse",
                    "chevrons-down-up",
                    ::ui::Tip::new("Collapse all").detail("⌥-click to expand all"),
                    true,
                    cx,
                )
                .on_click(cx.listener(|this, event: &ClickEvent, _, cx| this.collapse_all(event.modifiers().alt, cx))),
            )
    }

    /// `.folder-create` / `.file-action`: a caption, the field, and
    /// confirm/cancel buttons; failures show below.
    fn render_form(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (form, input) = self.form.clone()?;
        let c = ::ui::colors(cx);
        let count = |paths: &[String]| if paths.len() > 1 { format!("{} items", paths.len()) } else { base_name(&paths[0]).to_owned() };
        let caption = match &form {
            Form::Rename { path } => format!("Rename {}", base_name(path)),
            Form::Move { paths } => format!("Move {}", count(paths)),
            Form::NewNote { .. } => "New note".to_owned(),
            Form::NewFolder { parent } => {
                format!(
                    "New folder in {}",
                    if parent.is_empty() {
                        self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                    } else {
                        parent.clone()
                    }
                )
            }
        };
        let destinations = matches!(form, Form::Move { .. }).then(|| {
            let folders: Vec<String> = self.tree.folders().map(|f| f.path.clone()).collect();
            let entity = cx.entity();
            ::ui::Button::new("explorer-destinations").icon("folder-open").quiet().small().tooltip("Choose a folder").dropdown_menu(
                move |menu, _, _| {
                    let mut menu = menu.scrollable(true).max_h(px(320.));
                    for folder in std::iter::once(String::new()).chain(folders.iter().cloned()) {
                        let entity = entity.clone();
                        let label = if folder.is_empty() { "Vault root".to_owned() } else { folder.clone() };
                        menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            entity.update(cx, |this, cx| this.choose_destination(&folder, window, cx));
                        }));
                    }
                    menu
                },
            )
        });
        let confirm_label: SharedString = match form {
            Form::Rename { .. } => "Rename file".into(),
            Form::Move { .. } => "Move file".into(),
            Form::NewNote { .. } => "Create note".into(),
            Form::NewFolder { .. } => "Create folder".into(),
        };
        Some(
            div()
                .px(px(10.))
                .pt(px(6.))
                .pb(px(12.))
                .flex_shrink_0()
                .on_action(cx.listener(|this, _: &InputEscape, window, cx| this.cancel_form(window, cx)))
                .child(
                    div()
                        .mb(px(6.))
                        .text_style(::ui::Type::Caption)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.muted_foreground)
                        .child(caption),
                )
                .child({
                    let _ = window;
                    h_flex_center()
                        .gap(px(2.))
                        .child(::ui::TextField::new(&input).small().disabled(self.busy).flex_1().min_w_0())
                        .children(destinations)
                        .child(
                            ::ui::Button::new("explorer-form-ok")
                                .icon("check")
                                .quiet()
                                .small()
                                .tooltip(confirm_label)
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, window, cx| this.submit_form(window, cx))),
                        )
                        .child(
                            ::ui::Button::new("explorer-form-cancel")
                                .icon("x")
                                .quiet()
                                .small()
                                .tooltip("Cancel")
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, window, cx| this.cancel_form(window, cx))),
                        )
                })
                .when_some(self.form_error.clone(), |form, error| {
                    form.child(div().mt(px(6.)).child(::ui::Callout::new(error).tone(::ui::Tone::Warning)))
                })
                .into_any_element(),
        )
    }

    fn menu_state(&self) -> MenuState {
        let path = self.menu_target.clone().unwrap_or_default();
        let folder = path.is_empty() || self.tree.is_folder(&path);
        MenuState {
            here: if folder { path.clone() } else { parent_of(&path).to_owned() },
            targets: self.targets(&path),
            folder,
            path,
            busy: self.busy,
            history: self.history.clone(),
            has_clipboard: self.clipboard.as_ref().is_some_and(|(paths, _)| !paths.is_empty()),
            has_selection: !self.selection.is_empty(),
            root: self.root.clone(),
        }
    }
    // Keyboard actions.

    fn on_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.move_cursor(-1, false, cx);
    }
    fn on_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_cursor(1, false, cx);
    }
    fn on_extend_previous(&mut self, _: &ExtendPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.move_cursor(-1, true, cx);
    }
    fn on_extend_next(&mut self, _: &ExtendNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_cursor(1, true, cx);
    }
    fn on_first(&mut self, _: &SelectFirst, _: &mut Window, cx: &mut Context<Self>) {
        self.move_cursor(isize::MIN / 2, false, cx);
    }
    fn on_last(&mut self, _: &SelectLast, _: &mut Window, cx: &mut Context<Self>) {
        self.move_cursor(isize::MAX / 2, false, cx);
    }
    /// ←: collapse an open folder, else go to the parent folder.
    fn on_left(&mut self, _: &CollapseOrParent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(cursor) = self.cursor.clone() else { return };
        if self.expanded.contains(&cursor) {
            self.toggle(&cursor, cx);
        } else if !parent_of(&cursor).is_empty() {
            let parent = parent_of(&cursor).to_owned();
            self.select(&parent, false, false, cx);
            if let Some(index) = self.rows.iter().position(|&i| self.tree.entries[i].path == parent) {
                self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            }
        }
    }
    /// →: expand a closed folder, else go to its first child.
    fn on_right(&mut self, _: &ExpandOrChild, _: &mut Window, cx: &mut Context<Self>) {
        let Some(cursor) = self.cursor.clone() else { return };
        if !self.tree.is_folder(&cursor) {
            return;
        }
        if !self.expanded.contains(&cursor) {
            self.toggle(&cursor, cx);
        } else {
            self.move_cursor(1, false, cx);
        }
    }
    fn on_open(&mut self, _: &OpenSelected, _: &mut Window, cx: &mut Context<Self>) {
        let Some(cursor) = self.cursor.clone() else { return };
        if self.tree.is_folder(&cursor) {
            self.toggle(&cursor, cx);
        } else if self.selection.len() > 1 {
            self.open_selected(cx);
        } else {
            self.open(&cursor, true, cx);
        }
    }
    fn on_open_split(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(cursor) = self.cursor.clone() else { return };
        self.open_split(&cursor, down, cx);
    }
    fn on_select_all(&mut self, _: &SelectAllVisible, _: &mut Window, cx: &mut Context<Self>) {
        self.selection = self.visible_paths();
        cx.notify();
    }
    fn on_rename(&mut self, _: &RenameSelected, window: &mut Window, cx: &mut Context<Self>) {
        if let [path] = self.selection.as_slice() {
            let path = path.clone();
            self.start_form(Form::Rename { path }, window, cx);
        }
    }
    fn on_trash(&mut self, _: &TrashSelected, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.selection.clone();
        self.confirm_trash(paths, window, cx);
    }
    fn on_cut(&mut self, _: &CutFiles, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_files(true, cx);
    }
    fn on_copy(&mut self, _: &CopyFiles, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_files(false, cx);
    }
    fn on_paste(&mut self, _: &PasteFiles, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.current_folder();
        self.paste_into(folder, window, cx);
    }
    fn on_undo(&mut self, _: &UndoFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.undo(window, cx);
    }
    fn on_redo(&mut self, _: &RedoFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.redo(window, cx);
    }
    fn on_new_note(&mut self, _: &NewNote, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.current_folder();
        self.start_form(Form::NewNote { folder }, window, cx);
    }
    /// `/` in Vim mode: the filter field.
    fn on_focus_filter(&mut self, _: &FocusFilter, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.filter_field.read(cx).state.clone();
        let handle = field.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }
    /// `d` in Vim mode (netrw's): a folder in the selection's folder.
    fn on_new_folder(&mut self, _: &NewFolder, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.current_folder();
        self.start_form(Form::NewFolder { parent }, window, cx);
    }
    /// `l` in Vim mode: a folder opens (or its first child), a file opens.
    fn on_open_or_expand(&mut self, _: &OpenOrExpand, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cursor) = self.cursor.clone() else { return };
        if self.tree.is_folder(&cursor) {
            self.on_right(&ExpandOrChild, window, cx);
        } else {
            self.open(&cursor, true, cx);
        }
    }
    fn on_escape(&mut self, _: &ClearSelection, _: &mut Window, cx: &mut Context<Self>) {
        self.clipboard = None;
        self.selection.clear();
        cx.notify();
    }
}

/// `.explorer-filter`: a 12 px field on `--window` with a `--border`
/// outline, the accent while focused. A view of its own: the input asks
/// for a frame each time it draws, which would otherwise redraw the whole
/// tree every frame.
pub struct FilterField {
    pub(super) state: Entity<InputState>,
}

impl Render for FilterField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        div()
            // Escape clears the filter.
            .on_action(cx.listener(|this, _: &InputEscape, window, cx| this.state.update(cx, |state, cx| state.set_value("", window, cx))))
            .mx(px(8.))
            .mt(px(5.))
            .mb(px(8.))
            .child(::ui::TextField::new(&self.state).leading_icon("search").cleanable())
    }
}

pub use app_core::file_actions::trash_dialog;

fn h_flex_center() -> Div {
    div().flex().flex_row().items_center().justify_center()
}

impl Render for Explorer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = ::ui::colors(cx);
        let entity = cx.entity();
        // A drag that ended outside the tree leaves no highlight behind.
        if !cx.has_active_drag() && (self.drag.target.is_some() || self.drag.spring.is_some()) {
            self.drag = DragState::default();
        }
        let count = self.rows.len();
        let list_entity = entity.clone();
        let list = uniform_list("explorer-rows", count, move |range, _, cx| {
            let explorer = list_entity.read(cx);
            range.map(|row| explorer.render_row(row, &list_entity, cx)).collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll)
        .size_full();
        let menu_entity = entity.clone();
        let drop_label = self.drag.target.as_ref().map(|folder| {
            format!(
                "{} {} to {}",
                if self.drag.copy { "Copy" } else { "Move" },
                if self.drag.count == 1 { "item".to_owned() } else { format!("{} items", self.drag.count) },
                if folder.is_empty() { "vault root" } else { folder }
            )
        });
        let root_drop = self.drag.target.as_deref() == Some("");
        let tree = div()
            .id("explorer-tree")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .flex_1()
            .min_h_0()
            .when(root_drop, |tree| tree.border_1().border_color(c.selected_foreground))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if this.tree_hovered != *hovered {
                    this.tree_hovered = *hovered;
                    cx.notify_visual();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.focus.focus(window, cx)))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                // Empty space is the vault root; a row's handler (bubbling,
                // after this) names its own target.
                if event.button == MouseButton::Right {
                    this.focus.focus(window, cx);
                    this.menu_target = None;
                    // The menu opens after this event and draws inside this
                    // view, which GPUI Fast would otherwise reuse unchanged.
                    cx.on_next_frame(window, |_, _, cx| cx.notify());
                }
            }))
            .on_action(cx.listener(Self::on_previous))
            .on_action(cx.listener(Self::on_next))
            .on_action(cx.listener(Self::on_extend_previous))
            .on_action(cx.listener(Self::on_extend_next))
            .on_action(cx.listener(Self::on_first))
            .on_action(cx.listener(Self::on_last))
            .on_action(cx.listener(Self::on_left))
            .on_action(cx.listener(Self::on_right))
            .on_action(cx.listener(Self::on_open))
            .on_action(cx.listener(|this, _: &super::OpenSplitRight, _, cx| this.on_open_split(false, cx)))
            .on_action(cx.listener(|this, _: &super::OpenSplitDown, _, cx| this.on_open_split(true, cx)))
            .on_action(cx.listener(Self::on_focus_filter))
            .on_action(cx.listener(Self::on_new_folder))
            .on_action(cx.listener(Self::on_open_or_expand))
            .on_action(cx.listener(Self::on_select_all))
            .on_action(cx.listener(Self::on_rename))
            .on_action(cx.listener(Self::on_trash))
            .on_action(cx.listener(Self::on_cut))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_paste))
            .on_action(cx.listener(Self::on_undo))
            .on_action(cx.listener(Self::on_redo))
            .on_action(cx.listener(Self::on_new_note))
            .on_action(cx.listener(Self::on_escape))
            .on_drag_move::<DraggedFiles>(cx.listener(|this, event: &DragMoveEvent<DraggedFiles>, window, cx| {
                let paths = event.drag(cx).paths.clone();
                this.drag_moved(event.event.position, event.bounds, &paths, window.modifiers().alt, cx);
            }))
            .on_drop(cx.listener(|this, dragged: &DraggedFiles, window, cx| this.dropped(dragged, window, cx)))
            .child(list)
            .child({
                let bounds = self.tree_bounds.clone();
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
            })
            .when(self.tree.entries.is_empty(), |tree| {
                tree.child(
                    div().absolute().inset_0().child(
                        ::ui::EmptyState::new("This vault is empty")
                            .icon("folder-open")
                            .description("Create a note or folder with the buttons above.")
                            .size_full(),
                    ),
                )
            })
            .when_some(drop_label, |tree, label| {
                tree.child(div().absolute().bottom(px(8.)).left(px(8.)).right(px(8.)).child(::ui::Toast::new(label).icon("move")))
            })
            .context_menu(move |menu, window, cx| {
                let state = menu_entity.read(cx).menu_state();
                if state.busy {
                    return menu;
                }
                // The row keeps its hover colours while its menu is open
                // (`data-item-context-hover`), until the menu goes.
                let path = state.path.clone();
                menu_entity.update(cx, |this, cx| {
                    this.menu_open = (!path.is_empty()).then_some(path);
                    cx.notify();
                });
                let (dismissed, released) = (menu_entity.downgrade(), menu_entity.downgrade());
                let close = |explorer: &WeakEntity<Explorer>, cx: &mut App| {
                    let _ = explorer.update(cx, |this, cx| {
                        this.menu_open = None;
                        cx.notify();
                    });
                };
                cx.subscribe_self(move |_, _: &DismissEvent, cx| close(&dismissed, cx)).detach();
                cx.on_release(move |_, cx| close(&released, cx)).detach();
                state.build_menu(menu, menu_entity.clone(), window, cx)
            });
        let selection = (self.selection.len() > 1).then(|| {
            div()
                .flex()
                .justify_between()
                .items_center()
                .px(px(12.))
                .py(px(4.))
                .text_style(::ui::Type::Small)
                .text_color(c.muted_foreground)
                .child(format!("{} selected", self.selection.len()))
                .child(::ui::Button::new("explorer-clear-selection").label("Clear").ghost().xsmall().on_click(cx.listener(
                    |this, _, _, cx| {
                        this.selection.clear();
                        cx.notify();
                    },
                )))
        });
        let notice = self
            .notice
            .as_ref()
            .map(|(text, _)| div().absolute().bottom(px(44.)).left(px(12.)).right(px(12.)).child(::ui::Toast::new(text.clone())));
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(c.surface_sunken)
            .font_family(::ui::FONT)
            .children(self.render_form(window, cx))
            .child(self.render_toolbar(cx))
            .child(self.filter_field.clone())
            .children(selection)
            .child(tree)
            .children(notice)
    }
}

/// What the file context menu needs, read from the explorer before the
/// menu (whose builder borrows the app) is built.
struct MenuState {
    path: String,
    folder: bool,
    here: String,
    targets: Vec<String>,
    busy: bool,
    history: (Option<String>, Option<String>),
    has_clipboard: bool,
    has_selection: bool,
    root: PathBuf,
}

impl MenuState {
    /// The file context menu (`FileExplorer`'s entry menu). `path` is `""`
    /// for empty space (the vault root).
    fn build_menu(self, menu: PopupMenu, entity: Entity<Explorer>, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
        let MenuState { path, folder, here, targets, busy, history: (undo, redo), has_clipboard, has_selection, root } = self;
        let item =
            |label: String, icon: Option<&str>, enabled: bool, action: Rc<dyn Fn(&mut Explorer, &mut Window, &mut Context<Explorer>)>| {
                let entity = entity.clone();
                PopupMenuItem::new(label).when_some(icon, |item, icon| item.icon(::ui::menu::icon(icon))).disabled(!enabled).on_click(
                    move |_, window, cx| {
                        let action = action.clone();
                        entity.update(cx, |this, cx| action(this, window, cx));
                    },
                )
            };
        let mut menu = menu;
        if targets.len() > 1 {
            menu = menu.item(item("Open selected files".into(), None, !busy, Rc::new(|this, _, cx| this.open_selected(cx))));
        }
        // netrw's `v` and `o` (Vim mode's keys for them).
        if !folder && !path.is_empty() {
            let (right, below) = (path.clone(), path.clone());
            menu = menu
                .item(item(
                    "Open to the right".into(),
                    Some("columns-2"),
                    true,
                    Rc::new(move |this, _, cx| this.open_split(&right, false, cx)),
                ))
                .item(item("Open below".into(), Some("rows-2"), true, Rc::new(move |this, _, cx| this.open_split(&below, true, cx))))
                .separator();
        }
        menu = menu
            .item(item("Cut".into(), Some("scissors"), !busy && has_selection, Rc::new(|this, _, cx| this.copy_files(true, cx))))
            .item(item("Copy".into(), Some("copy"), !busy && has_selection, Rc::new(|this, _, cx| this.copy_files(false, cx))))
            .item(item("Paste".into(), Some("clipboard-paste"), !busy && has_clipboard, {
                let here = here.clone();
                Rc::new(move |this, window, cx| this.paste_into(here.clone(), window, cx))
            }))
            .item(item("Duplicate".into(), Some("copy"), !busy && !targets.is_empty(), {
                let path = path.clone();
                Rc::new(move |this, window, cx| this.duplicate(&path, window, cx))
            }))
            .separator()
            .item(item(
                undo.as_ref().map_or("Undo".into(), |l| format!("Undo {l}")),
                Some("undo-2"),
                !busy && undo.is_some(),
                Rc::new(|this, window, cx| this.undo(window, cx)),
            ))
            .item(item(
                redo.as_ref().map_or("Redo".into(), |l| format!("Redo {l}")),
                Some("redo-2"),
                !busy && redo.is_some(),
                Rc::new(|this, window, cx| this.redo(window, cx)),
            ))
            .separator()
            .item(item("New note here".into(), Some("file-plus-corner"), !busy, {
                let here = here.clone();
                Rc::new(move |this, window, cx| this.start_form(Form::NewNote { folder: here.clone() }, window, cx))
            }));
        if folder {
            menu = menu.item(item("New folder".into(), Some("folder-plus"), !busy, {
                let here = here.clone();
                Rc::new(move |this, window, cx| this.start_form(Form::NewFolder { parent: here.clone() }, window, cx))
            }));
            // `onViewChange('search', { scope, query: '' })`.
            menu = menu.item(item("Search in folder".into(), Some("search"), true, {
                let scope = path.clone();
                Rc::new(move |_, _, cx| cx.emit(ExplorerEvent::SearchFolder(scope.clone())))
            }));
        }
        // Bookmarks are shared with the Electron app (`crate::tools::prefs`).
        let bookmarked = crate::shared_prefs::is_bookmarked(&root, &path, cx);
        menu = menu.item(item(if bookmarked { "Remove bookmark" } else { "Bookmark" }.into(), Some("bookmark"), true, {
            let (root, path) = (root.clone(), path.clone());
            Rc::new(move |_, _, cx| crate::shared_prefs::toggle_bookmark(&root, &path, cx))
        }));
        let (relative, absolute) = (entity.clone(), entity.clone());
        let (relative_path, absolute_path) = (path.clone(), path.clone());
        menu = menu
            .separator()
            .submenu_with_icon(Some(::ui::menu::icon("copy")), "Copy path", window, cx, move |menu, _, _| {
                let (relative, absolute) = (relative.clone(), absolute.clone());
                let (relative_path, absolute_path) = (relative_path.clone(), absolute_path.clone());
                menu.item(PopupMenuItem::new("Vault-relative path").on_click(move |_, _, cx| {
                    relative.update(cx, |this, cx| this.copy_paths(&relative_path, false, cx));
                }))
                .item(PopupMenuItem::new("Absolute path").on_click(move |_, _, cx| {
                    absolute.update(cx, |this, cx| this.copy_paths(&absolute_path, true, cx));
                }))
            })
            .item(item("Reveal in Finder".into(), Some("folder-open"), true, {
                let path = path.clone();
                Rc::new(move |this, _, cx| this.reveal_in_finder(&path, cx))
            }));
        if !path.is_empty() {
            menu = menu
                .separator()
                .item(item("Rename…".into(), Some("pencil"), !busy && targets.len() <= 1, {
                    let path = path.clone();
                    Rc::new(move |this, window, cx| this.start_form(Form::Rename { path: path.clone() }, window, cx))
                }))
                .item(item("Move to…".into(), Some("folder-input"), !busy, {
                    let targets = targets.clone();
                    Rc::new(move |this, window, cx| this.start_form(Form::Move { paths: targets.clone() }, window, cx))
                }))
                .item({
                    // `.destructive`: the label in `--danger`.
                    let (entity, targets) = (entity.clone(), targets.clone());
                    PopupMenuItem::element(|_, cx| div().text_color(::ui::colors(cx).danger).child("Move to Trash"))
                        .icon(::ui::menu::icon("trash"))
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            let targets = targets.clone();
                            entity.update(cx, |this, cx| this.confirm_trash(targets, window, cx));
                        })
                });
        }
        menu
    }
}
