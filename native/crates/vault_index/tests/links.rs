//! Link resolution parity with the Electron app: the cases of
//! `tests/links.test.ts` (`resolveLink`) and `tests/page-tags.test.ts`
//! (`pageResolver`, `createReferencedPage`), on real temporary vaults read
//! through the catalog.

use note_model::rename::{PageResolver, encode_uri_component, page_link};
use std::path::PathBuf;
use vault_index::catalog::{Catalog, walk};
use vault_index::links::{Destination, referenced_page, resolve_link};

struct Vault {
    root: PathBuf,
}

impl Vault {
    fn new(name: &str, files: &[(&str, &str)]) -> Vault {
        let root = std::env::temp_dir().join(format!("vault-index-links-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let vault = Vault { root };
        for (path, text) in files {
            vault.write(path, text);
        }
        vault
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn mkdir(&self, path: &str) {
        std::fs::create_dir_all(self.root.join(path)).unwrap();
    }

    /// The catalog and `pageResolver(snapshot)`: notes with their aliases.
    fn index(&self) -> (Catalog, PageResolver) {
        let catalog = Catalog::new(walk(&self.root, ""));
        let (files, folders) = catalog.link_paths();
        let notes: Vec<(String, Vec<String>)> = catalog
            .notes()
            .map(|e| {
                let text = std::fs::read_to_string(self.root.join(&e.path)).unwrap();
                (e.path.clone(), note_model::rename::page_aliases(&text))
            })
            .collect();
        let resolver = PageResolver::new(&self.root.to_string_lossy(), &notes, &folders, &files);
        (catalog, resolver)
    }

    /// `resolveLink(root, from, raw, pages)`.
    fn resolve(&self, from: &str, raw: &str) -> Result<Destination, (String, String)> {
        let (catalog, pages) = self.index();
        resolve_link(&self.root, &catalog, &pages, from, raw).map_err(|e| (e.code.to_owned(), e.message))
    }

    /// `resolveLink` without pages, as `tests/links.test.ts` calls it.
    fn resolve_plain(&self, from: &str, raw: &str) -> Result<Destination, (String, String)> {
        let catalog = Catalog::new(walk(&self.root, ""));
        resolve_link(&self.root, &catalog, &PageResolver::default(), from, raw).map_err(|e| (e.code.to_owned(), e.message))
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn wiki(target: &str) -> String {
    format!("brain-note:{}", encode_uri_component(target))
}

fn note(path: &str, fragment: &str) -> Destination {
    Destination::Note { path: path.into(), fragment: fragment.into() }
}

fn path_of(result: &Result<Destination, (String, String)>) -> Option<&str> {
    result.as_ref().ok().and_then(Destination::vault_path)
}

fn links_fixture(name: &str) -> Vault {
    let files = [
        "Course/Home.md",
        "Course/Lesson one.md",
        "Archive/Lesson one.md",
        "Course/sub/日本語.md",
        "Other/Target.md",
        "assets/Guide.pdf",
        "assets/Audio.mp3",
        "assets/Exercise.html",
    ];
    Vault::new(name, &files.map(|f| (f, "# Note\n")))
}

#[test]
fn resolves_local_root_shortest_unique_encoded_and_unicode_note_paths() {
    let v = links_fixture("local");
    let from = "Course/Home.md";
    assert_eq!(v.resolve_plain(from, &wiki("Lesson one")), Ok(note("Course/Lesson one.md", "")));
    assert_eq!(v.resolve_plain(from, "../Other/Target.md"), Ok(note("Other/Target.md", "")));
    assert_eq!(v.resolve_plain(from, "Course/Lesson%20one.md"), Ok(note("Course/Lesson one.md", "")));
    assert_eq!(v.resolve_plain(from, &wiki("sub/日本語")), Ok(note("Course/sub/日本語.md", "")));
    assert_eq!(v.resolve_plain(from, &wiki("Target#Details")), Ok(note("Other/Target.md", "Details")));
    assert_eq!(v.resolve_plain(from, "#%5Eitem"), Ok(note("Course/Home.md", "^item")));
}

#[test]
fn opens_attachment_names_local_files_and_folders_preserving_pdf_fragments() {
    let v = links_fixture("attachments");
    let from = "Course/Home.md";
    assert_eq!(
        v.resolve_plain(from, &wiki("Guide.pdf")),
        Ok(Destination::Pdf { path: "assets/Guide.pdf".into(), fragment: String::new() })
    );
    let url = format!("file://{}#page=51", v.root.join("assets/Guide.pdf").display());
    assert_eq!(v.resolve_plain(from, &url), Ok(Destination::Pdf { path: "assets/Guide.pdf".into(), fragment: "page=51".into() }));
    let url = format!("file://{}", v.root.join("Course/Lesson one.md").display()).replace(' ', "%20");
    assert_eq!(v.resolve_plain(from, &url), Ok(note("Course/Lesson one.md", "")));
    match v.resolve_plain(from, "assets") {
        Ok(Destination::File { path, .. }) => assert_eq!(path, v.root.join("assets")),
        other => panic!("{other:?}"),
    }
    for name in ["Audio.mp3", "Exercise.html"] {
        assert!(matches!(v.resolve_plain(from, &wiki(name)), Ok(Destination::File { .. })), "{name}");
    }
}

#[test]
fn resolves_encoded_wiki_targets_inserted_by_the_file_picker() {
    let v = links_fixture("encoded");
    for name in ["A#B", "A|B", "100%", "A[B]"] {
        v.write(&format!("Other/{name}.md"), "# Special filename");
        let target = wiki(&format!("/Other/{}", encode_uri_component(name)));
        assert_eq!(path_of(&v.resolve_plain("Course/Home.md", &target)), Some(format!("Other/{name}.md").as_str()), "{name}");
    }
}

#[test]
fn keeps_native_app_urls_and_web_links_blocks_executable_protocols_and_missing_paths() {
    let v = links_fixture("external");
    let from = "Course/Home.md";
    for target in [
        "https://example.com/a?q=b#part",
        "mailto:test@example.com",
        "obsidian://open?vault=Notes&file=Home",
        "zotero://open-pdf/library/items/TEST?page=2",
    ] {
        assert_eq!(v.resolve_plain(from, target), Ok(Destination::External { url: target.into() }));
    }
    for target in ["javascript:alert(1)", "data:text/html,hello", "file:///missing/file.pdf", &wiki("Missing")] {
        assert!(v.resolve_plain(from, target).is_err(), "{target}");
    }
    // With the page resolver (as the app follows links), the ambiguous name.
    assert_eq!(v.resolve("Other/Target.md", &wiki("Lesson one")).unwrap_err().0, "AMBIGUOUS");
    // Without it, the disk walk's suffix match is ambiguous too.
    assert_eq!(v.resolve_plain("Other/Target.md", &wiki("Lesson one")).unwrap_err().0, "AMBIGUOUS");
}

#[test]
fn prefers_the_current_folder_and_then_nearest_ancestors_for_short_links() {
    for use_wiki in [false, true] {
        let v = links_fixture(if use_wiki { "near-wiki" } else { "near-md" });
        let link = |target: &str| if use_wiki { wiki(target) } else { target.to_owned() };
        let from = "Course/sub/日本語.md";
        assert_eq!(v.resolve(from, &link("Lesson one#Pending Checks")), Ok(note("Course/Lesson one.md", "Pending Checks")));
        v.write("Lesson one.md", "# Root");
        assert_eq!(path_of(&v.resolve(from, &link("Lesson one"))), Some("Course/Lesson one.md"));
        v.write("Course/sub/Lesson one.md", "# Current");
        assert_eq!(path_of(&v.resolve(from, &link("Lesson one"))), Some("Course/sub/Lesson one.md"));
        v.write("Course/sub/deep/Start.md", "# Start");
        assert_eq!(path_of(&v.resolve("Course/sub/deep/Start.md", &link("Lesson one"))), Some("Course/sub/Lesson one.md"));
    }
}

#[test]
fn honors_explicit_relative_and_root_paths_without_fallback() {
    for use_wiki in [false, true] {
        let v = links_fixture(if use_wiki { "explicit-wiki" } else { "explicit-md" });
        let link = |target: &str| if use_wiki { wiki(target) } else { target.to_owned() };
        let from = "Course/Home.md";
        v.write("Lesson one.md", "# Root");
        assert_eq!(path_of(&v.resolve(from, &link("./Lesson one"))), Some("Course/Lesson one.md"));
        assert_eq!(path_of(&v.resolve(from, &link("../Lesson one"))), Some("Lesson one.md"));
        assert_eq!(path_of(&v.resolve(from, &link("/Lesson one"))), Some("Lesson one.md"));
        // A missing explicit destination must not open a same-named file elsewhere.
        for target in ["./Target", "../Target", "/Target", "../../Other/Target"] {
            assert_eq!(v.resolve(from, &link(target)).unwrap_err().0, "NOT_FOUND", "{target}");
        }
    }
}

#[test]
fn prefers_nearby_native_documents_and_preserves_their_fragments() {
    let v = links_fixture("documents");
    v.write("Course/Guide.pdf", "%PDF-1.4");
    v.write("Guide.pdf", "%PDF-1.4");
    assert_eq!(
        v.resolve("Course/sub/日本語.md", &wiki("Guide.pdf#page=12")),
        Ok(Destination::Pdf { path: "Course/Guide.pdf".into(), fragment: "page=12".into() })
    );
}

/// `uses ordinary notes, aliases, nearby precedence and tagged-page ranking in one catalog`.
#[test]
fn page_resolver_uses_notes_aliases_and_nearby_precedence() {
    let v = Vault::new(
        "pages",
        &[
            ("Welcome.md", "---\ntags: [Project]\n---\n#Project #[[Project planning]] [[Project]] #notes/learning"),
            ("Project.md", "# Project"),
            ("Project planning.md", "# Planning"),
            ("Course/Project.md", "# Local"),
            ("Elsewhere/Project.md", "# Distant"),
            ("Learning.md", "---\naliases: [notes/learning]\n---\n# Learning"),
            ("Unused.md", "# Unused"),
        ],
    );
    v.mkdir("notes/learning");
    let (_, pages) = v.index();
    assert_eq!(pages.resolve("Course/Source.md", &page_link("Project")).as_deref(), Some("Course/Project.md"));
    assert_eq!(pages.resolve("Welcome.md", &page_link("notes/learning")).as_deref(), Some("Learning.md"));
    assert_eq!(pages.resolve("Welcome.md", &page_link("project planning")).as_deref(), Some("Project planning.md"));
    assert_eq!(v.resolve("Welcome.md", &page_link("notes/learning")), Ok(note("Learning.md", "")));
}

/// `uses short tag filenames when the source note resolves them, retaining paths for other matches`.
#[test]
fn page_options_targets_resolve_back_to_their_pages() {
    let v = Vault::new("tag-names", &[("Course/Topic.md", "# Local"), ("Archive/Topic.md", "# Other"), ("Archive/Unique.md", "# Unique")]);
    let index = vault_index::VaultIndex::open(&v.root, vault_index::Options { watch: false, ..Default::default() });
    assert!(index.wait_ready(std::time::Duration::from_secs(10)));
    let (options, _) = index.page_options(Some("Course/Source.md"));
    let target = |path: &str| options.iter().find(|o| o.path.as_deref() == Some(path)).and_then(|o| o.target.clone());
    assert_eq!(target("Course/Topic.md").as_deref(), Some("Topic"));
    assert_eq!(target("Archive/Topic.md").as_deref(), Some("/Archive/Topic"));
    assert_eq!(target("Archive/Unique.md").as_deref(), Some("Unique"));
    let (pages, _) = index.resolver();
    for option in &options {
        assert_eq!(pages.resolve("Course/Source.md", &page_link(option.target.as_deref().unwrap())), option.path, "{option:?}");
    }
}

/// `creates only opened missing references in the inbox, preserving names with aliases and existing files`.
#[test]
fn referenced_pages_are_named_as_electron_names_them() {
    let page = referenced_page(&page_link("notes/learning")).unwrap();
    assert_eq!(page.filename, "notes - learning");
    assert_eq!(page.content(&page.filename), "---\naliases: [\"notes/learning\"]\n---\n# notes/learning\n\n");
    assert_eq!(referenced_page("file:///outside.md"), None);
    assert_eq!(referenced_page(&page_link("../outside")), None);
    assert_eq!(referenced_page(&page_link("missing.pdf")), None);
    let percent = referenced_page(&page_link("A%20B")).unwrap();
    assert_eq!(percent.filename, "A%20B", "a literal percent sign is a valid page name");
    let collision = referenced_page(&page_link("A/B")).unwrap();
    assert_eq!(collision.filename, "A - B");
    assert!(collision.fallback().starts_with("A - B - ") && collision.fallback().len() == "A - B - ".len() + 8);
    assert_eq!(referenced_page(&page_link("Plain")).unwrap().content("Plain"), "# Plain\n\n");
}

// Scores open in the Score applet as code files open in Code
// (docs/sheet-music.md): by name, by path, and as a Markdown link.
#[test]
fn scores_open_in_the_app() {
    let v = Vault::new("scores", &[("Notes/Today.md", "x"), ("Scores/Lacrimosa - bars 1-8.ly", "{ c'1 }")]);
    let score = Destination::Code { path: "Scores/Lacrimosa - bars 1-8.ly".into(), fragment: String::new() };
    assert_eq!(v.resolve_plain("Notes/Today.md", &wiki("Lacrimosa - bars 1-8.ly")), Ok(score.clone()));
    assert_eq!(v.resolve_plain("Notes/Today.md", &wiki("Scores/Lacrimosa - bars 1-8.ly")), Ok(score.clone()));
    assert_eq!(v.resolve_plain("Notes/Today.md", "../Scores/Lacrimosa%20-%20bars%201-8.ly"), Ok(score));
}
