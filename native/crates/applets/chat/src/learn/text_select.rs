//! Selecting and copying Learn's Markdown: a question, its answers,
//! reference, solution, feedback and explanation, and a review card's
//! question and answer (Macklin, November 1, 2026: "in the quizzes i should
//! be able to copy code blocks to clipboard, and also select and copy
//! text").
//!
//! The chat's behaviour, on the chat's renderer (`chat::pane::select` and
//! `block_actions`): a drag selects within one piece of text, a double click
//! a word, a triple click a line, a shift-click extends; ⌘C or the
//! right-click menu's Copy copies the Markdown. A hovered code block shows
//! Wrap and Copy at its top right, and a table shows Copy (its Markdown).
//! An option of a multiple-choice question stays a button, not text.
//!
//! Links in the text (November 2, 2026; Macklin, on an assignment's page:
//! "on these links i want to be able to right click and open in new tab",
//! and "i should be able to select text normally on this page"): a click
//! follows one, resolved from the text's note (⌥-click selects in it
//! instead, as in a note), and the right-click menu leads with the link's
//! rows, as a note's and the chat's do (`file_actions::link_rows`: Open,
//! Open beside, Open in new tab, Reveal, Copy link).
//!
//! Add to Tutor (Macklin, November 1, 2026: "add an 'add to tutor' for
//! selections -> which adds the reference to the tutor"): under a finished
//! selection's end, and in the right-click menu. The passage goes to the
//! lesson's Tutor as a quote chip naming the test (or memory) and where in
//! it: "question 5 · solution" (`agents::learn_selection_record`).

use std::ops::Range;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::pane::LearnPane;
use crate::message_markdown::{ActionBlock, ActionKind, BlockActions, MarkdownElement, MessageDoc, ToolbarState};

actions!(learn, [CopyLearnSelection, LeaveLearnBox]);

/// How long Copy shows its check (the chat's 1.2 s).
const COPIED_FOR: Duration = Duration::from_millis(1200);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Unit {
    #[default]
    Character,
    Word,
    Line,
}

/// The pane's selection; the range itself lives in its text's [`MessageDoc`].
#[derive(Default)]
pub struct Selecting {
    /// The doc holding the selection, by its key in `LearnPane::docs`.
    key: Option<String>,
    dragging: bool,
    unit: Unit,
    /// The word or line the press selected, kept whole while dragging.
    pressed: Range<u32>,
    /// The link under the last right-click, for its menu.
    menu_link: Option<String>,
}

/// The vault path of the note a text's key names (`{path}#{part}…`, then
/// the text after a NUL), which its links resolve from.
fn note_of(key: &str) -> &str {
    key.split('\u{0}').next().unwrap_or(key).split('#').next().unwrap_or_default()
}

impl LearnPane {
    /// `text` as Markdown `width` wide, selectable, with copy buttons on its
    /// code blocks and tables, and its links followed and given their menu.
    pub(super) fn text(&self, key: String, text: &str, width: f32, cx: &mut Context<Self>) -> AnyElement {
        self.text_with(key, text, width, super::render::learn_metrics(), cx)
    }

    /// [`Self::text`] in a card's smaller text.
    pub(super) fn card_text(&self, key: String, text: &str, width: f32, cx: &mut Context<Self>) -> AnyElement {
        self.text_with(key, text, width, super::render::card_metrics(), cx)
    }

