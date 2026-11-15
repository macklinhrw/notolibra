//! Score files in a vault: `.ly` files in the Scores folder.

use std::path::Path;

/// The folder new scores go in.
pub const SCORES_FOLDER: &str = "Scores";

/// Makes a new score (one empty bar of 4/4) in the Scores folder, named
/// `<stem>.ly` (with ` 2`, ` 3`… when taken), and returns its vault path.
pub fn create(vault: &Path, stem: &str) -> std::io::Result<String> {
    let path = (1..)
        .map(|n| if n == 1 { format!("{SCORES_FOLDER}/{stem}.ly") } else { format!("{SCORES_FOLDER}/{stem} {n}.ly") })
        .find(|path| !vault.join(path).exists())
        .unwrap();
    let file = vault.join(&path);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&file, crate::write::write(&crate::edit::Editor::blank()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    #[test]
    fn creates_numbered() {
        let dir = std::env::temp_dir().join(format!("score-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(super::create(&dir, "Untitled").unwrap(), "Scores/Untitled.ly");
        assert_eq!(super::create(&dir, "Untitled").unwrap(), "Scores/Untitled 2.ly");
        let text = std::fs::read_to_string(dir.join("Scores/Untitled.ly")).unwrap();
        assert!(crate::read_lilypond(&text).is_ok(), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
