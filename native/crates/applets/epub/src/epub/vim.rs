//! The EPUB reader's keys beyond turning pages (docs/keymaps.md → Readers;
//! docs/research/keymaps.md §5.9), in both modes:
//!
//! - **Find** (⌘F ⌘G ⇧⌘G; Vim's `/` `n` `N`): a field over the page's top;
//!   the book's worker searches what the pages show, a section at a time
//!   from the current one (`epub_engine::Command::Find`), and each match is
//!   marked under the text and turned to as the read-aloud sentence is.
//! - **Zoom** (⌘+ ⌘− ⌘0; `zi` `zo` `z0`): the text size, as the settings'
//!   stepper changes it.
//! - **History** (⌘[ ⌘]; `H` `L`, ⌃O ⌃I, through the workspace's
//!   `pane::GoBack`): every jump that isn't a page turn (contents, links,
//!   find, `gg` `G`, the progress bar) is remembered, as a browser does.
//! - **Go to page** (⌥⌘G; Vim's *N*`G`): page N of this chapter, as the
//!   footer counts them (a fixed-layout book's page N of the book).

use super::EpubPane;
use ::ui::StyledExt as _;
use epub_engine::{Command, Place, Target};
use gpui_kit::*;

actions!(epub_pane, [Find, FindNext, FindPrevious, ZoomIn, ZoomOut, ZoomReset, GoToPage]);

/// The reader's find, history and Go to page state.
#[derive(Default)]
pub struct EpubVim {
    find: Option<FindState>,
    /// Reading positions (CFIs) behind and ahead.
    back: Vec<String>,
    forward: Vec<String>,
    /// Going back or forward: the next spread isn't a new jump.
    stepping: bool,
    /// The last find's request number.
    request: u64,
}

struct FindState {
    field: Entity<::ui::TextInput>,
    query: String,
    request: u64,
    /// Matches found so far: range CFI and spread, in reading order from
    /// the section the find began in.
    hits: Vec<(String, Place)>,
    /// Sections searched, with their hits (sorted into reading order).
    done: bool,
    current: Option<usize>,
    /// The first match at or after where the find began is shown when it
    /// arrives.
    shown: bool,
}

impl EpubPane {
    /// The spread changed (`handle`): a jump that isn't a page turn or a
    /// new layout is remembered for Back.
    pub(super) fn vim_moved(&mut self, old: Option<(Place, Option<Place>, Option<Place>, u64, String)>, new: (Place, u64)) {
        let Some((place, next, previous, generation, cfi)) = old else { return };
        if std::mem::take(&mut self.vim.stepping)
            || cfi.is_empty()
            || generation != new.1
            || new.0 == place
            || Some(new.0) == next
            || Some(new.0) == previous
        {
            return;
        }
        if self.vim.back.last() != Some(&cfi) {
            self.vim.back.push(cfi);
        }
        self.vim.forward.clear();
    }

    /// Back (`direction` < 0) or forward in the reader's history.
    pub fn history(&mut self, direction: i32, cx: &mut Context<Self>) {
        let here = self.current().map(|s| s.info.cfi.clone()).unwrap_or_default();
        let (from, to) =
            if direction < 0 { (&mut self.vim.back, &mut self.vim.forward) } else { (&mut self.vim.forward, &mut self.vim.back) };
        let Some(cfi) = from.pop() else { return };
        if !here.is_empty() {
            to.push(here);
        }
        self.vim.stepping = true;
        self.go_to(Target::Cfi(cfi), cx);
        cx.notify();
    }

    /// The history's lengths, for verification runs.
    pub fn history_for_test(&self) -> (usize, usize) {
        (self.vim.back.len(), self.vim.forward.len())
    }

