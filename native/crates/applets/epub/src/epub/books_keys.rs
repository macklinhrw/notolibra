//! The Books library by keyboard (docs/keymaps.md → Books), in both modes:
//!
//! - **The shelf.** A cursor over what the body shows (Continue reading
//!   cards, folder tiles, then the books, a grid or a list): ← → (`h` `l`)
//!   one item, ↑ ↓ (`k` `j`) a row of the grid, Home End (`gg` `G`),
//!   ↵ (Space in regular mode) opens a book or a folder, `v` opens a book
//!   in a split to the right; past the last item the next page of 50.
//!   PgDn PgUp (⌃F ⌃B) turn those pages.
//! - **Up and around.** ⌘↑ (`-`, netrw's) goes to the folder above (Home
//!   from Continue reading and Recently added), the cursor on the folder it
//!   came from. ⇥ moves the cursor to the folders sidebar and back
//!   (showing it if hidden), where ↑ ↓ choose, ← folds or goes to the
//!   parent, → unfolds, ↵ opens. ⌘F (`/`) searches, `Space e g` is Go to
//!   folder; ↵ or ↓ in either field moves to the results. Esc leaves the
//!   sidebar, clears a search, then hides the cursor.
//! - **The view's settings** (Commands; `Space e` in Vim mode): the order
//!   (`o`), grid or list (`l`), books in subfolders (`s`), the sidebar (`t`).
//! - **Hints** (Vim mode's `f`): every control in the pane by its label.

use super::books::{BooksPane, BooksPaneEvent, View};
use crate::vim_mode::EditorKey;
use gpui_kit::*;

actions!(
    books_pane,
    [
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        MoveFirst,
        MoveLast,
        Open,
        OpenBeside,
        Parent,
        NextPage,
        PreviousPage,
        FocusSearch,
        GoToFolder,
        SwitchSide,
        Back,
        CycleOrder,
        ToggleLayout,
        ToggleNested,
        ToggleFolders,
        Hints
    ]
);

/// What a cursor stop on the shelf opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A book, by its vault path.
    Book(String),
    /// A folder's tile, by its shelf path.
    Folder(String),
}

/// One stop on the shelf as last drawn: what it is and the block (a row
/// of cards, a grid, a list) it sits in.
#[derive(Clone, Debug)]
pub struct Slot {
    pub item: Item,
    /// The block's first slot, its length and its columns (1 for a list).
    pub start: usize,
    pub len: usize,
    pub columns: usize,
    /// A block of books under a heading (not Continue reading or folders).
    pub section: bool,
}

/// Where the cursor goes once the next frame lays the shelf out.
#[derive(Clone, Debug, PartialEq)]
pub enum Aim {
    First,
    Last,
    /// The first book of the page's sections (after a page turn or a search).
    PageStart,
    Item(Item),
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
}

/// A row of the folders sidebar.
#[derive(Clone, Debug, PartialEq)]
pub enum RailRow {
    View(View),
    Folder(usize),
}

impl BooksPane {
    /// The shelf's keyboard state after a frame laid it out: aims resolve,
    /// the cursor stays on the shelf.
    pub(super) fn settle_cursor(&mut self, slots: Vec<Slot>) {
        if let Some(aim) = self.keys.aim.take() {
            let found = match &aim {
                Aim::First => (!slots.is_empty()).then_some(0),
                Aim::Last => slots.len().checked_sub(1),
                Aim::PageStart => slots.iter().position(|s| s.section).or((!slots.is_empty()).then_some(0)),
                Aim::Item(item) => slots.iter().position(|s| s.item == *item).or((!slots.is_empty()).then_some(0)),
            };
            if found.is_some() {
                self.keys.cursor = found;
                self.keys.reveal.request();
            }
        }
        if let Some(at) = self.keys.cursor
            && at >= slots.len()
        {
            self.keys.cursor = slots.len().checked_sub(1);
        }
        self.keys.slots = slots;
    }

    /// The shelf stop the cursor is on, when the shelf has the keys.
    pub(super) fn cursor_at(&self, window: &Window) -> Option<usize> {
        (!self.keys.on_rail && self.keys.focus.is_focused(window)).then_some(self.keys.cursor).flatten()
    }

    /// The sidebar row the cursor is on, when the sidebar has the keys.
    pub(super) fn rail_cursor_at(&self, window: &Window) -> Option<usize> {
        (self.keys.on_rail && self.keys.focus.is_focused(window)).then_some(self.keys.rail_cursor).flatten()
    }

    /// The sidebar's rows, top to bottom, as drawn without a Go to folder
    /// query (whose field takes its own ↑ ↓ ↵).
    pub(super) fn rail_rows(&self) -> Vec<RailRow> {
        let mut rows = vec![RailRow::View(View::Home), RailRow::View(View::Reading), RailRow::View(View::Added)];
        self.visit_tree(0, &mut |f| rows.push(RailRow::Folder(f)));
        rows
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.keys.focus.clone()
    }

