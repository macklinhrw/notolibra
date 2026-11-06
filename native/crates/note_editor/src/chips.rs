//! Context chips (`src/chat/ContextChip.tsx`): what draws a text's chips,
//! for the composer (the note editor's `set_chips`) and sent messages
//! (`MessageDoc`). Chat makes them from its records
//! (`applet_chat::chat::chips`).

use live_preview::Widget;
use std::ops::Range;
use std::rc::Rc;

/// What draws a text's chips, from a fixed list of records (a sent message's).
pub type Chips = Rc<dyn Fn(&str) -> Vec<(Range<u32>, Widget)>>;
