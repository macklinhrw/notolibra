//! The ribbon's workspace switcher (`WorkspaceSwitcher.tsx`,
//! `workspaces.css`; docs/workspaces.md): the list of workspaces beside the
//! ribbon's Workspaces button, with the active one checked. Clicking a row
//! switches to it; each row has Move up, Move down and Edit (rename, change
//! the emoji, delete); New workspace asks for a name and an emoji, with 12
//! suggestions or any emoji typed. Hovering the button opens it (150 ms),
//! and it closes 250 ms after the pointer leaves both, unless a form is
//! open; a click on the button keeps it open, Escape or a press elsewhere
//! closes it. ↑ ↓ move between rows and Return switches, when it has focus.
//!
//! The button itself (the active workspace's emoji or initial) is drawn by
//! the ribbon (`super::Ribbon`).

use super::{PaneWorkspace, Ribbon};
use crate::icons;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
use pane_layout::workspaces::{DEFAULT_ID, WorkspaceEntry};

/// `suggestions` in `WorkspaceSwitcher.tsx`.
pub const SUGGESTIONS: [&str; 12] = ["🏠", "💼", "📚", "🧠", "✍️", "🧪", "💻", "🎯", "🌱", "🎨", "🏃", "🗂️"];

/// The open form: a new workspace, or an edit of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Editing {
    New,
    Edit(String),
}

pub struct SwitcherPanel {
    workspace: WeakEntity<PaneWorkspace>,
    ribbon: WeakEntity<Ribbon>,
    focus: FocusHandle,
    pub editing: Option<Editing>,
    name: Entity<InputState>,
    emoji: Entity<InputState>,
    /// The emoji chosen or typed (`icon` in the form's state).
    icon: String,
    /// The row ↑ ↓ moved to.
    highlighted: Option<String>,
    /// Where it was drawn last (window coordinates), and each row, for checks.
    pub drawn: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub rows_drawn: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, Bounds<Pixels>>>>,
    _subscriptions: Vec<Subscription>,
}

/// What the form's name field holds, for its Create button.
fn has_name(state: &Entity<InputState>, cx: &App) -> bool {
    !state.read(cx).value().trim().is_empty()
}

