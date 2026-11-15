//! Vault-relative paths (`/`-separated, no leading slash) and the safety
//! rules of `safePath` (`electron/vault-files.ts`) and `selectionRoots` /
//! `remapPath` (`src/shared/file-operations.ts`).

use std::path::{Path, PathBuf};

/// `hidden(name)`: dot files and `node_modules` never show or move on
/// their own.
pub fn hidden(name: &str) -> bool {
    name.starts_with('.') || name == "node_modules"
}

/// `parentOf(path)`: `""` for the vault root.
pub fn parent_of(path: &str) -> &str {
    path.rfind('/').map_or("", |at| &path[..at])
}

/// The last path segment.
pub fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `ancestors(path)`: each enclosing folder, outermost first.
pub fn ancestors(path: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut at = 0;
    while let Some(next) = path[at..].find('/') {
        result.push(path[..at + next].to_owned());
        at += next + 1;
    }
    result
}

/// `file === parent || file.startsWith(parent + '/')`.
pub fn within(file: &str, parent: &str) -> bool {
    file == parent || (file.len() > parent.len() && file.starts_with(parent) && file.as_bytes()[parent.len()] == b'/')
}

/// `[folder, name].filter(Boolean).join('/')`.
pub fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") }
}

/// `selectionRoots(paths)`: unique paths without those inside another
/// selected folder, sorted.
pub fn selection_roots(paths: &[String]) -> Vec<String> {
    let mut sorted: Vec<String> = paths.to_vec();
    sorted.sort();
    sorted.dedup();
    sorted.iter().filter(|file| !sorted.iter().any(|parent| parent != *file && within(file, parent))).cloned().collect()
}

/// `remapPath(file, moves)`: where `file` ends up after the first move
/// that contains it.
pub fn remap_path(file: &str, moves: &[(String, String)]) -> String {
    match moves.iter().find(|(from, _)| within(file, from)) {
        Some((from, to)) => format!("{to}{}", &file[from.len()..]),
        None => file.to_owned(),
    }
}

/// `path.extname(name)`: the final `.ext`, or `""` (a leading dot alone
/// isn't an extension).
pub fn extension(name: &str) -> &str {
    let name = base_name(name);
    match name.rfind('.') {
        Some(at) if at > 0 => &name[at..],
        _ => "",
    }
}

/// Whether `path` is a Markdown note (`/\.md$/i`).
pub fn is_markdown(path: &str) -> bool {
    path.len() >= 3 && path.is_char_boundary(path.len() - 3) && path[path.len() - 3..].eq_ignore_ascii_case(".md")
}

/// `safePath`'s message for hidden, absolute and escaping paths.
pub const PATH_ERROR: &str = "Choose a visible path inside this vault.";
/// `safePath`'s message for links.
pub const LINK_ERROR: &str = "Linked files and folders are not supported in this version.";

/// `safePath(root, relative, allowMissing)`: the absolute path of a
/// visible vault path, refusing `..`, hidden segments and symbolic links at
/// every component.
pub fn safe_path(root: &Path, relative: &str, allow_missing: bool) -> Result<PathBuf, String> {
    if relative.is_empty()
        || relative.starts_with('/')
        || relative.contains('\\')
        || relative.split('/').any(|part| part.is_empty() || part == "." || part == ".." || part.starts_with('.'))
    {
        return Err(PATH_ERROR.into());
    }
    walk_components(root, relative, allow_missing)
}

/// `guardedPath`: like [`safe_path`] but hidden segments are allowed (the
/// journal moves `.DS_Store` files with their folders, and edits
/// `.second-brain/settings.md`).
pub fn guarded_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    if relative.is_empty()
        || relative.starts_with('/')
        || relative.contains('\\')
        || relative.split('/').any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err("Invalid recovery path.".into());
    }
    walk_components(root, relative, true)
        .map_err(|error| if error == LINK_ERROR { "File operations do not follow symbolic links.".into() } else { error })
}

fn walk_components(root: &Path, relative: &str, allow_missing: bool) -> Result<PathBuf, String> {
    let mut current = root.to_path_buf();
    for part in relative.split('/') {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(LINK_ERROR.into()),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && allow_missing => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(current)
}

/// The explorer's name rule for new and renamed items: no path or filename
/// punctuation, no leading dot, no surrounding spaces.
pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name == name.trim()
        && !name.starts_with('.')
        && !name.chars().any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\u{00}'..='\u{1F}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn roots_drop_descendants() {
        assert_eq!(selection_roots(&strings(&["A/One.md", "A", "B", "AB", "A"])), strings(&["A", "AB", "B"]));
    }

    #[test]
    fn remap_follows_the_containing_move() {
        let moves = vec![("A".to_owned(), "B/A".to_owned())];
        assert_eq!(remap_path("A/One.md", &moves), "B/A/One.md");
        assert_eq!(remap_path("AB/One.md", &moves), "AB/One.md");
        assert_eq!(remap_path("A", &moves), "B/A");
    }

    #[test]
    fn path_helpers() {
        assert_eq!(ancestors("a/b/c.md"), strings(&["a", "a/b"]));
        assert_eq!(parent_of("a/b/c.md"), "a/b");
        assert_eq!(parent_of("c.md"), "");
        assert_eq!(extension("x/.hidden"), "");
        assert_eq!(extension("a.tar.gz"), ".gz");
        assert!(within("a/b", "a") && within("a", "a") && !within("ab", "a"));
        assert!(valid_name("Note 1.md") && !valid_name(" x") && !valid_name("a/b") && !valid_name(".x") && !valid_name(""));
    }

    #[test]
    fn safe_path_refuses_escapes_hidden_and_links() {
        let root = std::env::temp_dir().join(format!("vault-ops-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("A")).unwrap();
        std::os::unix::fs::symlink(root.join("A"), root.join("Link")).unwrap();
        assert!(safe_path(&root, "A", false).is_ok());
        assert_eq!(safe_path(&root, "..", false).unwrap_err(), PATH_ERROR);
        assert_eq!(safe_path(&root, "A/../B", false).unwrap_err(), PATH_ERROR);
        assert_eq!(safe_path(&root, ".git", false).unwrap_err(), PATH_ERROR);
        assert_eq!(safe_path(&root, "/etc", false).unwrap_err(), PATH_ERROR);
        assert_eq!(safe_path(&root, "Link/x", true).unwrap_err(), LINK_ERROR);
        assert!(safe_path(&root, "Missing", false).is_err());
        assert!(safe_path(&root, "Missing", true).is_ok());
        assert!(guarded_path(&root, ".DS_Store").is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }
}
