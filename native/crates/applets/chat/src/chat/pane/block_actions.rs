//! The toolbars on a reply's code blocks and tables (T3 Code's
//! `MarkdownCodeBlock` and `MarkdownTable`, read at 125b619; behaviour
//! only): built from `crates/ui` buttons, menus and tooltips, flat
//! (`chat::markdown` draws and places them; see `markdown_actions.rs`).
//!
//! - Code: a header across the block's top (November 4, 2026, T3 Code at
//!   67eebaca2): the fence's language, Wrap (a toggle; lines wrap by
//!   default, as before) and Copy (the code, a check for 1.2 s). Always
//!   shown.
//! - Tables: Copy under the table at its right, with a menu: Copy as
//!   Markdown, Copy as CSV. Always shown.
//!
//! "Run in terminal" is left out: the chat's terminals belong to the agent
//! (`app_tools`), and running a reply's shell block needs its own confirm
//! and target-terminal design.

use super::*;
use crate::message_markdown::{ActionBlock, ActionKind, BlockActions, ToolbarState};
use ::ui::menu::{DropdownMenu as _, PopupMenuItem};
use std::rc::Weak;

/// How long Copy shows its check (T3's 1.2 s).
const COPIED_FOR: Duration = Duration::from_millis(1200);

/// What a copy button copies.
#[derive(Clone, Copy)]
enum Copy {
    Code,
    Markdown,
    Csv,
}

impl ChatPane {
    /// A reply's block actions: its toolbars, and drawing it again when
    /// they change.
    pub(super) fn reply_actions(&self, message: &str, doc: &Rc<RefCell<MessageDoc>>, cx: &mut Context<Self>) -> Rc<BlockActions> {
        let pane = cx.entity().downgrade();
        let id: SharedString = message.to_owned().into();
        let weak = Rc::downgrade(doc);
        let changed = {
            let (pane, id) = (pane.clone(), id.clone());
            Box::new(move |_: &mut Window, cx: &mut App| {
                let _ = pane.update(cx, |this, cx| {
                    this.repaint_reply(&id);
                    cx.notify();
                });
            })
        };
        let toolbar = Box::new(move |block: &ActionBlock, state: ToolbarState, _: &mut Window, cx: &mut App| -> AnyElement {
            toolbar(&pane, &id, &weak, block, state, cx)
        });
        Rc::new(BlockActions { toolbar, changed })
    }