impl SwitcherPanel {
    pub fn new(workspace: WeakEntity<PaneWorkspace>, ribbon: WeakEntity<Ribbon>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Workspace name"));
        let emoji = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("🙂");
            state.set_text_align(TextAlign::Center, cx);
            state
        });
        let mut subscriptions = vec![
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            // `[...value].slice(-4)`: the last four characters typed.
            cx.subscribe_in(&emoji, window, |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let value = state.read(cx).value().to_string();
                    let chars: Vec<char> = value.chars().collect();
                    let kept: String = chars[chars.len().saturating_sub(4)..].iter().collect();
                    if kept != value {
                        state.update(cx, |state, cx| state.replace_all(kept.clone(), window, cx));
                    }
                    this.icon = kept;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
        ];
        if let Some(ws) = workspace.upgrade() {
            subscriptions.push(cx.observe(&ws, |_, _, cx| cx.notify()));
        }
        SwitcherPanel { workspace, ribbon, focus: cx.focus_handle(), editing: None, name, emoji, icon: String::new(), highlighted: None, drawn: Default::default(), rows_drawn: Default::default(), _subscriptions: subscriptions }
    }

    fn entries(&self, cx: &App) -> (Vec<WorkspaceEntry>, String, bool) {
        match self.workspace.upgrade() {
            Some(ws) => {
                let ws = ws.read(cx).workspaces();
                (ws.list.clone(), ws.active.clone(), ws.can_create())
            }
            None => (Vec::new(), String::new(), false),
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.close_switcher(window, cx));
    }

    /// A row's click: shows that workspace and closes the list.
    pub fn choose(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
        let id = id.to_owned();
        let _ = self.workspace.update(cx, |ws, cx| ws.switch_workspace(&id, window, cx));
    }

    /// Opens the form for a new workspace or an edit, its name focused.
    pub fn edit(&mut self, editing: Option<Editing>, window: &mut Window, cx: &mut Context<Self>) {
        let initial = match &editing {
            Some(Editing::Edit(id)) => self.entries(cx).0.into_iter().find(|e| &e.id == id).map(|e| (e.name, e.icon)).unwrap_or_default(),
            _ => Default::default(),
        };
        self.icon = initial.1.clone();
        self.name.update(cx, |state, cx| state.set_value(initial.0, window, cx));
        self.emoji.update(cx, |state, cx| state.set_value(initial.1, window, cx));
        let opened = editing.is_some();
        self.editing = editing;
        if opened {
            let handle = self.name.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// The form's text, for checks.
    pub fn set_form_for_test(&mut self, name: &str, icon: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |state, cx| state.set_value(name.to_owned(), window, cx));
        self.emoji.update(cx, |state, cx| state.set_value(icon.to_owned(), window, cx));
        self.icon = icon.to_owned();
        cx.notify();
    }

    /// A suggestion pressed: chosen, or cleared when it was the choice.
    pub fn suggest(&mut self, emoji: &str, window: &mut Window, cx: &mut Context<Self>) {
        let next = if self.icon == emoji { String::new() } else { emoji.to_owned() };
        self.emoji.update(cx, |state, cx| state.set_value(next.clone(), window, cx));
        self.icon = next;
        cx.notify();
    }

    /// Create or Save (Return in either field). Needs a name.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.clone() else { return };
        let name = self.name.read(cx).value().to_string();
        if name.trim().is_empty() {
            return;
        }
        let icon = self.icon.clone();
        match editing {
            Editing::New => {
                self.editing = None;
                self.close(window, cx);
                let _ = self.workspace.update(cx, |ws, cx| ws.create_workspace(&name, &icon, window, cx));
            }
            Editing::Edit(id) => {
                let _ = self.workspace.update(cx, |ws, cx| ws.update_workspace(&id, Some(&name), Some(&icon), cx));
                self.edit(None, window, cx);
            }
        }
    }

    /// Delete, from an edit's form.
    pub fn delete(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.edit(None, window, cx);
        let _ = self.workspace.update(cx, |ws, cx| ws.delete_workspace(&id, window, cx));
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            cx.stop_propagation();
            if self.editing.is_some() {
                self.edit(None, window, cx);
            } else {
                self.close(window, cx);
            }
            return;
        }
        if self.editing.is_some() {
            return;
        }
        let (list, active, _) = self.entries(cx);
        let at = self.highlighted.as_ref().or(Some(&active)).and_then(|id| list.iter().position(|e| &e.id == id)).unwrap_or(0);
        match key {
            "down" | "up" if !list.is_empty() => {
                let next = if key == "down" { (at + 1).min(list.len() - 1) } else { at.saturating_sub(1) };
                self.highlighted = Some(list[next].id.clone());
                cx.stop_propagation();
                cx.notify();
            }
            "enter" | "space" => {
                if let Some(entry) = list.get(at) {
                    let id = entry.id.clone();
                    cx.stop_propagation();
                    self.choose(&id, window, cx);
                }
            }
            _ => {}
        }
    }

    /// Takes keyboard focus (opened by a click, not by hovering), on the
    /// current workspace's row.
    pub fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.highlighted = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn form(&self, editing: &Editing, pal: &SwitcherPal, window: &Window, cx: &mut Context<Self>) -> Div {
        let field = |state: &Entity<InputState>, width: Option<f32>, emoji: bool, window_focused: bool| {
            div()
                .when_some(width, |d, w| d.w(px(w)).flex_none())
                .when(width.is_none(), |d| d.flex_1().min_w_0())
                .h(px(28.))
                .px(px(if emoji { 3. } else { 8. }))
                .flex()
                .items_center()
                .rounded(px(6.))
                .border_1()
                .border_color(if window_focused { pal.accent } else { pal.control_border })
                .bg(pal.pane)
                .child(Input::new(state).appearance(false).w_full().px_0().py_0().text_size(px(if emoji { 15. } else { 12.5 })))
        };
        let (name_focused, emoji_focused) = (self.name.read(cx).focus_handle(cx).is_focused(window), self.emoji.read(cx).focus_handle(cx).is_focused(window));
        let mut suggestions = div().grid().grid_cols(6).gap(px(2.));
        for emoji in SUGGESTIONS {
            let pressed = self.icon == emoji;
            suggestions = suggestions.child(
                div()
                    .id(SharedString::from(format!("workspace-suggest-{emoji}")))
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .text_size(px(15.))
                    .cursor_pointer()
                    .when(pressed, |d| d.bg(pal.accent_soft).border_1().border_color(pal.accent))
                    .when(!pressed, |d| d.hover(|s| s.bg(pal.hover)))
                    .child(emoji)
                    .on_click(cx.listener(move |this, _, window, cx| this.suggest(emoji, window, cx))),
            );
        }
        let ready = has_name(&self.name, cx);
        let button = |id: &'static str, label: &'static str| {
            div().id(id).px(px(10.)).py(px(4.)).rounded(px(6.)).text_size(px(12.)).cursor_pointer().child(label)
        };
        let mut actions = div().flex().gap(px(6.)).justify_end().items_center();
        if let Editing::Edit(id) = editing
            && id != DEFAULT_ID
        {
            let id = id.clone();
            actions = actions.child(
                button("workspace-delete", "")
                    .mr_auto()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_color(pal.danger)
                    .hover(|s| s.bg(pal.hover))
                    .child(icons::icon("trash-2", 13., pal.danger))
                    .child("Delete")
                    .on_click(cx.listener(move |this, _, window, cx| this.delete(&id, window, cx))),
            );
        }
        actions = actions
            .child(button("workspace-cancel", "Cancel").hover(|s| s.bg(pal.hover)).on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx))))
            .child(
                button("workspace-save", if matches!(editing, Editing::New) { "Create" } else { "Save" })
                    .bg(pal.button)
                    .text_color(pal.accent_ink)
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(!ready, |d| d.opacity(0.5).cursor_default())
                    .when(ready, |d| d.on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(6.))
            .rounded(px(6.))
            .bg(pal.hover.opacity(0.6))
            .child(div().flex().gap(px(6.)).child(field(&self.emoji, Some(40.), true, emoji_focused)).child(field(&self.name, None, false, name_focused)))
            .child(suggestions)
            .child(actions)
    }
}

