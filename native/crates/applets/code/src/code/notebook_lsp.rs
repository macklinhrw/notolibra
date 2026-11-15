//! Pyright across a notebook's cells (Stage 3, October 31, 2026; docs/code.md,
//! Notebooks → Python help): the code cells joined into one Python file
//! only the language server sees, so a name defined in one cell is known in
//! the cells after it, as the kernel runs them.
//!
//! - **The joined file** ([`Joined`]): a first line importing `display`
//!   (IPython gives it to every notebook), then each code cell in order,
//!   each ending with a line break. IPython's own lines (`%magic`, `!shell`)
//!   become spaces of the same length, so offsets stay the cell's.
//! - **Each code cell's document** has a [`CellBridge`]: requests go to the
//!   joined file at the cell's place, answers come back in the cell's
//!   offsets. A request first brings the joined file up to date with the
//!   cell's text, so it never lags the keystroke that asked.
//! - **Problems** for the joined file are split among the cells; those about
//!   notebook habits (a last line's value shown, `await` at the top level)
//!   are left out.
//! - **The Python** Pyright resolves imports in is the kernel's
//!   (`code_lsp::LanguageServers::set_python`).
//! - It follows Settings → Code → Use language servers (⌥L), as code files do.

use crate::code::document::{Answer, LanguageBridge};
use code_lsp::{LanguageServers, Location, Patch, Trigger, Versioned};
use ropey::Rope;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// The joined file's first lines. Type checking is off, as Pylance has it
/// for notebooks by default (Macklin, October 31, 2026: a cell that runs
/// fine was flagged, Pyright guessing a type from untyped scikit-learn):
/// what's left is mistakes that stop a cell, undefined names, imports that
/// can't be found, syntax. And IPython puts `display` in every notebook.
const PRELUDE: &str = "# pyright: reportAbstractUsage=false, reportArgumentType=false, reportAssertTypeFailure=false, reportAssignmentType=false, reportAttributeAccessIssue=false, reportCallIssue=false, reportFunctionMemberAccess=false, reportGeneralTypeIssues=false, reportIncompatibleMethodOverride=false, reportIncompatibleVariableOverride=false, reportInconsistentOverload=false, reportIndexIssue=false, reportInvalidTypeArguments=false, reportInvalidTypeForm=false, reportInvalidTypeVarUse=false, reportNoOverloadImplementation=false, reportOperatorIssue=false, reportOptionalCall=false, reportOptionalContextManager=false, reportOptionalIterable=false, reportOptionalMemberAccess=false, reportOptionalOperand=false, reportOptionalSubscript=false, reportOverlappingOverload=false, reportPossiblyUnboundVariable=false, reportPrivateImportUsage=false, reportRedeclaration=false, reportReturnType=false, reportSelfClsParameterName=false, reportTypeCommentUsage=false, reportTypedDictNotRequiredAccess=false, reportUnboundVariable=false, reportUnhashable=false, reportUnsupportedDunderAll=false, reportUnusedCoroutine=false, reportUnusedExcept=false, reportUnusedExpression=false\nfrom IPython.display import display\n";

/// One code cell's place in the joined file.
#[derive(Clone, Debug)]
pub struct Span {
    pub id: String,
    pub start: usize,
    pub len: usize,
}

/// The joined file and what the server was last told.
pub struct Joined {
    pub languages: Option<LanguageServers>,
    /// Its key with the language service, and where it would be on disk
    /// (beside the notebook, so imports resolve from its folder).
    pub path: String,
    pub absolute: PathBuf,
    /// The code cells' sources, in order.
    pub sources: Vec<(String, String)>,
    pub text: String,
    pub spans: Vec<Span>,
    /// The server's version of it (opened at 1, one more each change).
    pub version: u64,
    /// Definitions inside the notebook: the cell and its line and UTF-16
    /// character, for the view to show.
    pub navigate: futures::channel::mpsc::UnboundedSender<(String, usize, usize)>,
}

