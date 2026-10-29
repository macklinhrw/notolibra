//! Note-backed annotations (`pdfAnnotations`, `pdfAnnotationSelector`):
//! every reference in the vault's notes whose target resolves to this PDF
//! and carries a fragment. Annotations live in Markdown only, as in the
//! Electron app (docs/pdf.md: "Annotate in note"); PDF bytes never change.
//!
//! Notes' references come from the vault index (`crate::index`, read once
//! per version of each note) and are resolved with the page resolver over
//! the vault's PDFs (the Electron resolver given the PDF catalog as its
//! notes). Only references naming a PDF are resolved; nothing is read.
//! Until October 18, 2026 this kept its own cache and walked the vault.

use super::links::{Annotation, location};
use note_model::references::NoteReference;
use note_model::rename::{PageResolver, decode_uri_component};
use std::path::Path;

/// `pdf`'s annotations, in note order then reference order. Blocks (it
/// waits briefly for the index's first scan); call it off the UI thread.
#[cfg(test)]
pub fn annotations(vault: &Path, pdf: &str) -> Vec<Annotation> {
    scan(vault, pdf).0
}

/// [`annotations`], and the PDF's highlights note (`super::highlights_note`):
/// the note whose `pdf:` property links the PDF (the first by path when
/// several do).
pub fn scan(vault: &Path, pdf: &str) -> (Vec<Annotation>, Option<String>) {
    let index = crate::index::of(vault);
    index.wait_ready(std::time::Duration::from_secs(10));
    let resolver = index.pdf_resolver();
    let mut records = index.records();
    records.sort_by(|a, b| a.path.cmp(&b.path));
    let mut out = Vec::new();
    let mut highlights_note = None;
    for note in &records {
        for reference in note.references.iter() {
            // `.pdf` survives the wiki links' encoding.
            if reference.target.to_ascii_lowercase().contains(".pdf") {
                if highlights_note.is_none() && names_pdf(&note.path, reference, pdf, &resolver) {
                    highlights_note = Some(note.path.clone());
                }
                collect(&note.path, reference, pdf, &resolver, &mut out);
            }
        }
    }
    (out, highlights_note)
}

/// Whether a reference is a `pdf:` property linking `pdf`.
fn names_pdf(note: &str, reference: &NoteReference, pdf: &str, resolver: &PageResolver) -> bool {
    let context = &reference.excerpt.context;
    !reference.target.contains('#')
        && context.first().map(String::as_str) == Some("Properties")
        && context.get(1).map(String::as_str) == Some(super::highlights_note::PROPERTY)
        && resolver.resolve(note, &reference.target).as_deref() == Some(pdf)
}

/// `collect`: one reference, if it names `pdf` with a fragment.
fn collect(note: &str, reference: &NoteReference, pdf: &str, resolver: &PageResolver, out: &mut Vec<Annotation>) {
    let mut target = reference.target.clone();
    if let Some(rest) = target.strip_prefix("brain-note:") {
        match decode_uri_component(rest) {
            Some(decoded) => target = decoded,
            None => return,
        }
    }
    let Some(hash) = target.find('#') else { return };
    if resolver.resolve(note, &reference.target).as_deref() != Some(pdf) {
        return;
    }
    out.push(Annotation {
        location: location(&target[hash + 1..]),
        path: note.to_owned(),
        title: vault_index::catalog::title_of(note),
        position: reference.excerpt.from,
        preview: reference.excerpt.snippet.clone(),
        context: reference.excerpt.context.clone(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_references_to_the_pdf() {
        let vault = std::env::temp_dir().join(format!("notolibra-pdf-annotations-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&vault);
        std::fs::create_dir_all(vault.join("Papers")).unwrap();
        std::fs::write(vault.join("Papers/Reading.pdf"), b"%PDF-1.4\n").unwrap();
        std::fs::write(vault.join("Other.pdf"), b"%PDF-1.4\n").unwrap();
        std::fs::write(
            vault.join("Notes.md"),
            "# Notes\n\n> A useful passage\n\n[[/Papers/Reading.pdf#page=2&selection=2,0,2,27&color=Red|p.2]]\n\nSee [[Reading.pdf#page=3]] and [[Reading.pdf]] and [[Other.pdf#page=1]].\n",
        )
        .unwrap();
        let found = annotations(&vault, "Papers/Reading.pdf");
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].location.selection, Some([2, 0, 2, 27]));
        assert_eq!(found[0].location.color.as_deref(), Some("#ea5252"));
        assert_eq!(found[1].location.page, 3);
        assert_eq!(found[0].path, "Notes.md");
        assert_eq!(found[0].title, "Notes");
        // A changed note is read again (the app tells the index of its
        // writes; the watcher brings other apps').
        std::fs::write(vault.join("Notes.md"), "[[Reading.pdf#page=5]]\n").unwrap();
        let index = crate::index::of(&vault);
        index.touched(["Notes.md".to_owned()]);
        index.flush();
        let found = annotations(&vault, "Papers/Reading.pdf");
        assert_eq!(found.iter().map(|a| a.location.page).collect::<Vec<_>>(), [5]);
        // The highlights note names its PDF with `pdf:`.
        assert_eq!(scan(&vault, "Papers/Reading.pdf").1, None);
        std::fs::create_dir_all(vault.join("Book notes/Reading")).unwrap();
        std::fs::write(vault.join("Book notes/Reading/Reading.md"), super::super::highlights_note::template("Papers/Reading.pdf")).unwrap();
        index.touched(["Book notes/Reading/Reading.md".to_owned()]);
        index.flush();
        assert_eq!(scan(&vault, "Papers/Reading.pdf").1.as_deref(), Some("Book notes/Reading/Reading.md"));
        assert_eq!(scan(&vault, "Other.pdf").1, None);
        let _ = std::fs::remove_dir_all(&vault);
    }
}
