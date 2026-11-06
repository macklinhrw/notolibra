//! The Code applet's languages and editing rules (`src/code/common/languages.ts`,
//! `src/code/editor/*.ts`), without gpui.
//!
//! Every function is a pure function of the text, as in the Electron editor:
//! it returns a [`Plan`] (edits in offsets before the change, selections
//! after it) or a small answer, and the editor applies it. Offsets are UTF-8
//! bytes where the TypeScript counts UTF-16 code units; each module notes
//! where that changes what a rule sees.
//!
//! - [`display`]: the editor's rows on screen, folds hidden and long lines
//!   wrapped, and indentation folding regions;
//! - [`text`]: the [`Text`] trait the rules read, for `str` and [`ropey::Rope`];
//! - [`languages`]: the language table, which files are code (`languages.ts`);
//! - [`plans`]: edits, selections, plans and their helpers (`plans.ts`);
//! - [`brackets`]: bracket pairs outside strings and comments (`brackets.ts`),
//!   the pair around the cursor and Go to Bracket;
//! - [`pairs`]: auto-closing brackets and quotes (`pairs.ts`);
//! - [`indent`]: Enter, Tab, Backspace, indent and outdent, and indentation
//!   detection (`indent.ts`, `detectIndent` in `electron/code/documents.ts`),
//!   plus re-indenting a paste and lining up Python's `else:` and friends;
//! - [`comments`]: toggling comments (`comments.ts`);
//! - [`lines`]: moving, copying, deleting and opening lines (`lines.ts`);
//! - [`commands`]: joining, transposing, sorting, changing case, deleting to
//!   either end of a line and a cursor per line (no TypeScript original);
//! - [`expand`]: Expand Selection (no TypeScript original);
//! - [`movement`]: cursor movement, by subwords too, and display columns
//!   (`movement.ts`, `display.ts`);
//! - [`filter`]: completion ranking and document words (`filter.ts`);
//! - [`snippets`]: LSP snippet expansion (`snippets.ts`);
//! - [`format`]: a formatter's result as minimal edits (`format.ts`);
//! - [`files`]: creating a code file from a template (`electron/code-files.ts`).
//!
//! Search lives in `editor_core::search`; completion, hover and signature
//! controllers are the gpui editor's.

pub mod brackets;
pub mod commands;
pub mod display;
pub mod comments;
pub mod expand;
pub mod files;
pub mod filter;
pub mod format;
pub mod indent;
mod js;
pub use code_languages as languages;
pub mod lines;
pub mod movement;
pub mod pairs;
pub mod plans;
pub mod snippets;
pub mod text;

#[cfg(test)]
mod tests;

pub use brackets::{
    Brackets, Unclosed, closer_of, enclosing_pair, jump_to_bracket, lex_brackets, match_bracket, open_call, opener_of,
};
pub use commands::{
    case, delete_to_line_end, delete_to_line_start, join_lines, select_line_ends, sort_lines, transpose,
};
pub use comments::{CommentSyntax, toggle_comment};
pub use expand::expand_selection;
pub use files::{CodeFileError, CreatedCodeFile, DEFAULT_CODE_FOLDER, create_code_file, new_file_name, safe_path};
pub use filter::{Rankable, fuzzy_score, rank_completions, word_candidates};
pub use format::minimal_edits;
pub use indent::{
    EnterContext, EnterText, backspace_indent, closer_indent, convert_indentation, detect_indent, enter_text, indent_lines, map_selection,
    outdent_lines, python_dedent, reindent_paste, tab_text,
};
pub use languages::{CODE_LANGUAGES, CodeLanguage, extension_of, is_code_path, is_notebook_path, language, language_of};
pub use lines::{Direction, copy_lines, delete_lines, insert_line_below, move_lines};
pub use pairs::{TypedChange, TypingContext, inside_empty_pair, quote_count, quotes_for, typed_change};
pub use plans::{
    Bias, Edit, IndentConfig, Plan, Selection, apply_edits, indent_unit, leading_whitespace, map_offset, row_groups,
    selected_rows, tidy_edits,
};
pub use snippets::{Snippet, SnippetOptions, SnippetStop, expand_snippet};
pub use text::Text;
