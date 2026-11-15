//! A three-page PDF made in code, for the PDF pane's unit tests and its
//! verification run (`crate::checks::pdf`).

/// `pdfFixture()` from archive/electron/scripts/pdf-fixture.mjs, byte for byte; with
/// `links`, page 1 also carries a link to page 3 and a web link.
pub fn fixture(links: bool) -> Vec<u8> {
    let mut objects: Vec<String> =
        vec!["<< /Type /Catalog /Pages 2 0 R /Outlines 11 0 R >>".into(), "<< /Type /Pages /Kids [3 0 R 5 0 R 7 0 R] /Count 3 >>".into()];
    for page in 1..=3 {
        let content_id = objects.len() + 2;
        let annots = if links && page == 1 { " /Annots [13 0 R 14 0 R]" } else { "" };
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 9 0 R >> /XObject << /Image 10 0 R >> >> /Contents {content_id} 0 R{annots} >>"));
        let stream = format!(
            "BT /F1 24 Tf 60 710 Td (Reading and remembering - {page}) Tj /F1 16 Tf 0 -60 Td (A useful passage on page {page}.) Tj 0 -30 Td (Knowledge grows through connections.) Tj 0 -40 Td (Copy a quote and return to its source.) Tj ET q 240 0 0 140 60 350 cm /Image Do Q"
        );
        objects.push(format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()));
    }
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    let image = "FFFFFFFF55555588FF000000>";
    objects.push(format!("<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{image}\nendstream", image.len()));
    objects.push("<< /Type /Outlines /First 12 0 R /Last 12 0 R /Count 1 >>".into());
    objects.push("<< /Title (Chapter two) /Parent 11 0 R /Dest [5 0 R /Fit] >>".into());
    if links {
        // Over "Knowledge grows through connections." and "Copy a quote…".
        objects.push("<< /Type /Annot /Subtype /Link /Rect [58 616 340 636] /Border [0 0 0] /Dest [7 0 R /XYZ 0 792 null] >>".into());
        objects.push(
            "<< /Type /Annot /Subtype /Link /Rect [58 576 330 596] /Border [0 0 0] /A << /S /URI /URI (https://example.com/source) >> >>"
                .into(),
        );
    }
    let mut body = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(body.len());
        body.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = body.len();
    body.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
    for offset in offsets {
        body.push_str(&format!("{offset:010} 00000 n \n"));
    }
    body.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1));
    body.into_bytes()
}
