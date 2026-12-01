//! A message you sent, as T3 Code draws it (`TimelineUserMessageRow`,
//! upstream 67eebaca2; November 4, 2026): a bubble 12 px in from its text,
//! at most 80 % of the lane; pictures above it (`ui::MediaGrid`), files
//! alone as cards (`ui::FileCard`); a long message clipped at 176 px under
//! a 28 px fade, with "Show full message" and "Show less".

use super::*;
use std::collections::HashSet;

/// The tallest a message shows before it is clipped.
pub(super) const CLIP: f32 = 176.;

#[derive(Default)]
pub(super) struct UserMessages {
    /// Long messages shown whole.
    pub(super) expanded: HashSet<String>,
}

impl ChatPane {
    /// How tall `doc`'s text is at `width`: measured once laid out, else
    /// estimated from its lines (about 7.5 px a character).
    fn text_height(doc: &Rc<RefCell<MessageDoc>>, text: &str, width: f32) -> f32 {
        let doc = doc.borrow();
        if let Some(height) = doc.height_of(0..doc.line_count(), px(width)) {
            return f32::from(height);
        }
        let per_line = (width / 7.5).max(1.);
        text.lines().map(|line| (line.chars().count() as f32 / per_line).ceil().max(1.)).sum::<f32>()
            * f32::from(chat_metrics().line_height)
    }

    /// The bubble and what's above and below it.
    pub(super) fn user_message(
        &mut self,
        message: &ChatMessage,
        doc: Rc<RefCell<MessageDoc>>,
        column: f32,
        steer: Option<AnyElement>,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // A message the app sent for someone else says whose it is
        // (`chat_model::origin`; a wake no longer reads as yours).
        let origin = super::origin_mark(message).map(|(icon, label, tip)| {
            div()
                .id(SharedString::from(format!("chat-origin-{}", message.id)))
                .mr(px(4.))
                .flex()
                .items_center()
                .gap(px(4.))
                .text_size(px(12.))
                .text_color(pal.muted_foreground)
                .child(::ui::Icon::new(icon).size_px(px(12.)).color(pal.muted_foreground))
                .child(label)
                .tooltip(move |window, cx| ::ui::Tip::new(tip).build(window, cx))
        });
        let max = column * 0.8 - 24.;
        let group = SharedString::from(format!("chat-row-{}", message.id));
        // Its citations are cards at the bubble's top (`cite`), out of its text.
        let drawn = chat_model::context::without_citations(&message.text);
        let shown_text = drawn.as_deref().unwrap_or(&message.text);
        let cards = self.citation_cards(message, pal, cx);
        let has_text = !shown_text.trim().is_empty();
        let long = has_text && Self::text_height(&doc, shown_text, max) > CLIP + 8.;
        let expanded = self.user_messages.expanded.contains(&message.id);
        let text = has_text
            .then(|| self.selectable(&message.id, MarkdownElement::new(doc, self.theme.clone(), chat_metrics(), px(max)).hug(), cx));
        let images = self.message_images(&message, pal, cx);
        // Files with text ride in the bubble as chips; alone, they are cards.
        let (files, file_cards) =
            if has_text || cards.is_some() { (self.message_files(&message, pal, cx), None) } else { (None, self.message_file_cards(&message, pal, cx)) };
        let fill = bubble(&pal);
        let bubble = (has_text || files.is_some() || cards.is_some()).then(|| {
            let clipped = long && !expanded;
            div()
                .relative()
                .max_w(px(max + 24.))
                .p(px(12.))
                .rounded(px(16.))
                .bg(fill)
                .children(files)
                .children(cards.map(|cards| div().when(has_text, |d| d.mb(px(10.))).child(cards)))
                .child(div().when(clipped, |d| d.max_h(px(CLIP)).overflow_hidden()).children(text))
                // The fade over the clipped end, in the bubble's own colour.
                .when(clipped, |d| {
                    d.child(div().absolute().left_0().right_0().bottom(px(12.)).h(px(28.)).bg(linear_gradient(
                        180.,
                        linear_color_stop(fill.opacity(0.), 0.),
                        linear_color_stop(fill, 1.),
                    )))
                })
        });
        let toggle = long.then(|| {
            let id = message.id.clone();
            ::ui::Button::new(SharedString::from(format!("chat-expand-{}", message.id)))
                .label(if expanded { "Show less" } else { "Show full message" })
                .quiet()
                .xsmall()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if !this.user_messages.expanded.remove(&id) {
                        this.user_messages.expanded.insert(id.clone());
                    }
                    if let Some(row) = this.rows.iter().position(|r| matches!(r, Row::User(m) if *m == id)) {
                        this.list.remeasure_items(row..row + 1);
                    }
                    cx.notify();
                }))
        });
        div()
            .group(group.clone())
            .flex()
            .flex_col()
            .items_end()
            .gap(px(4.))
            .children(origin)
            .children(steer)
            .children(images)
            .children(file_cards)
            .children(bubble)
            .children(toggle)
            // `.chat-meta`: time and actions on hover.
            .child(self.meta_row(message, group, pal, cx))
            .into_any_element()
    }
}
