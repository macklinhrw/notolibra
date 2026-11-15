//! Files attached to a message that aren't pictures (docs/native-chat.md,
//! October 28, 2026; T3 Code `125b619`, behaviour only:
//! `apps/web/src/components/chat/composerAttachmentFiles.ts`,
//! `packages/contracts/src/chatAttachment.ts`,
//! `packages/provider-core/src/server/attachmentPrompt.ts` and
//! `ClaudeAdapterV2.ts`'s document blocks, `532023a24`).
//!
//! - Every file reaches the agent by path, named in the message's text as
//!   T3 names it: `[Attached file "report.pdf" is saved at: /…/report.pdf]`
//!   (a folder: `[Attached folder "…" is at: …]`), with the text extracted
//!   from an office file beside it.
//! - Claude also gets PDFs as `document` blocks while the chat stays within
//!   T3's budget: at most 20 MB a file, 100 pages and about 28 MB of
//!   base64 over the conversation (every request carries the history's
//!   documents again, and Anthropic refuses requests over 32 MB). A PDF
//!   past it, or whose pages weren't counted, goes by path only.

use crate::events::TurnFile;
use crate::types::ChatFile;

/// T3's `PROVIDER_SEND_TURN_MAX_FILE_BYTES`.
pub const FILE_BYTES: u64 = 50 * 1024 * 1024;
/// Files (not pictures) on one message.
pub const FILE_COUNT: usize = 20;
/// A PDF sent as a document: T3's per-file cap.
pub const DOCUMENT_BYTES: u64 = 20 * 1024 * 1024;
/// T3's `CLAUDE_ATTACHMENT_MAX_PAGES`, over the conversation.
pub const DOCUMENT_PAGES: u32 = 100;
/// T3's `CLAUDE_ATTACHMENT_MAX_BYTES` of base64, over the conversation.
pub const DOCUMENT_BUDGET: u64 = 28 * 1024 * 1024;
/// Codex needs words with a message (T3's `ATTACHMENT_ONLY_BOOTSTRAP_PROMPT`).
pub const FILES_ONLY_PROMPT: &str =
    "[User attached one or more files without additional text. Respond using the conversation context and the attached files.]";

/// Office files whose text is extracted beside them (T3's `DocumentText`
/// list, as far as macOS's `textutil` reads them).
pub const EXTRACTED: [&str; 6] = ["docx", "doc", "rtf", "odt", "rtfd", "wordml"];

/// The base64 a file's bytes become in a request (T3's `retainedBytes`).
fn retained(bytes: u64) -> u64 {
    4 * bytes.div_ceil(3) + 128
}

pub fn is_pdf(file: &ChatFile) -> bool {
    file.folder.is_none() && (file.mime == "application/pdf" || file.name.to_ascii_lowercase().ends_with(".pdf"))
}

/// A file's type by its name (what the composer and the conversation show;
/// providers read the file itself).
pub fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "svg" => "image/svg+xml",
        "heic" | "heif" => "image/heic",
        "tif" | "tiff" => "image/tiff",
        "bmp" => "image/bmp",
        "md" | "markdown" => "text/markdown",
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "xml" => "application/xml",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "rtf" => "application/rtf",
        "epub" => "application/epub+zip",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "swift" | "go" | "c" | "h" | "cpp" | "java" | "rb" | "sh" | "toml" | "yaml" | "yml"
        | "css" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Which of `files` go to Claude as documents too: PDFs whose pages were
/// counted, each within 20 MB, in order while the conversation's budget
/// (`earlier`: the files of the messages before) lasts. Marks them.
pub fn plan_documents<'a>(earlier: impl IntoIterator<Item = &'a ChatFile>, files: &mut [ChatFile]) {
    let (mut pages, mut bytes) = (0u32, 0u64);
    for file in earlier.into_iter().filter(|f| f.document == Some(true)) {
        pages += file.pages.unwrap_or(0);
        bytes += retained(file.size.max(0) as u64);
    }
    for file in files.iter_mut() {
        file.document = None;
        let Some(count) = file.pages.filter(|p| *p > 0) else { continue };
        let size = file.size.max(0) as u64;
        if !is_pdf(file) || size > DOCUMENT_BYTES || pages + count > DOCUMENT_PAGES || bytes + retained(size) > DOCUMENT_BUDGET {
            continue;
        }
        pages += count;
        bytes += retained(size);
        file.document = Some(true);
    }
}

/// What a turn sends for a stored file (`path` still the name in the folder).
pub fn turn_file(file: &ChatFile) -> TurnFile {
    TurnFile {
        name: file.name.clone(),
        mime: file.mime.clone(),
        path: file.folder.clone().unwrap_or_else(|| file.file.clone()),
        folder: file.folder.is_some(),
        document: file.document == Some(true),
        text: file.text.clone(),
    }
}

fn quote(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| format!("\"{text}\""))
}