    /// Focus on the shelf, the cursor at `aim`.
    pub(super) fn focus_shelf(&mut self, aim: Option<Aim>, window: &mut Window, cx: &mut Context<Self>) {
        self.keys.on_rail = false;
        if aim.is_some() {
            self.keys.aim = aim;
        }
        window.focus(&self.keys.focus, cx);
        cx.notify();
    }

    fn step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        if self.keys.on_rail {
            self.rail_step(step, window, cx);
        } else {
            self.shelf_step(step, cx);
        }
    }

    fn shelf_step(&mut self, step: Step, cx: &mut Context<Self>) {
        let slots = &self.keys.slots;
        let n = slots.len();
        if n == 0 {
            return;
        }
        let Some(at) = self.keys.cursor.filter(|&i| i < n) else {
            self.keys.cursor = Some(if matches!(step, Step::Last | Step::Up | Step::Left) { n - 1 } else { 0 });
            self.keys.reveal.request();
            cx.notify();
            return;
        };
        let slot = &slots[at];
        let (index, columns) = (at - slot.start, slot.columns.max(1));
        let column = index % columns;
        let last_row = (slot.len - 1) / columns;
        let next = match step {
            Step::First => Some(0),
            Step::Last => Some(n - 1),
            Step::Left => at.checked_sub(1),
            Step::Right => (at + 1 < n).then_some(at + 1),
            Step::Down if index / columns < last_row => Some(slot.start + (index + columns).min(slot.len - 1)),
            // Below a block: the next block, in the same column where it has one.
            Step::Down => slots.get(slot.start + slot.len).map(|next| next.start + column.min(next.len - 1)),
            Step::Up if index >= columns => Some(at - columns),
            Step::Up => slot.start.checked_sub(1).map(|end| {
                let above = &slots[end];
                let row = ((above.len - 1) / above.columns.max(1)) * above.columns.max(1);
                above.start + (row + column).min(above.len - 1)
            }),
        };
        match next {
            Some(next) => {
                self.keys.cursor = Some(next);
                self.keys.reveal.request();
            }
            // Past either end: the next or previous page of books, if any.
            None if matches!(step, Step::Right | Step::Down) && self.page + 1 < self.keys.pages => {
                self.turn_page(1, cx);
                self.keys.aim = Some(Aim::PageStart);
            }
            None if matches!(step, Step::Left | Step::Up) && self.page > 0 => {
                self.turn_page(-1, cx);
                self.keys.aim = Some(Aim::Last);
            }
            None => {}
        }
        cx.notify();
    }

    fn rail_step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rail_rows();
        if rows.is_empty() {
            return;
        }
        let at = self.keys.rail_cursor.filter(|&i| i < rows.len());
        let row = at.map(|i| rows[i].clone());
        let next = match (step, at) {
            (Step::First, _) | (Step::Down | Step::Right, None) => Some(0),
            (Step::Last, _) | (Step::Up | Step::Left, None) => Some(rows.len() - 1),
            (Step::Down, Some(i)) => Some((i + 1).min(rows.len() - 1)),
            (Step::Up, Some(i)) => Some(i.saturating_sub(1)),
            // ← folds an open folder, else goes to its parent's row.
            (Step::Left, Some(i)) => match row {
                Some(RailRow::Folder(f))
                    if self.open.contains(&self.shelf.folders[f].path) && !self.shelf.folders[f].children.is_empty() =>
                {
                    self.open.remove(&self.shelf.folders[f].path.clone());
                    self.save(cx);
                    Some(i)
                }
                Some(RailRow::Folder(f)) => {
                    self.shelf.folders[f].parent.and_then(|p| rows.iter().position(|r| *r == RailRow::Folder(p))).or(Some(i))
                }
                _ => Some(i),
            },
            // → unfolds a folded folder, else opens the row.
            (Step::Right, Some(i)) => match row {
                Some(RailRow::Folder(f))
                    if !self.open.contains(&self.shelf.folders[f].path) && !self.shelf.folders[f].children.is_empty() =>
                {
                    self.open.insert(self.shelf.folders[f].path.clone());
                    self.save(cx);
                    Some(i)
                }
                _ => {
                    self.open_rail_row(window, cx);
                    return;
                }
            },
        };
        self.keys.rail_cursor = next;
        self.keys.reveal.request();
        cx.notify();
    }

    fn open_rail_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rail_rows();
        let Some(row) = self.keys.rail_cursor.and_then(|i| rows.get(i)).cloned() else { return };
        let view = match row.clone() {
            RailRow::View(view) => view,
            RailRow::Folder(f) => View::Folder(self.shelf.folders[f].path.clone()),
        };
        let over = self.rail_over;
        self.go(view, window, cx);
        // A sidebar over a narrow pane closes as it opens a folder: the
        // keys go back to the shelf.
        if over {
            self.focus_shelf(Some(Aim::First), window, cx);
        } else {
            self.keys.rail_cursor = self.rail_rows().iter().position(|r| *r == row);
        }
    }

    fn open(&mut self, beside: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.keys.on_rail {
            self.open_rail_row(window, cx);
            return;
        }
        let Some(slot) = self.keys.cursor.and_then(|i| self.keys.slots.get(i)).cloned() else {
            self.shelf_step(Step::First, cx);
            return;
        };
        match slot.item {
            Item::Book(path) => {
                let options = crate::host::LinkOptions { keep: true, side: beside, ..Default::default() };
                cx.emit(BooksPaneEvent::Open { path, options });
            }
            Item::Folder(path) => {
                self.go(View::Folder(path), window, cx);
                self.keys.aim = Some(Aim::First);
            }
        }
    }

    /// ⌘↑, `-`: the folder above, the cursor on the one left.
    fn parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (view, from) = match &self.view {
            View::Folder(path) => {
                let parent = self.shelf.find(path).and_then(|f| self.shelf.folders[f].parent).filter(|&p| p != 0);
                (parent.map_or(View::Home, |p| View::Folder(self.shelf.folders[p].path.clone())), Some(Item::Folder(path.clone())))
            }
            View::Reading | View::Added => (View::Home, None),
            View::Home => {
                crate::vim_layer::say("This is the top of the library", window, cx);
                return;
            }
        };
        self.go(view, window, cx);
        self.keys.on_rail = false;
        self.keys.aim = Some(from.map_or(Aim::First, Aim::Item));
    }

    /// ⇥: the cursor to the folders sidebar (shown if hidden) and back.
    fn switch_side(&mut self, cx: &mut Context<Self>) {
        let narrow = f32::from(self.width.get()) <= super::books::NARROW;
        if self.keys.on_rail {
            self.keys.on_rail = false;
            if narrow {
                self.rail_over = false;
            }
        } else {
            if narrow {
                self.rail_over = true;
            } else if !self.rail {
                self.rail = true;
                self.save(cx);
            }
            self.keys.on_rail = true;
            if self.keys.rail_cursor.is_none() {
                // The row of the view shown.
                let rows = self.rail_rows();
                let here = match &self.view {
                    View::Folder(path) => self.shelf.find(path).map(RailRow::Folder),
                    view => Some(RailRow::View(view.clone())),
                };
                self.keys.rail_cursor = here.and_then(|h| rows.iter().position(|r| *r == h)).or(Some(0));
            }
        }
        self.keys.reveal.request();
        cx.notify();
    }

    /// Esc: leave the sidebar, then clear a search, then hide the cursor.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keys.on_rail {
            self.switch_side(cx);
        } else if !self.query.is_empty() {
            self.clear_search(window, cx);
        } else {
            self.keys.cursor = None;
        }
        cx.notify();
    }

    fn cycle_order(&mut self, cx: &mut Context<Self>) {
        use super::books::Order;
        let next = match self.order {
            Order::Recent => Order::Title,
            Order::Title => Order::Added,
            Order::Added => Order::Recent,
        };
        self.set_order(next, cx);
        self.keys.aim = Some(Aim::First);
    }

    fn toggle_layout(&mut self, cx: &mut Context<Self>) {
        self.list = !self.list;
        self.save(cx);
        cx.notify();
    }

    fn focus_goto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let narrow = f32::from(self.width.get()) <= super::books::NARROW;
        if narrow {
            self.rail_over = true;
        } else if !self.rail {
            self.rail = true;
            self.save(cx);
        }
        ::ui::focus_input(&self.goto, window, cx);
        cx.notify();
    }

    // ---- hints ----

    fn show_hints(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keys.hints = crate::hints::NativeHints::collect(window, self.keys.bounds.get(), Vec::new());
        if self.keys.hints.is_none() {
            crate::vim_layer::say("Nothing to click here", window, cx);
        }
        cx.notify();
    }

    /// Registers the library with Vim mode's interceptor: while hints show,
    /// every key is theirs.
    pub(super) fn register_vim(&self, cx: &mut Context<Self>) {
        let pane = cx.weak_entity();
        crate::vim_mode::register(&self.keys.focus, move |keystroke, window, cx| {
            pane.update(cx, |pane, cx| {
                if pane.keys.hints.is_none() {
                    return EditorKey::Off;
                }
                if let Some(action) = super::keys::hint_key(&mut pane.keys.hints, keystroke) {
                    super::keys::activate_later(action, window, cx);
                }
                cx.notify();
                EditorKey::Taken
            })
            .unwrap_or(EditorKey::Off)
        });
    }

    /// The hints' labels, for verification runs.
    pub fn hints_for_test(&self) -> Option<Vec<String>> {
        self.keys.hints.as_ref().map(|h| h.items.iter().map(|i| i.label.clone()).collect())
    }

    /// The shelf's cursor (its item) and whether the sidebar has the keys,
    /// for verification runs.
    pub fn cursor_for_test(&self) -> (Option<Item>, bool, Option<usize>) {
        (self.keys.cursor.and_then(|i| self.keys.slots.get(i)).map(|s| s.item.clone()), self.keys.on_rail, self.keys.rail_cursor)
    }

    pub(super) fn render_hints(&self, cx: &App) -> Option<AnyElement> {
        self.keys.hints.as_ref().map(|h| h.render(self.keys.bounds.get(), cx))
    }

    /// The actions above, on the pane.
    pub(super) fn key_listeners(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        root.on_action(cx.listener(|this, _: &MoveLeft, window, cx| this.step(Step::Left, window, cx)))
            .on_action(cx.listener(|this, _: &MoveRight, window, cx| this.step(Step::Right, window, cx)))
            .on_action(cx.listener(|this, _: &MoveUp, window, cx| this.step(Step::Up, window, cx)))
            .on_action(cx.listener(|this, _: &MoveDown, window, cx| this.step(Step::Down, window, cx)))
            .on_action(cx.listener(|this, _: &MoveFirst, window, cx| this.step(Step::First, window, cx)))
            .on_action(cx.listener(|this, _: &MoveLast, window, cx| this.step(Step::Last, window, cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| this.open(false, window, cx)))
            .on_action(cx.listener(|this, _: &OpenBeside, window, cx| this.open(true, window, cx)))
            .on_action(cx.listener(|this, _: &Parent, window, cx| this.parent(window, cx)))
            .on_action(cx.listener(|this, _: &NextPage, _, cx| {
                if this.page + 1 < this.keys.pages {
                    this.turn_page(1, cx);
                    this.keys.aim = Some(Aim::PageStart);
                }
            }))
            .on_action(cx.listener(|this, _: &PreviousPage, _, cx| {
                if this.page > 0 {
                    this.turn_page(-1, cx);
                    this.keys.aim = Some(Aim::PageStart);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| ::ui::focus_input(&this.search, window, cx)))
            .on_action(cx.listener(|this, _: &GoToFolder, window, cx| this.focus_goto(window, cx)))
            .on_action(cx.listener(|this, _: &SwitchSide, _, cx| this.switch_side(cx)))
            .on_action(cx.listener(|this, _: &Back, window, cx| this.back(window, cx)))
            .on_action(cx.listener(|this, _: &CycleOrder, _, cx| this.cycle_order(cx)))
            .on_action(cx.listener(|this, _: &ToggleLayout, _, cx| this.toggle_layout(cx)))
            .on_action(cx.listener(|this, _: &ToggleNested, window, cx| {
                if this.folder().is_some_and(|f| !this.shelf.folders[f].children.is_empty()) {
                    let nested = !this.nested;
                    this.set_nested(nested, cx);
                } else {
                    crate::vim_layer::say("Only a folder with folders inside lists their books", window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleFolders, _, cx| {
                this.keys.on_rail = false;
                this.toggle_rail(cx);
            }))
            .on_action(cx.listener(|this, _: &Hints, window, cx| this.show_hints(window, cx)))
    }
}

/// The library's keyboard state (`BooksPane::keys`).
pub struct BooksKeys {
    pub focus: FocusHandle,
    /// The shelf as last drawn, and its cursor (an index into it).
    pub slots: Vec<Slot>,
    pub cursor: Option<usize>,
    pub aim: Option<Aim>,
    /// The sidebar has the keys, and its cursor (an index into `rail_rows`).
    pub on_rail: bool,
    pub rail_cursor: Option<usize>,
    /// Pages of books, as last drawn.
    pub pages: usize,
    pub list_scroll: ScrollHandle,
    pub rail_scroll: ScrollHandle,
    pub reveal: super::keys::Reveal,
    pub hints: Option<crate::hints::NativeHints>,
    /// The pane's bounds, as last painted.
    pub bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
}

impl BooksKeys {
    pub fn new(cx: &mut App) -> Self {
        BooksKeys {
            focus: cx.focus_handle(),
            slots: Vec::new(),
            cursor: None,
            aim: None,
            on_rail: false,
            rail_cursor: None,
            pages: 1,
            list_scroll: ScrollHandle::new(),
            rail_scroll: ScrollHandle::new(),
            reveal: Default::default(),
            hints: None,
            bounds: Default::default(),
        }
    }
}
