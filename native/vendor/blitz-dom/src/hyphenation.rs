//! Notolibra patch: automatic hyphenation.
//!
//! Before an inline formatting context is built, a hook set by the embedder
//! (the EPUB reader) sees the context's text, piece by piece in tree order
//! with each text node's parent style, and answers which characters to
//! insert where: soft hyphens (U+00AD), and word joiners (U+2060) that end
//! a word's hyphenation once the text before them fits (the vendored
//! Parley's patch). They are inserted into the laid-out text only, never
//! into the DOM, so DOM positions are unchanged. Parley breaks after a soft
//! hyphen when the hyphen fits, and the embedder paints the hyphen.

use blitz_traits::node_id::NodeId;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use style::properties::ComputedValues;
use style::servo_arc::Arc as ServoArc;

/// A text node of an inline formatting context (a `<br>` is a `"\n"` piece),
/// or an atomic inline (`text` is `None`).
pub struct Piece<'a> {
    pub node: NodeId,
    pub text: Option<&'a str>,
    /// The parent element's style.
    pub style: Option<ServoArc<ComputedValues>>,
}

/// Answers, for each piece, the characters to insert and the byte offsets
/// in its text where they go (ascending; empty for none).
pub type Hook = fn(&[Piece<'_>]) -> Vec<Vec<(usize, char)>>;

static HOOK: OnceLock<Hook> = OnceLock::new();

/// Sets the process's hyphenation hook (once).
pub fn set_hook(hook: Hook) {
    let _ = HOOK.set(hook);
}

pub(crate) fn hook() -> Option<Hook> {
    HOOK.get().copied()
}

thread_local! {
    static CURRENT: RefCell<HashMap<NodeId, Vec<(usize, char)>>> = RefCell::new(HashMap::new());
}

/// Records the soft hyphens for the context being built.
pub(crate) fn begin(pieces: &[Piece<'_>], offsets: Vec<Vec<(usize, char)>>) {
    CURRENT.with(|current| {
        let mut current = current.borrow_mut();
        current.clear();
        for (piece, offsets) in pieces.iter().zip(offsets) {
            if !offsets.is_empty() {
                current.insert(piece.node, offsets);
            }
        }
    });
}

pub(crate) fn end() {
    CURRENT.with(|current| current.borrow_mut().clear());
}

/// A text node's content with its inserted characters.
pub(crate) fn text_of(node: NodeId, content: &str) -> Cow<'_, str> {
    CURRENT.with(|current| {
        let current = current.borrow();
        let Some(offsets) = current.get(&node) else { return Cow::Borrowed(content) };
        let mut out = String::with_capacity(content.len() + offsets.len() * 3);
        let mut at = 0;
        for &(offset, inserted) in offsets {
            if offset < at || offset > content.len() || !content.is_char_boundary(offset) {
                continue;
            }
            out.push_str(&content[at..offset]);
            out.push(inserted);
            at = offset;
        }
        out.push_str(&content[at..]);
        Cow::Owned(out)
    })
}

/// Whether a block's text wraps `pretty` (`text-wrap-style`, which Stylo's
/// Servo build doesn't parse; the embedder reads it from the style).
pub type PrettyHook = fn(&ComputedValues) -> bool;

static PRETTY: OnceLock<PrettyHook> = OnceLock::new();

/// Sets the process's `text-wrap: pretty` hook (once).
pub fn set_pretty_hook(hook: PrettyHook) {
    let _ = PRETTY.set(hook);
}

pub(crate) fn pretty(style: &ComputedValues) -> bool {
    PRETTY.get().is_some_and(|hook| hook(style))
}
