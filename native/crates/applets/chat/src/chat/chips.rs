//! Context chips (`src/chat/ContextChip.tsx`, `composer-editor.ts`): a
//! `[label](brain-context://v1/<kind>/<id>)` link in a prompt draws as an
//! atomic chip — kind badge, title, scope — on the text's baseline, in the
//! composer (the note editor's `set_chips`) and in sent messages
//! (`MessageDoc`). The record behind a chip gives its parts
//! (`chat_model::context::chip_parts`); without one it shows its kind and
//! label, dimmed.
//!
//! Chat's, not the editor's (moved from `note_editor::chips`, which keeps
//! only [`Chips`]), so the editor doesn't depend on the chat model.

use chat_model::ContextRecord;
use chat_model::context::{ChipParts, chip_parts, context_references};
use live_preview::{ChipWidget, Widget};
use std::ops::Range;
use std::rc::Rc;

pub fn widget(parts: &ChipParts, missing: bool) -> Widget {
    Widget::Chip(ChipWidget {
        badge: parts.badge.clone(),
        title: parts.title.clone(),
        scope: parts.scope.clone(),
        live: parts.live,
        missing,
        icon: parts.icon.clone(),
        action: parts.action.clone(),
    })
}

/// The chips in `text`, with the records `record` finds.
pub fn chips_in(text: &str, record: &dyn Fn(&str) -> Option<ContextRecord>) -> Vec<(Range<u32>, Widget)> {
    context_references(text)
        .into_iter()
        .map(|reference| {
            let found = record(&reference.id);
            let parts = chip_parts(found.as_ref(), &reference.kind, &reference.label);
            (reference.start as u32..reference.end as u32, widget(&parts, found.is_none()))
        })
        .collect()
}

pub use note_editor::chips::Chips;

pub fn from_records(records: Vec<ContextRecord>) -> Chips {
    Rc::new(move |text: &str| chips_in(text, &|id| records.iter().find(|r| r.id == id).cloned()))
}