/// The roles the switcher draws with.
struct SwitcherPal {
    pane: Hsla,
    border: Hsla,
    control_border: Hsla,
    text: Hsla,
    muted: Hsla,
    accent: Hsla,
    accent_soft: Hsla,
    accent_ink: Hsla,
    button: Hsla,
    hover: Hsla,
    tool_hover: Hsla,
    danger: Hsla,
}

impl SwitcherPal {
    fn new(cx: &App) -> Self {
        let c = crate::appearance::colors(cx);
        SwitcherPal {
            pane: c[Var::Pane],
            border: c[Var::Border],
            control_border: c[Var::ControlBorder],
            text: c[Var::Text],
            muted: c[Var::Muted],
            accent: c[Var::Accent],
            accent_soft: c[Var::AccentSoft],
            accent_ink: c[Var::AccentInk],
            // `var(--button-background, var(--accent))`.
            button: c.button_background(),
            hover: c[Var::Hover],
            tool_hover: c[Var::ToolHover],
            danger: c[Var::Danger],
        }
    }
}

/// `.workspace-mark`: the emoji, or the initial on `--accent-soft`.
pub fn mark(entry: &WorkspaceEntry, size: f32, cx: &App) -> Div {
    let c = crate::appearance::colors(cx);
    let emoji = !entry.icon.is_empty();
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(if size < 20. { 4. } else { 6. }))
        .when(!emoji, |d| d.bg(c[Var::AccentSoft]).text_color(c[Var::Text]).font_weight(FontWeight::SEMIBOLD).text_size(px(if size < 20. { 10. } else { 12. })))
        .when(emoji, |d| d.text_size(px(if size < 20. { 13. } else { 16. })))
        .line_height(px(size))
        .child(entry.mark())
}

/// `kbd`: 10px SF Mono in a 1px `--control-border` box.
fn kbd(text: &'static str, pal: &SwitcherPal) -> Div {
    div().px(px(4.)).py(px(1.)).rounded(px(4.)).border_1().border_color(pal.control_border).text_color(pal.muted).text_size(px(10.)).line_height(px(15.)).font_family("SF Mono").child(text)
}