    fn text_with(
        &self,
        key: String,
        text: &str,
        width: f32,
        metrics: crate::editor::layout::Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use ui::menu::ContextMenuExt as _;
        let (key, doc) = self.doc_for(key, text);
        self.drawn_docs.borrow_mut().insert(key.clone());
        let element =
            MarkdownElement::new(doc.clone(), self.note_theme(cx), metrics, px(width.max(120.))).actions(self.block_actions(&doc, cx));
        let id = {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut hasher);
            SharedString::from(format!("learn-text-{:x}", hasher.finish()))
        };
        let pane = cx.entity().downgrade();
        let toolbar = self.tutor_button(&key, width, cx);
        let menu_doc = doc.clone();
        let from = note_of(&key).to_owned();
        div()
            .id(id)
            .relative()
            .cursor(CursorStyle::IBeam)
            .child(element)
            .children(toolbar)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| this.select_down(&key, event, window, cx)),
            )
            // The link under a right-click, before the menu builds (in the bubble phase, a frame later).
            .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, _, _| {
                if event.button == MouseButton::Right {
                    this.selecting.menu_link = menu_doc.borrow().link_at(event.position);
                }
            }))
            .context_menu(move |menu, _, cx| {
                let (selected, link) = pane
                    .upgrade()
                    .map(|this| {
                        let this = this.read(cx);
                        (this.selected_text().is_some(), this.selecting.menu_link.clone())
                    })
                    .unwrap_or_default();
                let mut menu = menu;
                if let Some(link) = link {
                    let (pane, from, target) = (pane.clone(), from.clone(), link.clone());
                    menu = crate::file_actions::link_rows(menu, &link, move |action, _, cx| {
                        let _ = pane.update(cx, |_, cx| {
                            cx.emit(super::pane::LearnEvent::LinkAction { from: from.clone(), target: target.clone(), action })
                        });
                    })
                    .separator();
                }
                let (copy, tutor) = (pane.clone(), pane.clone());
                menu.item(ui::menu::PopupMenuItem::new("Copy").icon(ui::menu::icon("copy")).disabled(!selected).on_click(
                    move |_, window, cx| {
                        let _ = copy.update(cx, |this, cx| this.copy_selection(&CopyLearnSelection, window, cx));
                    },
                ))
                .item(
                    ui::menu::PopupMenuItem::new("Add to Tutor")
                        .icon(ui::menu::icon("message-circle-question-mark"))
                        .disabled(!selected)
                        .on_click(move |_, _, cx| {
                            let _ = tutor.update(cx, |this, cx| this.add_selection_to_tutor(cx));
                        }),
                )
            })
            .into_any_element()
    }

    fn selected_text(&self) -> Option<String> {
        let key = self.selecting.key.as_ref()?;
        let doc = self.docs.borrow().get(key).cloned()?;
        let text = doc.borrow().selected_text().filter(|t| !t.is_empty())?.to_owned();
        Some(text)
    }

    pub(super) fn clear_selection(&mut self) {
        if let Some(key) = self.selecting.key.take()
            && let Some(doc) = self.docs.borrow().get(&key)
        {
            doc.borrow_mut().set_selection(None);
        }
        self.selecting.dragging = false;
    }

    fn select_down(&mut self, key: &str, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.borrow().get(key).cloned() else { return };
        cx.stop_propagation();
        // A link opens (⌥-click selects in it instead, as in a note).
        let plain = event.click_count == 1 && !event.modifiers.shift && !event.modifiers.alt;
        let link = plain.then(|| doc.borrow().link_at(event.position)).flatten();
        if let Some(target) = link {
            self.clear_selection();
            cx.emit(super::pane::LearnEvent::OpenLink { from: note_of(key).to_owned(), target });
            cx.notify();
            return;
        }
        let offset = doc.borrow().offset_at(event.position);
        let same = self.selecting.key.as_deref() == Some(key);
        if !same {
            self.clear_selection();
        }
        let (unit, range) = match event.click_count {
            0 | 1 => (Unit::Character, offset..offset),
            2 => (Unit::Word, doc.borrow().word_at(offset)),
            _ => (Unit::Line, doc.borrow().line_at(offset)),
        };
        let selection = match doc.borrow().selection() {
            Some((anchor, _)) if same && event.modifiers.shift && unit == Unit::Character => (anchor, offset),
            _ => (range.start, range.end),
        };
        doc.borrow_mut().set_selection(Some(selection));
        self.selecting = Selecting { key: Some(key.to_owned()), dragging: true, unit, pressed: range, menu_link: None };
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(super) fn select_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.selecting.dragging || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let Some(key) = self.selecting.key.clone() else { return };
        let Some(doc) = self.docs.borrow().get(&key).cloned() else { return };
        let offset = doc.borrow().offset_at(event.position);
        let pressed = self.selecting.pressed.clone();
        let extent = match self.selecting.unit {
            Unit::Character => offset..offset,
            Unit::Word => doc.borrow().word_at(offset),
            Unit::Line => doc.borrow().line_at(offset),
        };
        let selection = if self.selecting.unit == Unit::Character {
            (doc.borrow().selection().map(|s| s.0).unwrap_or(offset), offset)
        } else if extent.start < pressed.start {
            (pressed.end, extent.start)
        } else {
            (pressed.start, extent.end.max(pressed.end))
        };
        if doc.borrow().selection() != Some(selection) {
            doc.borrow_mut().set_selection(Some(selection));
            cx.notify();
        }
    }

    pub(super) fn select_up(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.selecting.dragging) {
            // Add to Tutor shows now, by the selection's end.
            cx.notify();
        }
    }

    /// Add to Tutor, just under a finished selection's end, laid out inside
    /// the text's element so it scrolls with it, painted above what follows.
    fn tutor_button(&self, key: &str, width: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.selecting.dragging || self.selecting.key.as_deref() != Some(key) {
            return None;
        }
        let doc = self.docs.borrow().get(key).cloned()?;
        let end = {
            let doc = doc.borrow();
            let range = doc.selected_range().filter(|r| !r.is_empty())?;
            doc.local_point_for(range.end)?
        };
        const WIDTH: f32 = 132.;
        let c = *ui::colors(cx);
        let left = (f32::from(end.x) - WIDTH / 2.).clamp(0., (width - WIDTH).max(0.));
        let bar = ui::floating_surface(&c)
            .id("learn-text-tutor-bar")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .cursor_default()
            .rounded(ui::radius::LG)
            .p_0p5()
            .child(
                ui::Button::new("learn-text-add-to-tutor")
                    .label("Add to Tutor")
                    .leading(ui::Icon::new("message-circle-question-mark"))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.add_selection_to_tutor(cx))),
            );
        // Painted after what follows the text (a review card's rating buttons), which drew over it.
        // In the floating material (`ui::floating`), as every surface over the window is.
        let placed =
            div().absolute().left(px(left)).top(end.y + px(16.)).child(ui::floating(ui::themed(c.floating_scope(), bar), ui::radius::LG));
        Some(AboveSiblings(Some(placed.into_any_element())).into_any_element())
    }

    /// The selection, as a quote chip in the lesson's Tutor.
    pub(super) fn add_selection_to_tutor(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.selecting.key.clone() else { return };
        let Some(text) = self.selected_text() else { return };
        let (source, path, title, place) = self.selection_place(&key);
        let lesson = self.lesson_holding(&path).or_else(|| self.current_lesson());
        let named = lesson
            .as_ref()
            .and_then(|l| self.library.lesson_at(l))
            .map(|li| self.library.lessons[li].lesson.title.clone())
            .unwrap_or_default();
        let record =
            super::agents::learn_selection_record(&source, &path, &title, &place, lesson.as_deref().map(|l| (l, named.as_str())), &text);
        // Added: the selection (and its button) goes, as an explainer's does.
        self.clear_selection();
        self.add_to_tutor(lesson, record.into_iter().collect(), cx);
    }

    /// What a text's key names: (what it's from, its path, its title, where
    /// in it). Keys are `{test}#{question}[#{part}]` and `{atom}#{part}`
    /// (`test_view`, `render`), then the text after a NUL.
    fn selection_place(&self, key: &str) -> (String, String, String, String) {
        let base = key.split('\u{0}').next().unwrap_or(key);
        let mut parts = base.split('#');
        let path = parts.next().unwrap_or_default().to_owned();
        let rest: Vec<&str> = parts.collect();
        if let Some((li, ti)) = self.find_test(&path) {
            let test = &self.library.lessons[li].tests[ti];
            let question = rest.first().and_then(|n| n.parse::<usize>().ok()).map(|n| format!("question {}", n + 1));
            let part = rest.get(1).map(|p| match *p {
                "answer" => "your answer",
                "code" => "your code",
                "reference" | "reference-grading" => "reference answer",
                "rubric" => "rubric",
                "solution" => "solution",
                "feedback" => "feedback",
                "why" => "explanation",
                "thoughts" => "your thinking",
                other => other,
            });
            let place = [question, part.map(str::to_owned)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            return (test.kind.label().to_lowercase(), path, test.title.clone(), place);
        }
        if let Some((li, ai)) = self.find_assignment(&path) {
            let assignment = &self.library.lessons[li].assignments[ai];
            return ("assignment".to_owned(), path, assignment.heading.clone(), rest.join(" · "));
        }
        if let Some((li, ai)) = self.find_atom(&path) {
            let atom = &self.library.lessons[li].atoms[ai];
            return (atom.kind.label().to_lowercase(), path, atom.title.clone(), rest.first().copied().unwrap_or("").to_owned());
        }
        ("Learn".to_owned(), path.clone(), path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".md").to_owned(), rest.join(" · "))
    }

    /// A press elsewhere in the pane clears the selection.
    pub fn press_elsewhere(&mut self, cx: &mut Context<Self>) {
        if self.selecting.key.is_some() {
            self.clear_selection();
            cx.notify();
        }
    }

    /// ⌘C: the selected Markdown.
    pub(super) fn copy_selection(&mut self, _: &CopyLearnSelection, _: &mut Window, cx: &mut Context<Self>) {
        match self.selected_text() {
            Some(text) => crate::app_clipboard::write_text(text, cx),
            None => cx.propagate(),
        }
    }

    /// A text's code-block and table toolbars, and drawing it again when they change.
    fn block_actions(&self, doc: &Rc<std::cell::RefCell<MessageDoc>>, cx: &mut Context<Self>) -> Rc<BlockActions> {
        let pane = cx.entity().downgrade();
        let weak = Rc::downgrade(doc);
        let changed = {
            let pane = pane.clone();
            Box::new(move |_: &mut Window, cx: &mut App| {
                let _ = pane.update(cx, |_, cx| cx.notify());
            })
        };
        let toolbar = Box::new(move |block: &ActionBlock, state: ToolbarState, _: &mut Window, cx: &mut App| -> AnyElement {
            toolbar(&pane, &weak, block, state, cx)
        });
        Rc::new(BlockActions { toolbar, changed })
    }

    fn copy_block(&mut self, doc: Rc<std::cell::RefCell<MessageDoc>>, from: u32, cx: &mut Context<Self>) {
        let text = {
            let doc = doc.borrow();
            doc.code_text(from).or_else(|| doc.table_markdown(from))
        };
        let Some(text) = text else { return };
        crate::app_clipboard::write_text(text, cx);
        doc.borrow_mut().set_copied(Some(from));
        cx.notify();
        let weak = Rc::downgrade(&doc);
        cx.spawn(async move |this: WeakEntity<LearnPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(COPIED_FOR).await;
            let _ = this.update(cx, |_, cx| {
                if let Some(doc) = weak.upgrade()
                    && doc.borrow().copied_block() == Some(from)
                {
                    doc.borrow_mut().set_copied(None);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// Wrap and Copy for a code block, Copy for a table, flat over its top right.
fn toolbar(
    pane: &WeakEntity<LearnPane>,
    doc: &Weak<std::cell::RefCell<MessageDoc>>,
    block: &ActionBlock,
    state: ToolbarState,
    cx: &mut App,
) -> AnyElement {
    let pal = *ui::colors(cx);
    let from = block.from;
    let tag = doc.as_ptr() as usize;
    let key = |name: &str| SharedString::from(format!("learn-{name}-{tag:x}-{from}"));
    let copy = {
        let (pane, doc) = (pane.clone(), doc.clone());
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            let Some(doc) = doc.upgrade() else { return };
            let _ = pane.update(cx, |this, cx| this.copy_block(doc, from, cx));
        }
    };
    let copy_icon = if state.copied { "check" } else { "copy" };
    let code = block.kind == ActionKind::Code;
    div()
        .id(key("block-tools"))
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(6.))
        .bg(pal.background)
        .border_1()
        .border_color(pal.border)
        // A press here never starts a selection.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .cursor_default()
        .when(code, |bar| {
            let wrap = {
                let (pane, doc) = (pane.clone(), doc.clone());
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let Some(doc) = doc.upgrade() else { return };
                    doc.borrow_mut().toggle_wrap(from);
                    let _ = pane.update(cx, |_, cx| cx.notify());
                }
            };
            bar.child(
                ui::Button::new(key("code-wrap"))
                    .icon("text-wrap")
                    .ghost()
                    .xsmall()
                    .selected(state.wrapped)
                    .tooltip(if state.wrapped { "Turn off line wrap" } else { "Wrap lines" })
                    .on_click(wrap),
            )
        })
        .child(
            ui::Button::new(key("block-copy"))
                .icon(copy_icon)
                .ghost()
                .xsmall()
                .tooltip(match (state.copied, code) {
                    (true, _) => "Copied",
                    (false, true) => "Copy code",
                    (false, false) => "Copy table",
                })
                .on_click(copy),
        )
        .into_any_element()
}

/// `deferred`, but still clipped like its place in the tree: painted after
/// its siblings, and cut off where the scrolling page around it is (plain
/// `deferred` isn't, so a selection scrolled away would draw its button
/// over the pane's bar).
struct AboveSiblings(Option<AnyElement>);

impl IntoElement for AboveSiblings {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for AboveSiblings {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let child = self.0.as_mut().expect("laid out once");
        (child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        if let Some(child) = self.0.take() {
            let (offset, mask) = (window.element_offset(), window.content_mask());
            window.defer_draw(child, offset, 1, Some(mask));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}
