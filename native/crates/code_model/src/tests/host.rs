//! The `detectIndent` and code-file cases of `tests/code-host.test.ts`.
//! Files go only under scratch folders in the system temporary directory,
//! removed when each test ends.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::*;

/// A scratch vault, removed on drop.
struct Vault(PathBuf);

impl Vault {
    fn new() -> Vault {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("code-model-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let root = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // Symbolic links in the temporary directory's own path (macOS's /var) aren't the vault's.
        Vault(std::fs::canonicalize(&root).unwrap())
    }

    fn root(&self) -> &Path {
        &self.0
    }

    fn read(&self, relative: &str) -> String {
        std::fs::read_to_string(self.0.join(relative)).unwrap()
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn detects_the_indentation_a_file_uses() {
    let python = IndentConfig { tabs: false, size: 4 };
    assert_eq!(detect_indent("def f():\n  return 1\n", python), IndentConfig { tabs: false, size: 2 });
    assert_eq!(detect_indent("func f() {\n\treturn\n}\n", python), IndentConfig { tabs: true, size: 4 });
    assert_eq!(detect_indent("x = 1\n", python), python);
    // A rope reads the same lines; the most common step wins, the first seen on a tie.
    let text = "a:\n   b\n   c:\n      d\nx\n  y\n";
    assert_eq!(detect_indent(&ropey::Rope::from_str(text), python), detect_indent(text, python));
    assert_eq!(detect_indent(text, python).size, 3);
}

#[test]
fn knows_which_files_are_code() {
    assert_eq!(language_of("Code/two_sum.py").map(|l| l.id), Some("python"));
    assert_eq!(language_of("main.CPP").map(|l| l.id), Some("cpp"));
    assert!(!is_code_path("notes.md"));
    assert!(!is_code_path("readme.txt"));
    assert!(!is_code_path("Site/index.html"));
    assert!(is_code_path("a.tsx"));
    assert!(language_of(".py").is_none());
    assert_eq!(language("nope").id, "plaintext");
    assert!(language("python").indent_after_matches("    if x:  # note"));
    assert!(!language("python").indent_after_matches("d = 1"));
    assert!(!language("rust").indent_after_matches("x:"));
}

#[test]
fn creates_a_file_from_the_language_template_in_the_code_folder_never_over_an_existing_one() {
    let vault = Vault::new();
    let root = vault.root();
    let created = create_code_file(root, "Interview Prep/two_sum", Some("python"), "Code").unwrap();
    assert_eq!(created, CreatedCodeFile { path: "Code/Interview Prep/two_sum.py".into(), line: 0, character: 0 });
    assert_eq!(vault.read(&created.path), "\n");
    let error = create_code_file(root, "Interview Prep/two_sum.py", Some("python"), "Code").unwrap_err();
    assert_eq!(error, CodeFileError { message: "Code/Interview Prep/two_sum.py already exists.".into(), code: "EXISTS" });
    assert_eq!(vault.read(&created.path), "\n");
    let go = create_code_file(root, "hello", Some("go"), "Code").unwrap();
    assert_eq!(go, CreatedCodeFile { path: "Code/hello.go".into(), line: 3, character: 1 });
    assert_eq!(vault.read(&go.path), "package main\n\nfunc main() {\n\t\n}\n");
    assert_eq!(create_code_file(root, "a", Some("rust"), "Practice").unwrap().path, "Practice/a.rs");
    assert!(create_code_file(root, "../escape", Some("python"), "Code").is_err());
}

#[test]
fn checks_names_languages_folders_and_links() {
    let vault = Vault::new();
    let root = vault.root();
    let code = |name: &str, language: &str, folder: &str| create_code_file(root, name, Some(language), folder).map_err(|e| e.code);
    // Every language can be created; ones without a template start empty.
    assert_eq!(create_code_file(root, "data", Some("json"), "Code").unwrap().path, "Code/data.json");
    assert_eq!(code("a", "nope", "Code"), Err("LANGUAGE"));
    assert_eq!(code("  /  ", "python", "Code"), Err("NAME"));
    assert_eq!(code("a:b", "python", "Code"), Err("NAME"));
    assert_eq!(code(&"x".repeat(201), "python", "Code"), Err("NAME"));
    assert_eq!(
        create_code_file(root, "a?", Some("python"), "Code").unwrap_err().message,
        "Use a file name without \\ : * ? \" < > or |."
    );
    assert_eq!(code("../escape", "python", "Code"), Err("PATH"));
    assert_eq!(code(".hidden", "python", "Code"), Err("PATH"));
    assert_eq!(code("a//b", "python", "Code"), Err("PATH"));
    // Slashes around the name and the folder go; an empty folder setting is the default, "/" the vault root.
    assert_eq!(create_code_file(root, " /lead/ ", Some("bash"), "/Scripts/").unwrap().path, "Scripts/lead.sh");
    assert_eq!(create_code_file(root, "b", Some("javascript"), "").unwrap().path, "Code/b.js");
    let top = create_code_file(root, "top.ts", Some("typescript"), "/").unwrap();
    assert_eq!(top.path, "top.ts");
    // The name's own extension wins, known or not; no language means no extension.
    assert_eq!(create_code_file(root, "x.js", Some("typescript"), "/").unwrap().path, "x.js");
    let toml = create_code_file(root, "Cargo.toml", Some("rust"), "Code").unwrap();
    assert_eq!((toml.path.as_str(), vault.read(&toml.path).as_str()), ("Code/Cargo.toml", "\n"));
    assert_eq!(create_code_file(root, "Makefile", None, "Code").unwrap().path, "Code/Makefile");
    assert_eq!(create_code_file(root, "Tools/run.sh", None, "Code").unwrap().path, "Code/Tools/run.sh");
    assert_eq!(vault.read("Code/Tools/run.sh"), "#!/usr/bin/env bash\nset -euo pipefail\n\n\n");
    assert_eq!(code("trailing.", "python", "Code"), Err("NAME"));
    assert_eq!(new_file_name(" v1.2/notes ", Some("python")), "v1.2/notes.py");
    assert_eq!(new_file_name("notes.md", Some("python")), "notes.md");
    let cpp = create_code_file(root, "main", Some("cpp"), "Code").unwrap();
    assert_eq!((cpp.line, cpp.character), (3, 4));

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("Code"), root.join("Linked")).unwrap();
        let error = create_code_file(root, "c", Some("python"), "Linked").unwrap_err();
        assert_eq!((error.message.as_str(), error.code), ("Linked files and folders are not supported in this version.", "PATH"));
        assert!(!root.join("Code/c.py").exists());
    }
}

#[test]
fn notebooks_are_code_paths_and_wide_names_are_safe() {
    assert!(crate::is_code_path("Classes/a1.ipynb"));
    assert!(crate::is_notebook_path("A.IPYNB"));
    // Ends in a character wider than one byte: no panic.
    assert!(!crate::is_code_path("Notes/见面（会议）"));
    assert!(!crate::is_notebook_path("（）"));
}
