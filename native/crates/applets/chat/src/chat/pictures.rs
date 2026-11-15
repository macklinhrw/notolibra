//! Pictures for replies: `view_web_page` (and `view_pdf_page`) with `save`
//! write their PNG into the calling chat's image folder (the chat store's
//! `images_dir`, beside its sent images), and tell the agent the Markdown
//! that shows it in a reply (`chat::pane` draws a reply's image lines from
//! that folder or the vault).

use crate::agent_tools::Call;
use gpui_kit::App;
use std::path::{Path, PathBuf};

/// Where the call's picture is saved: the chat's image folder when `save`
/// is set (`Ok(None)`: not saving).
pub fn folder(call: &Call, cx: &App) -> Result<Option<PathBuf>, String> {
    if !call.args.flag("save") {
        return Ok(None);
    }
    let chat = call.chat.as_deref().ok_or("`save` keeps the picture with a chat, and this call isn't from one.")?;
    crate::chat::chat_images_dir(&call.vault, chat, cx)
        .map(Some)
        .ok_or_else(|| "This chat isn't open in Notolibra, so the picture can't be kept with it.".into())
}

/// A file name for a picture of `title`: its words, then the time.
fn file_name(title: &str) -> String {
    let words: String = title.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let words: Vec<&str> = words.split('-').filter(|w| !w.is_empty()).take(6).collect();
    let stem = if words.is_empty() { "picture".to_owned() } else { words.join("-") };
    format!("{stem}-{}.png", chrono::Local::now().format("%Y%m%d-%H%M%S-%3f"))
}

/// Writes `png` into `folder`; the sentence for the agent, with the
/// Markdown to embed it.
pub fn save(folder: &Path, png: &[u8], title: &str) -> Result<String, String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("The picture's folder couldn't be made ({e})."))?;
    let path = folder.join(file_name(title));
    std::fs::write(&path, png).map_err(|e| format!("The picture couldn't be saved ({e})."))?;
    let alt: String = title.chars().filter(|c| !matches!(c, '[' | ']' | '\n' | '\r')).collect();
    let alt = if alt.trim().is_empty() { "Picture".to_owned() } else { alt.trim().to_owned() };
    Ok(format!(
        "Saved it with this chat as {}. To show it in your reply, put this on a line of its own: ![{alt}](<{}>)",
        path.display(),
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn pictures_get_readable_names() {
        let name = file_name("Rust: The Book [2nd ed.]");
        assert!(name.starts_with("rust-the-book-2nd-ed-") && name.ends_with(".png"), "{name}");
        assert!(file_name("…").starts_with("picture-"));
    }
}