    // ---- find ----

    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.vim.find.is_none() {
            let pane = cx.entity().downgrade();
            let field = cx.new(|cx| {
                let mut field = ::ui::TextInput::new("Find in book", "", window, cx, |_, _, _| {});
                let keys = pane.clone();
                field.on_key(move |key, window, cx| {
                    keys.update(cx, |pane, cx| match key {
                        ::ui::InputKey::Enter { shift, .. } => {
                            pane.find_again(!shift, cx);
                            true
                        }
                        ::ui::InputKey::Escape => {
                            pane.close_find(window, cx);
                            true
                        }
                        _ => false,
                    })
                    .unwrap_or(false)
                });
                field
            });
            self.vim.find =
                Some(FindState { field, query: String::new(), request: 0, hits: Vec::new(), done: false, current: None, shown: false });
        }
        if let Some(find) = &self.vim.find {
            ::ui::focus_input(&find.field, window, cx);
            window.dispatch_action(Box::new(::ui::InputSelectAll), cx);
        }
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.vim.find.take().is_some() {
            if self.reading.is_none()
                && let Some(worker) = &self.worker
            {
                worker.send(Command::Speaking(None));
                worker.send(Command::Find { request: 0, query: String::new(), from: 0 });
            }
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// Enter, ⌘G, `n` (`forward`) or ⇧⌘G, `N`: a new query searches the
    /// book; the same one moves to the next or previous match.
    fn find_again(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(find) = self.vim.find.as_mut() else { return };
        let query = find.field.read(cx).text(cx);
        if query.is_empty() {
            return;
        }
        if query != find.query {
            self.vim.request += 1;
            let request = self.vim.request;
            *find = FindState {
                field: find.field.clone(),
                query: query.clone(),
                request,
                hits: Vec::new(),
                done: false,
                current: None,
                shown: false,
            };
            let from = self.current().map_or(0, |s| s.place.section);
            if let Some(worker) = &self.worker {
                worker.send(Command::Find { request, query, from });
            }
            cx.notify();
            return;
        }
        let count = find.hits.len();
        if count == 0 {
            return;
        }
        let next = match find.current {
            Some(i) if forward => (i + 1) % count,
            Some(i) => (i + count - 1) % count,
            None => 0,
        };
        self.show_hit(next, cx);
    }

    /// Matches from the worker (`Event::Found`).
    pub(super) fn found(&mut self, request: u64, section: usize, hits: Vec<(String, Place)>, done: bool, cx: &mut Context<Self>) {
        let here = self.current().map(|s| s.place);
        let Some(find) = self.vim.find.as_mut().filter(|f| f.request == request) else { return };
        let _ = section;
        let current = find.current.and_then(|i| find.hits.get(i).map(|(cfi, _)| cfi.clone()));
        find.hits.extend(hits);
        // Reading order across the book, whichever section the find began
        // in; the match shown keeps its place in it.
        find.hits.sort_by_key(|(_, place)| (place.section, place.spread));
        find.current = current.and_then(|cfi| find.hits.iter().position(|(c, _)| *c == cfi));
        find.done = done;
        if !find.shown
            && let Some(first) = find
                .hits
                .iter()
                .position(|(_, place)| here.is_none_or(|h| (place.section, place.spread) >= (h.section, h.spread)))
                .or(done.then_some(0))
                .filter(|_| !find.hits.is_empty())
        {
            find.shown = true;
            self.show_hit(first, cx);
        } else if done && find.hits.is_empty() {
            let query = find.query.clone();
            self.notify_notice(format!("“{query}” isn’t in this book"), cx);
        }
        cx.notify();
    }

    fn show_hit(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(find) = self.vim.find.as_mut() else { return };
        let Some((cfi, _)) = find.hits.get(index).cloned() else { return };
        find.current = Some(index);
        if let Some(worker) = &self.worker {
            if self.reading.is_none() {
                // Marked under the text and turned to, as the sentence
                // being read aloud is.
                worker.send(Command::Speaking(Some(cfi)));
            } else {
                self.keep_in_view = None;
                worker.send(Command::GoTo(Target::Cfi(epub::cfi::collapse_str(&cfi, false))));
            }
        }
        cx.notify();
    }

    /// The find's matches and the one shown, for verification runs.
    pub fn find_for_test(&self) -> Option<(usize, Option<usize>, bool)> {
        self.vim.find.as_ref().map(|f| (f.hits.len(), f.current, f.done))
    }

    /// The find field, for verification runs.
    pub fn find_field_for_test(&self) -> Option<Entity<::ui::TextInput>> {
        self.vim.find.as_ref().map(|f| f.field.clone())
    }

    /// The find bar, over the page's top margin.
    pub(super) fn render_find(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let find = self.vim.find.as_ref()?;
        let c = ::ui::colors(cx);
        let status = match (find.query.is_empty(), find.hits.len(), find.current, find.done) {
            (true, ..) => String::new(),
            (false, 0, _, false) => "Searching…".into(),
            (false, 0, _, true) => "No matches".into(),
            (false, n, Some(i), done) => format!("{} of {n}{}", i + 1, if done { "" } else { "+" }),
            (false, n, None, done) => format!("{n}{}", if done { "" } else { "+" }),
        };
        let bar = ::ui::floating_surface(c)
            .rounded(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .p(px(4.))
            .w(px(380.))
            .child(div().flex_1().min_w_0().child(::ui::TextField::input(&find.field).small().leading_icon("search")))
            .child(div().text_style(::ui::Type::Small).text_color(c.muted_foreground).whitespace_nowrap().child(status))
            .child(
                ::ui::Button::new("epub-find-previous")
                    .icon("arrow-up")
                    .quiet()
                    .small()
                    .tooltip_with(crate::keymap::tip(::ui::Tip::new("Previous match"), "epub::FindPrevious", cx))
                    .on_click(cx.listener(|this, _, _, cx| this.find_again(false, cx))),
            )
            .child(
                ::ui::Button::new("epub-find-next")
                    .icon("arrow-down")
                    .quiet()
                    .small()
                    .tooltip_with(crate::keymap::tip(::ui::Tip::new("Next match"), "epub::FindNext", cx))
                    .on_click(cx.listener(|this, _, _, cx| this.find_again(true, cx))),
            )
            .child(
                ::ui::Button::new("epub-find-close")
                    .icon("x")
                    .quiet()
                    .small()
                    .tooltip_with(::ui::Tip::new("Close").shortcut("Esc"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            );
        Some(
            div()
                .absolute()
                .top(px(10.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(::ui::floating(bar.occlude(), px(8.)))
                .into_any_element(),
        )
    }

    // ---- zoom ----

    fn zoom(&mut self, step: Option<i32>, cx: &mut Context<Self>) {
        if self.opened.as_ref().is_some_and(|o| o.fixed) {
            self.notify_notice("A fixed-layout book keeps its own text size", cx);
            return;
        }
        let default = epub::preferences::ReaderPreferences::default().size;
        self.change_preferences(
            move |p| {
                p.size = match step {
                    Some(step) => {
                        (p.size as i32 + step).clamp(epub::preferences::MIN_SIZE as i32, epub::preferences::MAX_SIZE as i32) as u32
                    }
                    None => default,
                }
            },
            cx,
        );
    }

    /// The text size, for verification runs.
    pub fn text_size_for_test(&self) -> u32 {
        self.prefs.size
    }

    // ---- go to page ----

    /// Page `number` (1-based) of this chapter (a fixed-layout book's page
    /// of the book).
    pub fn go_to_page(&mut self, number: usize, cx: &mut Context<Self>) {
        let index = number.max(1) - 1;
        let target = if self.opened.as_ref().is_some_and(|o| o.fixed) {
            Target::Section(index.min(self.opened.as_ref().map_or(1, |o| o.sections).saturating_sub(1)), false)
        } else {
            let Some(section) = self.current().map(|s| s.place.section) else { return };
            Target::Spread(section, index)
        };
        self.go_to(target, cx);
    }

    /// ⌥⌘G: the Vim layer's one-line prompt asks for the page.
    fn ask_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = cx.entity().downgrade();
        let focus = self.focus.clone();
        crate::vim_layer::open_prompt(
            crate::vim_mode::PromptKind::Page,
            move |answer, window, cx| {
                window.focus(&focus, cx);
                let crate::vim_mode::Answer::Submit(_, text) = answer else { return };
                match text.trim().parse::<usize>() {
                    Ok(page) if page > 0 => {
                        let _ = pane.update(cx, |pane, cx| pane.go_to_page(page, cx));
                    }
                    _ => crate::vim_layer::say(&format!("“{}” isn’t a page number", text.trim()), window, cx),
                }
            },
            window,
            cx,
        );
    }

    /// The actions above, on the pane.
    pub(super) fn find_listeners(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        root.on_action(cx.listener(|this, _: &Find, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, window, cx| {
                if this.vim.find.is_none() {
                    this.open_find(window, cx);
                } else {
                    this.find_again(true, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.find_again(false, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(Some(1), cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(Some(-1), cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.zoom(None, cx)))
            .on_action(cx.listener(|this, _: &GoToPage, window, cx| this.ask_page(window, cx)))
    }
}
