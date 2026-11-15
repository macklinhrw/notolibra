//! The palette's Commands mode (⌘P and ⇧⌘P; docs/keymaps.md) and its
//! scopes, which ⇥ and ⇧⇥ (or the chip) switch:
//!
//! - **Commands**: every registry action the focused pane can run, matched
//!   as you type, each with its keys in the active mode, as Superhuman's
//!   and Zed's palettes teach them.
//! - **Artboard** (opened from a board; the board's ⇧⌘P opens it): the
//!   Artboard's own action registry (`artboard::actions`), with its PureRef
//!   keys, run on the board that had focus.
//! - **Recently closed** (`Space d U`): the tabs closed this session,
//!   newest first; ↵ reopens one where it was.
//!
//! ↑ ↓ choose, ↵ runs on the pane that had focus, Esc closes. What can run
//! is read once, when the palette opens: the focused view's dispatch path
//! (`Window::available_actions`) before the palette takes the focus.

use super::ToolEvent;
use super::lens_chrome::{self as chrome, Look};
use crate::keymap::{self, Action};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::collections::HashSet;
use std::rc::Rc;
use ui::StyledExt as _;

/// Rows shown at most.
const LIMIT: usize = 80;

/// What a row does.
#[derive(Clone, Debug, PartialEq)]
enum Run {
    /// A registry action (its gpui name).
    Action(&'static str),
    /// An Artboard action, by its id in `artboard::actions`.
    Board(&'static str),
    /// Reopens the `n`th most recently closed tab.
    Reopen(usize),
}

/// A command the palette can run.
#[derive(Clone)]
struct Command {
    /// The registry id (for its keys), if it has one.
    id: &'static str,
    run: Run,
    title: SharedString,
    group: SharedString,
    /// Keys shown as they are (the Artboard's).
    keys: Option<String>,
}

/// The Commands mode's scopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Commands,
    Artboard,
    Closed,
}

impl Scope {
    fn label(self) -> &'static str {
        match self {
            Scope::Commands => "Commands",
            Scope::Artboard => "Artboard",
            Scope::Closed => "Recently closed",
        }
    }
}

/// A closed tab, as the Recently closed scope lists it.
#[derive(Clone, Debug)]
pub struct ClosedRow {
    pub title: String,
    pub kind: String,
}

pub struct CommandsView {
    field: Entity<ui::TextInput>,
    query: String,
    scope: Scope,
    /// The scopes offered (Artboard only from a board).
    scopes: Vec<Scope>,
    lists: Rc<Vec<(Scope, Vec<Command>)>>,
    commands: Rc<Vec<Command>>,
    /// The query's matches: the command and its title's matched characters.
    found: Vec<(usize, Vec<usize>)>,
    active: usize,
    /// Where focus was when the palette opened; the command runs there.
    origin: Option<FocusHandle>,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<ToolEvent> for CommandsView {}

/// The registry's palette actions that `available` (gpui action names) can run.
fn commands(registry: &keymap::Registry, available: &HashSet<&'static str>) -> Vec<Command> {
    registry
        .actions
        .iter()
        .filter(|a: &&Action| a.palette && !a.display_only() && available.contains(a.action))
        .map(|a| Command { id: a.id, run: Run::Action(a.action), title: a.title.into(), group: a.group.label().into(), keys: None })
        .collect()
}

/// The Artboard's own actions (its palette's list), with their keys.
fn board_commands() -> Vec<Command> {
    artboard::actions::ACTIONS
        .iter()
        .filter(|a| !artboard::actions::MODE_ONLY.contains(&a.id) && a.id != "palette")
        .map(|a| Command {
            id: "",
            run: Run::Board(a.id),
            title: a.label.into(),
            group: format!("Artboard · {}", a.category.as_str()).into(),
            keys: artboard::actions::shortcut(a, true),
        })
        .collect()
}

/// The recently closed tabs, newest first.
fn closed_commands(closed: &[ClosedRow]) -> Vec<Command> {
    closed
        .iter()
        .enumerate()
        .map(|(n, c)| Command {
            id: "",
            run: Run::Reopen(n),
            title: c.title.clone().into(),
            group: format!("Recently closed · {}", c.kind).into(),
            keys: None,
        })
        .collect()
}

/// The commands matching `query`, best first (word starts and runs score
/// higher, as the Artboard's palette ranks): index and matched characters.
fn rank(commands: &[Command], query: &str) -> Vec<(usize, Vec<usize>)> {
    rank_in(commands, query, true)
}

/// [`rank`]; without `sorted`, an empty query keeps the list's order (the
/// closed tabs, newest first).
fn rank_in(commands: &[Command], query: &str, sorted: bool) -> Vec<(usize, Vec<usize>)> {
    if query.trim().is_empty() {
        let mut all: Vec<usize> = (0..commands.len()).collect();
        if sorted {
            all.sort_by(|a, b| commands[*a].group.cmp(&commands[*b].group).then_with(|| commands[*a].title.cmp(&commands[*b].title)));
        }
        return all.into_iter().take(LIMIT).map(|i| (i, Vec::new())).collect();
    }
    let mut found: Vec<(i64, usize, Vec<usize>)> = commands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let text = format!("{} {} {}", c.title, c.group, c.id);
            artboard::actions::fuzzy_score(query, &text)
                .map(|(score, positions)| (score, i, positions.into_iter().filter(|p| *p < c.title.chars().count()).collect()))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| commands[a.1].title.cmp(&commands[b.1].title)));
    found.into_iter().take(LIMIT).map(|(_, i, p)| (i, p)).collect()
}

