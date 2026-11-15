//! Pictures in replies: a reply line that is only an image,
//! `![alt](<path>)`, draws the image in its place when the file is one of
//! this chat's (its image folder, where `view_web_page` and
//! `view_pdf_page` save with `save`) or in the vault. Other images stay
//! Markdown text: a reply never makes the app read files elsewhere.

use super::*;
use std::ops::Range;
use std::path::{Component, Path};

/// The picture a line is, if it is only one: (alt text, target).
pub(super) fn picture_line(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    let rest = line.strip_prefix("![")?;
    let close = rest.find("](")?;
    let alt = &rest[..close];
    let target = rest[close + 2..].strip_suffix(')')?.trim();
    let target = match target.strip_prefix('<') {
        Some(inner) => inner.strip_suffix('>')?,
        // A bare target ends at a space (a title may follow).
        None => target.split_whitespace().next()?,
    };
    (!target.is_empty() && !alt.contains(']')).then(|| (alt.to_owned(), target.to_owned()))
}

/// The file `target` names, if a reply may show it: an image inside
/// `folder` (the chat's) or `vault` (a path relative to it, or inside it).
pub(super) fn allowed(target: &str, folder: Option<&Path>, vault: &Path) -> Option<PathBuf> {
    let raw = target.strip_prefix("file://").unwrap_or(target).replace("%20", " ");
    let path = Path::new(&raw);
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let image = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp"));
    if !image {
        return None;
    }
    if path.is_absolute() {
        let inside = |root: &Path| path.starts_with(root);
        return (folder.is_some_and(inside) || inside(vault)).then(|| path.to_path_buf());
    }
    (!raw.contains("://")).then(|| vault.join(path))
}

impl ChatPane {
    /// This chat's image folder.
    fn images_folder(&self, cx: &App) -> Option<PathBuf> {
        let thread = self.thread.as_ref()?;
        Some(self.hub.read(cx).service.store().images_dir(thread))
    }

    /// The pictures among `doc`'s `lines` a reply may show: (line, file, alt).
    fn reply_pictures(&self, doc: &MessageDoc, lines: Range<usize>, cx: &App) -> Vec<(usize, PathBuf, String)> {
        let folder = self.images_folder(cx);
        let end = lines.end.min(doc.line_count());
        (lines.start..end)
            .filter_map(|index| {
                let (alt, target) = picture_line(doc.line_text(index)?)?;
                let file = allowed(&target, folder.as_deref(), &self.vault)?;
                Some((index, file, alt))
            })
            .collect()
    }

    /// A reply's `lines` as its Markdown, with each picture line drawn as
    /// its picture.
    pub(super) fn reply_body(
        &mut self,
        message: &str,
        doc: Rc<RefCell<MessageDoc>>,
        lines: Range<usize>,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pictures = self.reply_pictures(&doc.borrow(), lines.clone(), cx);
        // Code blocks' and tables' toolbars (`block_actions`).
        let actions = self.reply_actions(message, &doc, cx);
        if pictures.is_empty() {
            return self
                .selectable(
                    message,
                    MarkdownElement::new(doc, self.reply_theme.clone(), chat_metrics(), width).lines(lines).actions(actions),
                    cx,
                )
                .into_any_element();
        }
        let pal = *::ui::colors(cx);
        let mut body = div().flex().flex_col();
        let mut from = lines.start;
        for (index, file, alt) in pictures {
            if index > from {
                body = body.child(
                    MarkdownElement::new(doc.clone(), self.reply_theme.clone(), chat_metrics(), width)
                        .lines(from..index)
                        .actions(actions.clone()),
                );
            }
            let tip = if alt.is_empty() { file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() } else { alt };
            body = body.child(
                div()
                    .id(SharedString::from(format!("chat-picture-{message}-{index}")))
                    .my(px(6.))
                    .w(width)
                    .rounded(px(8.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(pal.border)
                    // A definite width: the height follows the picture's shape.
                    .child(img(file).w(width - px(2.)).max_h(px(520.)).object_fit(ObjectFit::Contain))
                    .tooltip(move |window, cx| ::ui::Tip::new(tip.clone()).build(window, cx)),
            );
            from = index + 1;
        }
        if from < lines.end.min(doc.borrow().line_count()) {
            body = body
                .child(MarkdownElement::new(doc, self.reply_theme.clone(), chat_metrics(), width).lines(from..lines.end).actions(actions));
        }
        self.selectable(message, body, cx).into_any_element()
    }

    /// The pictures a reply draws, for checks.
    pub fn reply_pictures_for_test(&self, message: &str, cx: &App) -> Vec<PathBuf> {
        let Some(doc) = self.docs.get(message) else { return Vec::new() };
        let count = doc.borrow().line_count();
        self.reply_pictures(&doc.borrow(), 0..count, cx).into_iter().map(|(_, file, _)| file).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{allowed, picture_line};
    use std::path::Path;

    #[test]
    fn only_the_chats_and_the_vaults_pictures_show() {
        assert_eq!(picture_line("![Tools page](</a b/c.png>)"), Some(("Tools page".into(), "/a b/c.png".into())));
        assert_eq!(picture_line("  ![](x.png \"title\")"), Some((String::new(), "x.png".into())));
        assert_eq!(picture_line("See ![x](y.png)"), None);
        let (folder, vault) = (Path::new("/support/chats/images/t1"), Path::new("/vault"));
        assert_eq!(allowed("/support/chats/images/t1/page.png", Some(folder), vault), Some("/support/chats/images/t1/page.png".into()));
        assert_eq!(allowed("Attachments/a.jpg", Some(folder), vault), Some("/vault/Attachments/a.jpg".into()));
        assert_eq!(allowed("/etc/secret.png", Some(folder), vault), None);
        assert_eq!(allowed("/support/chats/images/t1/../t2/x.png", Some(folder), vault), None);
        assert_eq!(allowed("/vault/notes.md", Some(folder), vault), None);
        assert_eq!(allowed("https://example.com/a.png", Some(folder), vault), None);
    }
}