/// A cell's source as the server sees it: IPython's lines blanked.
fn python_of(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with('%') || trimmed.starts_with('!') {
            let body = line.trim_end_matches(['\n', '\r']);
            out.extend(std::iter::repeat_n(' ', body.len()));
            out.push_str(&line[body.len()..]);
        } else {
            out.push_str(line);
        }
    }
    out
}

/// The joined text and each cell's span.
pub fn join(sources: &[(String, String)]) -> (String, Vec<Span>) {
    let mut text = String::from(PRELUDE);
    let mut spans = Vec::new();
    for (id, source) in sources {
        let start = text.len();
        text.push_str(&python_of(source));
        spans.push(Span { id: id.clone(), start, len: source.len() });
        if !text.ends_with('\n') {
            text.push('\n');
        }
    }
    (text, spans)
}

/// The edits taking `old` to `new`, each in the coordinates the ones before it left.
fn patches(old: &str, new: &str) -> Vec<Patch> {
    let mut out = Vec::new();
    let mut shift: isize = 0;
    for edit in text_crdt::diff_text(old, new, Default::default()) {
        let start = (edit.start as isize + shift) as usize;
        out.push(Patch { start, end: start + (edit.end - edit.start), text: edit.text.clone() });
        shift += edit.text.len() as isize - (edit.end - edit.start) as isize;
    }
    out
}

impl Joined {
    /// Opens the joined file with the language service.
    pub fn open(&mut self) {
        let (text, spans) = join(&self.sources);
        self.text = text;
        self.spans = spans;
        self.version = 1;
        if let Some(languages) = &self.languages {
            // Its own surface: notebooks can have a server apart from files'.
            languages.open_in(&self.path, &self.absolute, "python", Rope::from_str(&self.text), 1, code_lsp::Surface::Notebook);
        }
    }

    pub fn close(&mut self) {
        if let Some(languages) = self.languages.take() {
            languages.close(&self.path);
        }
    }

    /// The server takes the cells as they are now.
    pub fn sync(&mut self) {
        let (text, spans) = join(&self.sources);
        self.spans = spans;
        if text == self.text {
            return;
        }
        let edits = patches(&self.text, &text);
        self.text = text;
        if let Some(languages) = &self.languages {
            languages.change(&self.path, &edits);
            self.version += 1;
        }
    }

    pub fn set_source(&mut self, id: &str, source: String) {
        if let Some(entry) = self.sources.iter_mut().find(|(cell, _)| cell == id)
            && entry.1 != source
        {
            entry.1 = source;
        }
    }

    pub fn span(&self, id: &str) -> Option<&Span> {
        self.spans.iter().find(|s| s.id == id)
    }

    /// A cell's offset in the joined file, after taking the cell's text now.
    fn place(&mut self, id: &str, text: &Rope, offset: usize) -> Option<(LanguageServers, String, usize)> {
        self.set_source(id, text.to_string());
        self.sync();
        let languages = self.languages.clone()?;
        let span = self.span(id)?;
        Some((languages, self.path.clone(), span.start + offset.min(span.len)))
    }

    /// The cell holding a joined file's line, and the line in the cell.
    fn cell_at_line(&self, line: usize) -> Option<(String, usize)> {
        let start = self.text.split_inclusive('\n').take(line).map(str::len).sum::<usize>();
        let span = self.spans.iter().find(|s| start >= s.start && start <= s.start + s.len)?;
        let cell_line = self.text[span.start..start].matches('\n').count();
        Some((span.id.clone(), cell_line))
    }
}

/// A code cell's language features, through the joined file.
pub struct CellBridge {
    pub id: String,
    pub joined: Rc<RefCell<Joined>>,
}

impl LanguageBridge for CellBridge {
    fn triggers(&self) -> (Vec<String>, Vec<String>) {
        let joined = self.joined.borrow();
        joined.languages.as_ref().map(|l| l.triggers(&joined.path)).unwrap_or_default()
    }