impl Focusable for SwitcherPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SwitcherPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = SwitcherPal::new(cx);
        let (list, active, can_create) = self.entries(cx);
        let focused = self.focus.is_focused(window);
        let highlighted = self.highlighted.clone().or_else(|| focused.then(|| active.clone()));
        let heading = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .pt(px(4.))
            .px(px(6.))
            .pb(px(2.))
            .text_color(pal.muted)
            .text_size(px(11.5))
            .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("WORKSPACES"))
            .child(kbd("⌃⌥Q", &pal))
            .child(kbd("⌃⌥E", &pal));
        let mut rows = div().flex().flex_col().gap(px(1.));
        let count = list.len();
        for (index, entry) in list.iter().enumerate() {
            if self.editing.as_ref() == Some(&Editing::Edit(entry.id.clone())) {
                rows = rows.child(self.form(&Editing::Edit(entry.id.clone()), &pal, window, cx));
                continue;
            }
            let is_active = entry.id == active;
            let group: SharedString = format!("workspace-row-{}", entry.id).into();
            let action = |name: &'static str, label: &'static str, enabled: bool, id: String| {
                div()
                    .id(SharedString::from(format!("workspace-{label}-{id}")))
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .when(!enabled, |d| d.opacity(0.35))
                    .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(pal.tool_hover)))
                    .child(icons::icon(name, 13., pal.muted))
            };
            let (up, down, edit) = (entry.id.clone(), entry.id.clone(), entry.id.clone());
            let choose = entry.id.clone();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("workspace-row-{}", entry.id)))
                    .group(group.clone())
                    .relative()
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .hover(|s| s.bg(pal.hover))
                    .when(highlighted.as_deref() == Some(entry.id.as_str()) && focused, |d| d.bg(pal.hover))
                    .child(
                        div()
                            .id(SharedString::from(format!("workspace-choose-{}", entry.id)))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(6.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .child(mark(entry, 22., cx))
                            .child(div().flex_1().min_w_0().truncate().when(is_active, |d| d.font_weight(FontWeight::SEMIBOLD)).child(entry.name.clone()))
                            .when(is_active, |d| d.child(icons::icon("check", 14., pal.accent)))
                            .on_click(cx.listener(move |this, _, window, cx| this.choose(&choose, window, cx))),
                    )
                    .child({
                        let (rows, id) = (self.rows_drawn.clone(), entry.id.clone());
                        canvas(
                            move |b, _, _| {
                                rows.borrow_mut().insert(id.clone(), b);
                            },
                            |_, _, _, _| {},
                        ).absolute().top_0().left_0().size_full()
                    })
                    .child(
                        div()
                            .flex()
                            .gap(px(1.))
                            .pr(px(4.))
                            .opacity(0.)
                            .group_hover(group, |s| s.opacity(1.))
                            .when(highlighted.as_deref() == Some(entry.id.as_str()) && focused, |d| d.opacity(1.))
                            .child(action("arrow-up", "up", index > 0, entry.id.clone()).when(index > 0, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    let _ = this.workspace.update(cx, |ws, cx| ws.move_workspace(&up, -1, cx));
                                }))
                            }))
                            .child(action("arrow-down", "down", index + 1 < count, entry.id.clone()).when(index + 1 < count, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    let _ = this.workspace.update(cx, |ws, cx| ws.move_workspace(&down, 1, cx));
                                }))
                            }))
                            .child(action("pencil", "edit", true, entry.id.clone()).on_click(cx.listener(move |this, _, window, cx| this.edit(Some(Editing::Edit(edit.clone())), window, cx)))),
                    ),
            );
        }
        let footer = if self.editing == Some(Editing::New) {
            self.form(&Editing::New, &pal, window, cx).into_any_element()
        } else {
            div()
                .id("workspace-new")
                .flex()
                .items_center()
                .gap(px(8.))
                .w_full()
                .px(px(6.))
                .pt(px(7.))
                .pb(px(5.))
                .mt(px(3.))
                .border_t_1()
                .border_color(pal.border)
                .rounded(px(6.))
                .text_color(pal.muted)
                .when(can_create, |d| d.cursor_pointer().hover(|s| s.text_color(pal.text)))
                .when(!can_create, |d| d.opacity(0.5))
                .child(icons::icon("plus", 14., pal.muted))
                .child(if can_create { "New workspace" } else { "New workspace (30 at most)" })
                .when(can_create, |d| d.on_click(cx.listener(|this, _, window, cx| this.edit(Some(Editing::New), window, cx))))
                .into_any_element()
        };
        div()
            .id("workspace-switcher")
            .key_context("WorkspaceSwitcher")
            .track_focus(&self.focus)
            .relative()
            .w(px(280.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(8.))
            .bg(pal.pane)
            .border_1()
            .border_color(pal.control_border)
            .shadow(vec![BoxShadow::new(px(0.), px(7.), rgba(0x00000055).into()).blur_radius(px(24.))])
            .text_color(pal.text)
            .text_size(px(12.5))
            .line_height(px(18.75))
            .font_family(".SystemUIFont")
            .occlude()
            .on_key_down(cx.listener(Self::key_down))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                let hovered = *hovered;
                let _ = this.ribbon.update(cx, |ribbon, cx| ribbon.switcher_hovered(hovered, cx));
            }))
            // A press elsewhere closes it; the button's own press keeps or toggles it.
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                let on_button = this.ribbon.upgrade().is_some_and(|r| r.read(cx).button_bounds("workspaces", cx).is_some_and(|b| b.contains(&event.position)));
                if !on_button {
                    this.close(window, cx);
                }
            }))
            .child(heading)
            .child(rows)
            .child(footer)
            .child({
                let drawn = self.drawn.clone();
                canvas(move |b, _, _| drawn.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
            })
    }
}