impl CommandsView {
    /// The view for what `available` can run; `origin` had the focus.
    /// `closed` are the recently closed tabs, newest first.
    pub fn new(
        available: HashSet<&'static str>,
        origin: Option<FocusHandle>,
        closed: Vec<ClosedRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = keymap::registry(cx).map(|r| commands(&r, &available)).unwrap_or_default();
        let on_board = available.contains("palette_commands::RunBoardCommand");
        let mut lists = vec![(Scope::Commands, list.clone())];
        if on_board {
            lists.push((Scope::Artboard, board_commands()));
        }
        lists.push((Scope::Closed, closed_commands(&closed)));
        let scopes = lists.iter().map(|(s, _)| *s).collect();
        let weak = cx.entity().downgrade();
        let field = cx.new(|cx| {
            let changed = weak.clone();
            let mut field = ui::TextInput::sized("Search commands…", "", 19., window, cx, move |text, _, cx| {
                let _ = changed.update(cx, |this, cx| {
                    this.query = text;
                    this.found = rank_in(&this.commands, &this.query, this.scope != Scope::Closed);
                    this.active = 0;
                    this.scroll.scroll_to_item(0);
                    cx.notify();
                });
            });
            let keys = weak.clone();
            field.on_key(move |key, window, cx| keys.update(cx, |this, cx| this.key(key, window, cx)).unwrap_or(false));
            field
        });
        let commands = Rc::new(list);
        let found = rank(&commands, "");
        CommandsView {
            field,
            query: String::new(),
            scope: Scope::Commands,
            scopes,
            lists: Rc::new(lists),
            commands,
            found,
            active: 0,
            origin,
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn field(&self) -> Entity<ui::TextInput> {
        self.field.clone()
    }

    pub fn scope(&self) -> Scope {
        self.scope
    }

    /// Shows `scope` (when offered), its matches for the query typed.
    pub fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        let Some((_, list)) = self.lists.iter().find(|(s, _)| *s == scope) else { return };
        self.scope = scope;
        self.commands = Rc::new(list.clone());
        self.found = rank_in(&self.commands, &self.query, scope != Scope::Closed);
        self.active = 0;
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    /// ⇥ and ⇧⇥: the next or previous scope.
    pub fn cycle_scope(&mut self, step: isize, cx: &mut Context<Self>) {
        let at = self.scopes.iter().position(|s| *s == self.scope).unwrap_or(0) as isize;
        let n = self.scopes.len() as isize;
        let next = self.scopes[((at + step).rem_euclid(n)) as usize];
        self.set_scope(next, cx);
    }

    /// The rows' titles, for checks.
    pub fn titles_for_test(&self) -> Vec<String> {
        self.found.iter().map(|(i, _)| self.commands[*i].title.to_string()).collect()
    }

    fn key(&mut self, key: ui::InputKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let last = self.found.len().saturating_sub(1);
        match key {
            // The caret keeps ← and →.
            ui::InputKey::Left | ui::InputKey::Right => return false,
            ui::InputKey::Up => self.active = self.active.saturating_sub(1),
            ui::InputKey::Down => self.active = (self.active + 1).min(last),
            ui::InputKey::PageUp => self.active = self.active.saturating_sub(8),
            ui::InputKey::PageDown => self.active = (self.active + 8).min(last),
            ui::InputKey::Enter { .. } => {
                self.run(self.active, window, cx);
                return true;
            }
            ui::InputKey::Escape => {
                cx.emit(ToolEvent::Close);
                return true;
            }
        }
        self.scroll.scroll_to_item(self.active);
        cx.notify();
        true
    }

    /// ⌘1–⌘9 in the palette: the row.
    pub fn open_nth(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.run(n, window, cx);
    }

    /// Closes the palette, gives the focus back, and runs row `at`'s command there.
    fn run(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(command) = self.found.get(at).map(|(i, _)| self.commands[*i].clone()) else { return };
        let name = match command.run {
            Run::Action(name) => name,
            Run::Board(id) => {
                crate::board_commands::choose(id);
                "palette_commands::RunBoardCommand"
            }
            Run::Reopen(n) => {
                log::info!("commands: reopen closed tab {n}");
                cx.emit(ToolEvent::Close);
                window.defer(cx, move |window, cx| {
                    if let Some(workspace) = crate::workspace::current() {
                        workspace.update(cx, |ws, cx| ws.reopen_closed(n, window, cx));
                    }
                });
                return;
            }
        };
        let action = match cx.build_action(name, None) {
            Ok(action) => action,
            Err(error) => {
                log::error!("commands: {}: {error}", command.id);
                return;
            }
        };
        log::info!("commands: {}", if command.id.is_empty() { name } else { command.id });
        cx.emit(ToolEvent::Close);
        let origin = self.origin.clone();
        window.defer(cx, move |window, cx| {
            if let Some(origin) = origin {
                window.focus(&origin, cx);
            }
            window.dispatch_action(action, cx);
        });
    }
}

/// A row's keys in the active mode: its first key, and in Vim mode its
/// first Vim key as well (`⌘\  ⌃W v`).
fn hints(id: &str, cx: &App) -> Option<AnyElement> {
    let key = keymap::hint(id, cx);
    let vim = (keymap::mode(cx) == keymap::Mode::Vim).then(|| keymap::vim_hint(id, cx)).flatten().filter(|v| Some(v) != key.as_ref());
    if key.is_none() && vim.is_none() {
        return None;
    }
    Some(
        div()
            .flex()
            .gap(px(6.))
            .children(key.map(ui::Kbd::new))
            .children(vim.map(|v| div().font_family(ui::MONO).text_size(px(11.)).child(v)))
            .into_any_element(),
    )
}

impl Render for CommandsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let look = Look::of(&c);
        let active = self.active.min(self.found.len().saturating_sub(1));
        let rows: Vec<AnyElement> = self
            .found
            .iter()
            .enumerate()
            .map(|(row, (i, positions))| {
                let command = &self.commands[*i];
                let keys = match &command.keys {
                    Some(keys) => Some(ui::Kbd::new(keys.clone()).into_any_element()),
                    None if !command.id.is_empty() => hints(command.id, cx),
                    None => None,
                };
                ui::MenuRow::new(("command-row", row), command.title.clone())
                    .matches(positions.clone())
                    .detail(command.group.clone())
                    // The ⌘ key, and in Vim mode the Vim key beside it.
                    .when_some(keys, |r, keys| r.hint(keys))
                    .active(row == active)
                    .on_click(cx.listener(move |this, _, window, cx| this.run(row, window, cx)))
                    .into_any_element()
            })
            .collect();
        let empty = rows.is_empty();
        let mode = keymap::mode(cx);
        let run = if self.scope == Scope::Closed { "reopen" } else { "run" };
        let count = match self.scope {
            Scope::Closed => format!("{} closed tabs", self.commands.len()),
            _ => format!("{} keys · {} commands", mode.label(), self.commands.len()),
        };
        let footer = chrome::footer(&look, &[("↑↓", "choose"), ("↩", run), ("⇥", "scope"), ("esc", "close")])
            .child(div().flex_1())
            .child(div().font_family(ui::MONO).text_size(px(10.5)).child(count));
        // The scope chip: a click goes to the next scope, as ⇥ does.
        let chip = div()
            .id("palette-commands-scope")
            .px(px(8.))
            .py(px(2.))
            .rounded(px(6.))
            .border_1()
            .border_color(c.floating_edge())
            .text_size(px(11.5))
            .text_color(look.fg)
            .cursor_pointer()
            .hover(|d| d.bg(c.floating_hover()))
            .child(self.scope.label())
            .on_click(cx.listener(|this, _, _, cx| this.cycle_scope(1, cx)));
        let (empty_title, empty_text) = match self.scope {
            Scope::Closed => ("No recently closed tabs", "Tabs closed this session show here."),
            Scope::Artboard => ("No Artboard commands found", "They run on the board that had focus."),
            Scope::Commands => ("No commands found", "Commands run on the pane that had focus."),
        };
        div()
            .id("palette-commands")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .text_color(look.fg)
            .font_family(ui::FONT)
            .text_style(ui::Type::Body)
            .child(chrome::header(&look, Some(self.scope.label().into()), &self.field, chip))
            .child(
                div()
                    .id("palette-commands-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .p(px(6.))
                    .children(rows)
                    .when(empty, |list| list.child(ui::EmptyState::new(empty_title).icon("command").description(empty_text).py(px(48.)))),
            )
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::{ClosedRow, board_commands, closed_commands, commands, rank, rank_in};
    use crate::keymap::Registry;
    use std::collections::HashSet;

    #[test]
    fn lists_what_the_pane_can_run_and_ranks_by_title() {
        let registry = Registry::defaults();
        let available: HashSet<&'static str> =
            ["pane_workspace::SplitRight", "pane_workspace::SplitDown", "code_editor::ToggleWordWrap", "note_editor::CharLeft"]
                .into_iter()
                .collect();
        let list = commands(&registry, &available);
        let ids: Vec<&str> = list.iter().map(|c| c.id).collect();
        // Cursor motions stay out; ⌥-letter commands are in.
        assert_eq!(ids.len(), 3, "{ids:?}");
        assert!(ids.contains(&"code::ToggleWordWrap"));
        let found = rank(&list, "split down");
        assert_eq!(list[found[0].0].id, "pane::SplitDown");
        assert!(!found[0].1.is_empty());
        assert!(rank(&list, "zzzz").is_empty());
    }

    #[test]
    fn the_artboard_and_recently_closed_scopes() {
        let board = board_commands();
        assert!(board.len() > 40, "{}", board.len());
        assert!(board.iter().all(|c| c.group.starts_with("Artboard · ")));
        // Its own palette and mode controls stay out.
        assert!(board.iter().all(|c| c.title != "Command palette"));
        let found = rank(&board, "duplicate");
        assert_eq!(board[found[0].0].title.as_ref(), "Duplicate");
        assert_eq!(board[found[0].0].keys.as_deref(), Some("⌘D"));
        let closed = closed_commands(&[
            ClosedRow { title: "Newest".into(), kind: "note".into() },
            ClosedRow { title: "Older".into(), kind: "web".into() },
        ]);
        // Newest first with no query, as closed.
        let order: Vec<&str> = rank_in(&closed, "", false).iter().map(|(i, _)| closed[*i].title.as_ref()).collect();
        assert_eq!(order, vec!["Newest", "Older"]);
    }
}
