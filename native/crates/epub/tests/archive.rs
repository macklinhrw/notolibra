//! The bounded archive: archive-limits.ts's checks and messages, bounded
//! inflation, the DRM check and font deobfuscation.

mod common;

use common::{CONTAINER, ZipEntry, zip};
use epub::archive::{Archive, INPUT_LIMIT};
use sha1::{Digest, Sha1};

fn container() -> ZipEntry {
    ZipEntry::new("META-INF/container.xml", CONTAINER)
}

fn open(entries: &[ZipEntry]) -> Result<Archive, String> {
    Archive::open(zip(entries))
}

fn error(entries: &[ZipEntry]) -> String {
    open(entries).err().expect("the archive should be rejected")
}

#[test]
fn reads_entries_and_their_sizes() {
    let text = "x".repeat(5000);
    let archive =
        open(&[ZipEntry::new("mimetype", "application/epub+zip").stored(), container(), ZipEntry::new("OEBPS/a b.xhtml", text.clone())])
            .unwrap();
    assert_eq!(archive.read("OEBPS/a b.xhtml").unwrap().unwrap(), text.as_bytes());
    assert_eq!(archive.read("mimetype").unwrap().unwrap(), b"application/epub+zip");
    assert_eq!(archive.read("missing").unwrap(), None);
    assert_eq!(archive.entry_size("OEBPS/a b.xhtml"), 5000);
    assert_eq!(archive.entry_size("missing"), 0);
    assert_eq!(archive.names().collect::<Vec<_>>(), ["mimetype", "META-INF/container.xml", "OEBPS/a b.xhtml"]);
}

#[test]
fn rejects_what_validate_entries_rejects() {
    let many: Vec<ZipEntry> =
        std::iter::once(container()).chain((0..10_000).map(|i| ZipEntry::new(&format!("f{i}"), "").stored())).collect();
    assert_eq!(error(&many), "This book contains too many files (maximum 10,000).");
    assert_eq!(error(&[container(), ZipEntry::new("a", "x").flags(0x801)]), "This book is encrypted. Open a DRM-free EPUB copy.");
    for name in ["a", "/abs", "x/../y", "x\\y"] {
        let mut entries = vec![container(), ZipEntry::new("a", "x")];
        entries.push(ZipEntry::new(name, "y"));
        assert_eq!(error(&entries), "This EPUB contains invalid archive paths.", "{name}");
    }
    assert_eq!(
        error(&[container(), ZipEntry::new("big", "x").stored().declared(32 * 1024 * 1024 + 1)]),
        "This book is too large to unpack safely (32 MB per file, 256 MB total)."
    );
    let total: Vec<ZipEntry> =
        std::iter::once(container()).chain((0..9).map(|i| ZipEntry::new(&format!("f{i}"), "x").declared(30 * 1024 * 1024))).collect();
    assert_eq!(error(&total), "This book is too large to unpack safely (32 MB per file, 256 MB total).");
    assert_eq!(error(&[ZipEntry::new("a", "x")]), "This file is not a valid EPUB. Its book manifest is missing.");
    // Exactly at the limits is fine.
    let fine: Vec<ZipEntry> =
        std::iter::once(container()).chain((0..7).map(|i| ZipEntry::new(&format!("f{i}"), "x").declared(32 * 1024 * 1024))).collect();
    assert!(open(&fine).is_ok());
}

#[test]
fn never_inflates_past_the_declared_size() {
    let archive = open(&[container(), ZipEntry::new("bomb", vec![0u8; 100_000]).declared(10)]).unwrap();
    assert_eq!(archive.read("bomb"), Err("The EPUB expands beyond its declared size.".into()));
    let stored = open(&[container(), ZipEntry::new("s", vec![1u8; 100]).stored().declared(10)]).unwrap();
    assert_eq!(stored.read("s"), Err("The EPUB expands beyond its declared size.".into()));
    let short = open(&[container(), ZipEntry::new("short", vec![0u8; 1000]).declared(2000)]).unwrap();
    assert_eq!(short.read("short"), Err("Invalid uncompressed size".into()));
    let corrupt = open(&[container(), ZipEntry::new("c", "hello").crc(1)]).unwrap();
    assert_eq!(corrupt.read("c"), Err("Invalid signature".into()));
}

#[test]
fn reports_zip_js_messages_for_broken_files() {
    assert_eq!(Archive::open(b"short".to_vec()).err(), Some("File format is not recognized".into()));
    assert_eq!(Archive::open(vec![b'x'; 100]).err(), Some("End of central directory not found".into()));
    let mut bytes = zip(&[container()]);
    // Break the central directory's signature.
    let at = bytes.windows(4).position(|w| w == [0x50, 0x4b, 0x01, 0x02]).unwrap();
    bytes[at] = 0;
    assert_eq!(Archive::open(bytes).err(), Some("Central directory header not found".into()));
}

