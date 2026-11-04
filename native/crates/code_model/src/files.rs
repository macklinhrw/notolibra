//! Port of `electron/code-files.ts`: creating a new code file from its
//! language's template, and the `safePath` vault check it relies on
//! (`electron/vault-files.ts`).

use std::fmt;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::js;
use crate::languages::{CODE_LANGUAGES, extension_of, language, language_of};

/// The Code folder when the setting is empty (`defaultCodeFolder`).
pub const DEFAULT_CODE_FOLDER: &str = "Code";

/// A file [`create_code_file`] made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatedCodeFile {
    /// Vault-relative, with `/` separators.
    pub path: String,
    /// Where the template puts the cursor: a row, and a byte column in it
    /// (the built-in templates are ASCII, so it equals the TypeScript's
    /// UTF-16 column).
    pub line: usize,
    pub character: usize,
}

/// Why a code file couldn't be created: a message for the user, and the
/// Electron app's error code (`LANGUAGE`, `NAME`, `PATH`, `EXISTS`, `IO`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeFileError {
    pub message: String,
    pub code: &'static str,
}

impl CodeFileError {
    fn new(message: impl Into<String>, code: &'static str) -> CodeFileError {
        CodeFileError { message: message.into(), code }
    }

    fn io(error: std::io::Error) -> CodeFileError {
        CodeFileError::new(error.to_string(), "IO")
    }
}

impl fmt::Display for CodeFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CodeFileError {}

/// `safePath`'s message for hidden, absolute and escaping paths.
const PATH_ERROR: &str = "Choose a visible path inside this vault.";
/// `safePath`'s message for links.
const LINK_ERROR: &str = "Linked files and folders are not supported in this version.";

/// `safePath(root, relative, allowMissing)`: the absolute path of a visible
/// vault path, refusing `..`, `.`, hidden segments and symbolic links at
/// every component.
pub fn safe_path(root: &Path, relative: &str, allow_missing: bool) -> Result<PathBuf, CodeFileError> {
    if relative.is_empty()
        || relative.starts_with('/')
        || relative.contains('\\')
        || relative.split('/').any(|part| part.is_empty() || part == "." || part == ".." || part.starts_with('.'))
    {
        return Err(CodeFileError::new(PATH_ERROR, "PATH"));
    }
    let mut current = root.to_path_buf();
    for part in relative.split('/') {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(CodeFileError::new(LINK_ERROR, "PATH")),
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound && allow_missing => {}
            Err(error) => return Err(CodeFileError::io(error)),
        }
    }
    Ok(current)
}

/// `/^\/+|\/+$/g` removed.
fn trim_slashes(text: &str) -> &str {
    text.trim_matches('/')
}

/// The file name a new file gets: `name` as typed when its last part has
/// an extension (any extension, known or not), else with `language`'s
/// first extension added. With no language, the name stays as typed
/// ("Makefile").
pub fn new_file_name(name: &str, language_id: Option<&str>) -> String {
    let clean = trim_slashes(js::trim(name));
    match language_id {
        Some(id) if extension_of(clean).is_empty() && !clean.is_empty() => format!("{clean}.{}", language(id).extensions[0]),
        _ => clean.to_string(),
    }
}

/// A new file in the Code folder (Settings, Code). `name` may include
/// subfolders ("Interview Prep/two_sum") and any extension
/// ([`new_file_name`]: a name without one gets `language_id`'s). The file
/// starts with its language's template, if it has one, and never replaces
/// an existing file. `code_folder` is the `codeFolder` setting: empty means
/// [`DEFAULT_CODE_FOLDER`], and `"/"` the vault root.
pub fn create_code_file(
    root: &Path,
    name: &str,
    language_id: Option<&str>,
    code_folder: &str,
) -> Result<CreatedCodeFile, CodeFileError> {
    if language_id.is_some_and(|id| !CODE_LANGUAGES.iter().any(|l| l.id == id)) {
        return Err(CodeFileError::new("Choose a language for the new file.", "LANGUAGE"));
    }
    let clean = trim_slashes(js::trim(name));
    if clean.is_empty()
        || js::utf16_len(clean) > 200
        || clean.chars().any(|c| matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\u{0}'..='\u{1f}'))
    {
        return Err(CodeFileError::new("Use a file name without \\ : * ? \" < > or |.", "NAME"));
    }
    if clean.ends_with('.') {
        return Err(CodeFileError::new("End the file name with a letter or digit, not a dot.", "NAME"));
    }
    let named = new_file_name(clean, language_id);
    let template = language_of(&named).and_then(|language| language.template).unwrap_or("$0\n");
    let folder = trim_slashes(if code_folder.is_empty() { DEFAULT_CODE_FOLDER } else { code_folder });
    let relative = if folder.is_empty() { named } else { format!("{folder}/{named}") };
    let absolute = safe_path(root, &relative, true)?;
    if let Some(parent) = absolute.parent() {
        std::fs::create_dir_all(parent).map_err(CodeFileError::io)?;
    }
    let marker = template.find("$0").unwrap_or(0);
    let content = template.replacen("$0", "", 1);
    let mut file = OpenOptions::new().write(true).create_new(true).open(&absolute).map_err(|error| {
        if error.kind() == ErrorKind::AlreadyExists {
            CodeFileError::new(format!("{relative} already exists."), "EXISTS")
        } else {
            CodeFileError::io(error)
        }
    })?;
    file.write_all(content.as_bytes()).map_err(CodeFileError::io)?;
    let before = &template[..marker];
    let line = before.matches('\n').count();
    let character = before.len() - before.rfind('\n').map_or(0, |at| at + 1);
    Ok(CreatedCodeFile { path: relative, line, character })
}
