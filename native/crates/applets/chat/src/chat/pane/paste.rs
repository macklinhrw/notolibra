//! Long text in the composer (T3 Code `67eebaca2`:
//! `packages/client-runtime/src/textPaste.ts`, `ComposerPromptLengthValidation.tsx`):
//!
//! - A paste of 32 KiB or more, or one that would take the prompt past its
//!   limit, attaches as a text file (`pasted-text.txt`, then
//!   `pasted-text-2.txt`, …) instead of going into the editor; ⇧⌘V pastes
//!   it inline anyway.
//! - A message is at most 120,000 characters: a longer one isn't sent or
//!   queued, and stays in the composer with the reason.

use super::*;

/// T3's `PASTED_TEXT_ATTACHMENT_THRESHOLD_BYTES`.
pub const PASTE_ATTACH_BYTES: usize = 32 * 1024;
/// T3's prompt limit, in characters.
pub const MAX_PROMPT_CHARS: usize = 120_000;

/// Whether pasting `pasted` into a prompt now `current` characters long
/// attaches it as a file (T3's `pastedTextDisposition`).
pub fn attaches(pasted: &str, current: usize) -> bool {
    !pasted.is_empty() && (pasted.len() >= PASTE_ATTACH_BYTES || current + pasted.chars().count() > MAX_PROMPT_CHARS)
}

/// The next free name for a pasted text file (T3's `nextPastedTextFileName`).
pub fn pasted_name(existing: &[String]) -> String {
    let taken = |name: &str| existing.iter().any(|e| e.eq_ignore_ascii_case(name));
    if !taken("pasted-text.txt") {
        return "pasted-text.txt".into();
    }
    (2..).map(|n| format!("pasted-text-{n}.txt")).find(|name| !taken(name)).unwrap_or_default()
}

/// A message too long to send says so (with its length).
pub fn check_length(text: &str) -> Result<(), String> {
    let count = text.chars().count();
    if count <= MAX_PROMPT_CHARS {
        return Ok(());
    }
    Err(format!(
        "This message is {count} characters, over the 120,000-character limit. Shorten it, or paste long text so it attaches as a file."
    ))
}

impl ChatPane {
    /// ⌘V with long text: it attaches as a text file. `false` leaves the
    /// paste to the editor.
    pub(super) fn paste_long_text(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let current = self.composer.read(cx).text().chars().count();
        if !attaches(text, current) {
            return false;
        }
        let names: Vec<String> = self.composing.files.iter().map(|f| f.name.clone()).collect();
        let name = pasted_name(&names);
        let folder = super::super::store_root().join("chat-pasted").join(uuid::Uuid::new_v4().to_string());
        let path = folder.join(&name);
        let written = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(&path, text));
        if let Err(error) = written {
            self.composing.image_error = Some(format!("The pasted text couldn’t be attached: {error}"));
            cx.notify();
            return true;
        }
        self.attach_paths(&[path], cx);
        // The staged copy is the attachment's; the pasted file is done with.
        let _ = std::fs::remove_dir_all(&folder);
        true
    }

    /// ⇧⌘V: the clipboard's text goes into the editor as it is, however long.
    pub(super) fn paste_as_text(&mut self, cx: &mut Context<Self>) {
        let Some(item) = crate::app_clipboard::read(cx) else { return };
        let text = crate::app_clipboard::pasted(&item).text;
        if text.is_empty() {
            return;
        }
        self.composer.update(cx, |editor, cx| {
            let selection = editor.selection();
            let (from, to) = (selection.anchor.min(selection.head) as usize, selection.anchor.max(selection.head) as usize);
            editor.replace_range(from, to, &text, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_PROMPT_CHARS, PASTE_ATTACH_BYTES, attaches, check_length, pasted_name};

    #[test]
    fn long_pastes_attach() {
        assert!(!attaches("short", 0));
        assert!(attaches(&"x".repeat(PASTE_ATTACH_BYTES), 0));
        assert!(!attaches(&"x".repeat(PASTE_ATTACH_BYTES - 1), 0));
        // Past the limit with what's already there.
        assert!(attaches(&"x".repeat(100), MAX_PROMPT_CHARS - 50));
        assert!(!attaches("", MAX_PROMPT_CHARS));
    }

    #[test]
    fn names_and_the_limit() {
        assert_eq!(pasted_name(&[]), "pasted-text.txt");
        assert_eq!(pasted_name(&["Pasted-Text.txt".into(), "pasted-text-2.txt".into()]), "pasted-text-3.txt");
        assert!(check_length(&"a".repeat(MAX_PROMPT_CHARS)).is_ok());
        assert!(check_length(&"a".repeat(MAX_PROMPT_CHARS + 1)).unwrap_err().contains("120,000-character limit"));
    }
}