    /// Draws a message's Mermaid diagrams and music off the UI thread; the messages
    /// waiting for one are parsed again and measured once it is ready.
    pub(super) fn draw_diagrams(&self, doc: &Rc<RefCell<MessageDoc>>, cx: &mut Context<Self>) {
        for request in doc.borrow_mut().take_diagram_requests() {
            let svg = cx.svg_renderer();
            let key = request.key;
            let task = cx.background_executor().spawn(async move { request.render(&svg) });
            cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
                let drawn = task.await;
                let _ = this.update(cx, |this, cx| {
                    crate::message_markdown::diagram_ready(key, drawn);
                    let waiting: Vec<String> =
                        this.docs.iter().filter(|(_, doc)| doc.borrow().waits_for(key)).map(|(id, _)| id.clone()).collect();
                    for id in waiting {
                        if let Some(doc) = this.docs.get(&id) {
                            doc.borrow_mut().refresh();
                        }
                        this.repaint_reply(&id);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Draws a reply's rows again (its block toolbars or a block's wrap changed).
    pub(super) fn repaint_reply(&self, message: &str) {
        let is = |row: &Row| matches!(row, Row::Assistant(id, _) if id == message);
        if let Some(first) = self.rows.iter().position(is) {
            let count = self.rows[first..].iter().take_while(|r| is(r)).count();
            self.list.remeasure_items(first..first + count);
        }
    }

    fn copy_block(&mut self, message: SharedString, doc: Rc<RefCell<MessageDoc>>, from: u32, what: Copy, cx: &mut Context<Self>) {
        let text = {
            let doc = doc.borrow();
            match what {
                Copy::Code => doc.code_text(from),
                Copy::Markdown => doc.table_markdown(from),
                Copy::Csv => doc.table_csv(from),
            }
        };
        let Some(text) = text else { return };
        crate::app_clipboard::write_text(text, cx);
        doc.borrow_mut().set_copied(Some(from));
        self.repaint_reply(&message);
        cx.notify();
        let weak = Rc::downgrade(&doc);
        cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(COPIED_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(doc) = weak.upgrade()
                    && doc.borrow().copied_block() == Some(from)
                {
                    doc.borrow_mut().set_copied(None);
                    this.repaint_reply(&message);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn toggle_block_wrap(&mut self, message: &str, doc: &Rc<RefCell<MessageDoc>>, from: u32, cx: &mut Context<Self>) {
        doc.borrow_mut().toggle_wrap(from);
        self.repaint_reply(message);
        cx.notify();
    }
}

fn toolbar(
    pane: &WeakEntity<ChatPane>,
    message: &SharedString,
    doc: &Weak<RefCell<MessageDoc>>,
    block: &ActionBlock,
    state: ToolbarState,
    cx: &mut App,
) -> AnyElement {
    let pal = *::ui::colors(cx);
    let from = block.from;
    let key = |name: &str| SharedString::from(format!("chat-{name}-{message}-{from}"));
    let copy = |what: Copy| {
        let (pane, message, doc) = (pane.clone(), message.clone(), doc.clone());
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            let Some(doc) = doc.upgrade() else { return };
            let message = message.clone();
            let _ = pane.update(cx, |this, cx| this.copy_block(message, doc, from, what, cx));
        }
    };
    let copy_icon = if state.copied { "check" } else { "copy" };
    // No box: a code block's header lies on its own fill, a table's button under it.
    let bar = div()
        .id(key("block-tools"))
        .flex()
        .items_center()
        .gap(px(2.))
        // A press here never starts a selection in the reply.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .cursor_default();
    match block.kind {
        ActionKind::Code => {
            let wrap = {
                let (pane, message, doc) = (pane.clone(), message.clone(), doc.clone());
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let Some(doc) = doc.upgrade() else { return };
                    let _ = pane.update(cx, |this, cx| this.toggle_block_wrap(&message, &doc, from, cx));
                }
            };
            // T3 Code's code block header (`MarkdownCodeBlock`, upstream
            // 67eebaca2): the language in mono 11 px at 72 %, then Wrap and Copy.
            let language = block.language.clone().unwrap_or_default();
            bar.w(state.width)
                .h(px(32.))
                .pl(px(crate::editor::layout::CHAT_CODE_INSET))
                .pr(px(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(::ui::MONO)
                        .text_size(px(11.))
                        .text_color(pal.document_foreground.opacity(0.72))
                        .child(language),
                )
                .child(
                    ::ui::Button::new(key("code-wrap"))
                        .icon("text-wrap")
                        .ghost()
                        .xsmall()
                        .selected(state.wrapped)
                        .tooltip(if state.wrapped { "Turn off line wrap" } else { "Wrap lines" })
                        .on_click(wrap),
                )
                .child(
                    ::ui::Button::new(key("code-copy"))
                        .icon(copy_icon)
                        .ghost()
                        .xsmall()
                        .tooltip(if state.copied { "Copied" } else { "Copy code" })
                        .on_click(copy(Copy::Code)),
                )
                .into_any_element()
        }
        // A `<details>` block's summary row (T3's `ChatMarkdown` details):
        // a chevron and the summary, opening and closing the block.
        ActionKind::Details => {
            let toggle = {
                let (pane, message, doc) = (pane.clone(), message.clone(), doc.clone());
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let Some(doc) = doc.upgrade() else { return };
                    doc.borrow_mut().toggle_details(from);
                    let _ = pane.update(cx, |this, cx| {
                        this.repaint_reply(&message);
                        cx.notify();
                    });
                }
            };
            bar.w(state.width)
                .child(
                    div()
                        .id(key("details"))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(22.))
                        .px(px(2.))
                        .rounded(::ui::radius::MD)
                        .cursor_pointer()
                        .text_size(px(14.))
                        .font_weight(::ui::tokens::CONTROL_WEIGHT)
                        .text_color(pal.document_foreground)
                        .hover(move |s| s.bg(pal.hover.opacity(0.5)))
                        .child(
                            ::ui::Icon::new(if state.open { "chevron-down" } else { "chevron-right" })
                                .size(::ui::IconSize::Sm)
                                .color(pal.document_muted),
                        )
                        .child(div().min_w_0().truncate().child(block.language.clone().unwrap_or_default()))
                        .on_click(toggle),
                )
                .into_any_element()
        }
        ActionKind::Table => {
            let (markdown, csv) = (copy(Copy::Markdown), copy(Copy::Csv));
            let held = {
                let (pane, message, doc) = (pane.clone(), message.clone(), doc.clone());
                move |open: &bool, _: &mut Window, cx: &mut App| {
                    let Some(doc) = doc.upgrade() else { return };
                    doc.borrow_mut().set_held(open.then_some(from));
                    let _ = pane.update(cx, |this, cx| {
                        this.repaint_reply(&message);
                        cx.notify();
                    });
                }
            };
            let markdown = Rc::new(markdown);
            let csv = Rc::new(csv);
            bar.child(
                ::ui::Button::new(key("table-copy"))
                    .icon(copy_icon)
                    .ghost()
                    .xsmall()
                    .tooltip(if state.copied { "Copied" } else { "Copy table" })
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let (markdown, csv) = (markdown.clone(), csv.clone());
                        menu.item(
                            PopupMenuItem::new("Copy as Markdown")
                                .icon(::ui::menu::icon("file-text"))
                                .on_click(move |event, window, cx| markdown(event, window, cx)),
                        )
                        .item(
                            PopupMenuItem::new("Copy as CSV")
                                .icon(::ui::menu::icon("sheet"))
                                .on_click(move |event, window, cx| csv(event, window, cx)),
                        )
                    })
                    .on_open_change(held),
            )
            .into_any_element()
        }
    }
}