/// T3's attachment lines, one per file.
pub fn references(files: &[TurnFile]) -> String {
    files
        .iter()
        .map(|file| {
            if file.folder {
                format!("[Attached folder {} is at: {}]", quote(&file.name), file.path)
            } else {
                let extracted = file.text.as_ref().map(|t| format!(" (text extracted to: {t})")).unwrap_or_default();
                format!("[Attached file {} is saved at: {}{extracted}]", quote(&file.name), file.path)
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The turn's text with the files named after the user's words, before the
/// app's reply-format reminder.
pub fn with_references(text: &str, files: &[TurnFile]) -> String {
    if files.is_empty() {
        return text.to_owned();
    }
    let lines = references(files);
    let tail = format!("\n\n{}", crate::instructions::REPLY_FORMAT);
    match text.strip_suffix(&tail) {
        Some(body) if body.trim().is_empty() => format!("{lines}{tail}"),
        Some(body) => format!("{body}\n\n{lines}{tail}"),
        None if text.trim().is_empty() => lines,
        None => format!("{text}\n\n{lines}"),
    }
}

/// How the conversation note and the list name a message's files.
pub fn summary(files: &[ChatFile]) -> String {
    let names: Vec<String> =
        files.iter().map(|f| f.name.chars().map(|c| if matches!(c, '*' | '_' | '[' | ']') { ' ' } else { c }).collect()).collect();
    let folders = files.iter().filter(|f| f.folder.is_some()).count();
    let head = match (files.len(), folders) {
        (1, 1) => "Attached a folder".to_owned(),
        (1, _) => "Attached a file".to_owned(),
        (n, 0) => format!("Attached {n} files"),
        (n, f) if f == n => format!("Attached {n} folders"),
        (n, _) => format!("Attached {n} files and folders"),
    };
    format!("{head}: {}", names.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf(id: &str, mb: i64, pages: Option<u32>) -> ChatFile {
        ChatFile {
            id: id.into(),
            name: format!("{id}.pdf"),
            mime: "application/pdf".into(),
            size: mb * 1024 * 1024,
            file: format!("{id}.pdf"),
            pages,
            ..Default::default()
        }
    }

    #[test]
    fn pdfs_become_documents_within_the_budget() {
        let mut files =
            vec![pdf("a", 1, Some(10)), pdf("big", 21, Some(2)), pdf("uncounted", 1, None), pdf("b", 2, Some(80)), pdf("c", 1, Some(20))];
        files.push(ChatFile {
            id: "t".into(),
            name: "notes.txt".into(),
            mime: "text/plain".into(),
            size: 10,
            file: "t.txt".into(),
            pages: Some(1),
            ..Default::default()
        });
        plan_documents([], &mut files);
        let documents: Vec<&str> = files.iter().filter(|f| f.document == Some(true)).map(|f| f.id.as_str()).collect();
        // 10 + 80 pages fit; 20 more would pass 100.
        assert_eq!(documents, ["a", "b"]);
        // The conversation's earlier documents count.
        let mut more = vec![pdf("d", 1, Some(5)), pdf("e", 1, Some(10))];
        plan_documents(&files, &mut more);
        assert_eq!(more.iter().map(|f| f.document).collect::<Vec<_>>(), [Some(true), None]);
        // Bytes: 28 MB of base64 is about 21 MB of PDF.
        let mut heavy = vec![pdf("h1", 15, Some(1)), pdf("h2", 7, Some(1))];
        plan_documents([], &mut heavy);
        assert_eq!(heavy.iter().map(|f| f.document).collect::<Vec<_>>(), [Some(true), None]);
    }

    #[test]
    fn files_are_named_as_t3_names_them_before_the_reminder() {
        let files = vec![
            TurnFile {
                name: "Report \"Q3\".pdf".into(),
                mime: "application/pdf".into(),
                path: "/store/files/t/1-Report.pdf".into(),
                ..Default::default()
            },
            TurnFile {
                name: "Letter.docx".into(),
                path: "/store/files/t/2-Letter.docx".into(),
                text: Some("/store/files/t/2-Letter.docx.txt".into()),
                ..Default::default()
            },
            TurnFile { name: "Photos".into(), path: "/Users/m/Photos".into(), folder: true, ..Default::default() },
        ];
        let text = crate::instructions::turn_text("Compare these", &[], None, false);
        let sent = with_references(&text, &files);
        assert!(
            sent.starts_with("Compare these\n\n[Attached file \"Report \\\"Q3\\\".pdf\" is saved at: /store/files/t/1-Report.pdf]\n\n"),
            "{sent}"
        );
        assert!(sent.contains("[Attached file \"Letter.docx\" is saved at: /store/files/t/2-Letter.docx (text extracted to: /store/files/t/2-Letter.docx.txt)]"));
        assert!(sent.contains("[Attached folder \"Photos\" is at: /Users/m/Photos]"));
        assert!(sent.ends_with(crate::instructions::REPLY_FORMAT));
        assert_eq!(with_references("plain", &[]), "plain");
        assert_eq!(summary(&[pdf("a", 1, None)]), "Attached a file: a.pdf");
        assert_eq!(mime_for("Deck.PPTX"), "application/vnd.openxmlformats-officedocument.presentationml.presentation");
    }
}