    fn resolve_completion(&self, item: serde_json::Value) -> Option<Answer<Option<code_lsp::Resolved>>> {
        let joined = self.joined.borrow();
        let languages = joined.languages.as_ref()?;
        Some(Box::pin(languages.resolve_completion(&joined.path, item)))
    }

    fn server(&self) -> Option<&'static str> {
        let joined = self.joined.borrow();
        joined.languages.as_ref()?.server_of(&joined.path)
    }

    fn hover(&self, text: &Rope, _version: u64, offset: usize) -> Option<Answer<Option<code_lsp::HoverReply>>> {
        let (languages, path, at) = self.joined.borrow_mut().place(&self.id, text, offset)?;
        Some(Box::pin(languages.hover_reply(&path, at)))
    }

    fn completion(
        &self,
        text: &Rope,
        version: u64,
        offset: usize,
        trigger: Trigger,
    ) -> Option<Answer<Option<Versioned<code_lsp::CompletionList>>>> {
        let (languages, path, at) = self.joined.borrow_mut().place(&self.id, text, offset)?;
        let answer = languages.completion(&path, at, trigger);
        let (joined, id) = (self.joined.clone(), self.id.clone());
        Some(Box::pin(async move {
            let list = answer.await?;
            let joined = joined.borrow();
            // Edited since it was asked: the answer is for older text.
            if list.version != joined.version {
                return None;
            }
            let span = joined.span(&id)?.clone();
            let inside = |edit: &code_lsp::Edit| edit.start >= span.start && edit.end <= span.start + span.len;
            let local = |edit: &code_lsp::Edit| code_lsp::Edit {
                start: edit.start - span.start,
                end: edit.end - span.start,
                text: edit.text.clone(),
            };
            let items = list
                .value
                .items
                .into_iter()
                .filter(|item| inside(&item.edit))
                .map(|mut item| {
                    item.edit = local(&item.edit);
                    // An auto-import goes above the cells: only edits in this cell are kept.
                    item.additional_edits = item.additional_edits.iter().filter(|e| inside(e)).map(local).collect();
                    item
                })
                .collect();
            Some(Versioned { version, value: code_lsp::CompletionList { items, incomplete: list.value.incomplete } })
        }))
    }

    fn signature_help(&self, text: &Rope, _version: u64, offset: usize) -> Option<Answer<Option<code_lsp::SignatureHelp>>> {
        let (languages, path, at) = self.joined.borrow_mut().place(&self.id, text, offset)?;
        Some(Box::pin(languages.signature_help(&path, at)))
    }

    fn definition(&self, text: &Rope, _version: u64, offset: usize) -> Option<Answer<Option<Location>>> {
        let (languages, path, at) = self.joined.borrow_mut().place(&self.id, text, offset)?;
        let answer = languages.definition(&path, at);
        let joined = self.joined.clone();
        Some(Box::pin(async move {
            let location = answer.await?;
            let joined = joined.borrow();
            if location.absolute != joined.absolute {
                return Some(location);
            }
            // In the notebook: the view shows the cell.
            if let Some((cell, line)) = joined.cell_at_line(location.line) {
                let _ = joined.navigate.unbounded_send((cell, line, location.character));
            }
            None
        }))
    }
}

/// Problems about notebook habits, not mistakes: a cell's last value shown,
/// `await` at the top level (IPython runs it), names IPython defines.
pub fn is_notebook_noise(message: &str) -> bool {
    message.contains("Expression value is unused")
        || message.contains("allowed only within async function")
        || message.contains("\"get_ipython\" is not defined")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_cells_with_offsets_kept() {
        let sources = vec![("a".to_owned(), "%matplotlib inline\nx = 1".to_owned()), ("b".to_owned(), "print(x)\n".to_owned())];
        let (text, spans) = join(&sources);
        assert!(text.starts_with(PRELUDE));
        assert_eq!(&text[spans[0].start..spans[0].start + spans[0].len], "                  \nx = 1");
        assert_eq!(&text[spans[1].start..spans[1].start + spans[1].len], "print(x)\n");
        assert!(text.ends_with('\n'));
    }
}