#[test]
fn prepended_data_is_skipped() {
    let mut bytes = b"PREFIX".to_vec();
    bytes.extend(zip(&[container(), ZipEntry::new("a", "hello")]));
    let archive = Archive::open(bytes).unwrap();
    assert_eq!(archive.read("a").unwrap().unwrap(), b"hello");
}

fn encryption(algorithm: &str, uri: &str) -> ZipEntry {
    ZipEntry::new(
        "META-INF/encryption.xml",
        format!(
            r#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#">
  <enc:EncryptedData><enc:EncryptionMethod Algorithm="{algorithm}"/><enc:CipherData><enc:CipherReference URI="{uri}"/></enc:CipherData></enc:EncryptedData>
</encryption>"#
        ),
    )
}

fn opf(identifier: &str) -> ZipEntry {
    ZipEntry::new(
        "OEBPS/content.opf",
        format!(
            r#"<package xmlns="http://www.idpf.org/2007/opf" unique-identifier="id" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">{identifier}</dc:identifier><dc:title>T</dc:title></metadata><manifest/><spine/></package>"#
        ),
    )
}

#[test]
fn rejects_unknown_drm() {
    assert_eq!(
        error(&[container(), encryption("http://www.w3.org/2001/04/xmlenc#aes128-cbc", "OEBPS/a.xhtml")]),
        "This book uses unsupported DRM. Open a DRM-free EPUB copy."
    );
    let missing = ZipEntry::new("META-INF/encryption.xml", r#"<encryption xmlns:x="urn:x"><x:EncryptionMethod/></encryption>"#);
    assert_eq!(error(&[container(), missing]), "This book uses unsupported DRM. Open a DRM-free EPUB copy.");
}

fn xor(data: &[u8], key: &[u8], length: usize) -> Vec<u8> {
    data.iter().enumerate().map(|(i, b)| if i < length { b ^ key[i % key.len()] } else { *b }).collect()
}

#[test]
fn removes_idpf_font_obfuscation() {
    let font: Vec<u8> = (0..3000u32).map(|i| (i * 7 % 251) as u8).collect();
    let identifier = " urn:uuid:1234 \n abcd ";
    let key = Sha1::digest(b"urn:uuid:1234abcd").to_vec();
    let archive = open(&[
        container(),
        opf(identifier),
        encryption("http://www.idpf.org/2008/embedding", "OEBPS/font.otf"),
        ZipEntry::new("OEBPS/font.otf", xor(&font, &key, 1040)),
        ZipEntry::new("OEBPS/plain.otf", font.clone()),
    ])
    .unwrap();
    assert_eq!(archive.read("OEBPS/font.otf").unwrap().unwrap(), font);
    assert_ne!(archive.read_raw("OEBPS/font.otf").unwrap().unwrap(), font);
    assert_eq!(archive.read("OEBPS/plain.otf").unwrap().unwrap(), font);
}

#[test]
fn removes_adobe_font_obfuscation() {
    let font: Vec<u8> = (0..2000u32).map(|i| (i % 256) as u8).collect();
    let uuid = "0123abcd-4567-89ab-cdef-0123456789ab";
    let key: Vec<u8> = (0..16).map(|i| u8::from_str_radix(&uuid.replace('-', "")[i * 2..i * 2 + 2], 16).unwrap()).collect();
    let archive = open(&[
        container(),
        opf(&format!("urn:uuid:{uuid}")),
        encryption("http://ns.adobe.com/pdf/enc#RC", "OEBPS/f.ttf"),
        ZipEntry::new("OEBPS/f.ttf", xor(&font, &key, 1024)),
    ])
    .unwrap();
    assert_eq!(archive.read("OEBPS/f.ttf").unwrap().unwrap(), font);
}

#[test]
fn open_file_caps_the_input() {
    let dir = std::path::PathBuf::from(format!("/tmp/epub-archive-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let small = dir.join("small.epub");
    std::fs::write(&small, zip(&[container()])).unwrap();
    assert!(Archive::open_file(&small).is_ok());
    // A sparse file just over the limit.
    let large = dir.join("large.epub");
    std::fs::File::create(&large).unwrap().set_len(INPUT_LIMIT + 1).unwrap();
    assert_eq!(Archive::open_file(&large).err(), Some("The EPUB viewer supports files up to 128 MB.".into()));
    assert_eq!(Archive::open_file(&dir).err(), Some("The EPUB viewer supports files up to 128 MB.".into()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn archives_are_send_and_sync() {
    fn check<T: Send + Sync>() {}
    check::<Archive>();
    check::<epub::package::Package>();
}
