//! The bounded EPUB archive: `src/epub/archive-limits.ts` (`validateEntries`),
//! the archive half of `src/epub/archive.ts` (bounded entry reads, the DRM
//! check) and foliate-js's font deobfuscation (`deobfuscate`,
//! `deobfuscators`, `Encryption` in `vendor/epub.js`).
//!
//! The deobfuscation is ported from foliate-js, revision
//! 78914aef4466eb960965702401634c2cb348e9b1 (MIT, Copyright (c) 2022 John
//! Factotum; src/epub/vendor/LICENSE).
//!
//! The ZIP directory is read here rather than by a ZIP crate, so the checks
//! and messages are exactly the TypeScript's and zip.js's ("End of central
//! directory not found", "Central directory header not found", …).
//! Differences from zip.js: Deflate64 entries report "Compression method not
//! supported", and undecodable deflate data reports "The compressed data was
//! not valid." (Chromium's DecompressionStream words its own error).
//!
//! In the TypeScript, `onprogress` threw "The EPUB expands beyond its
//! declared size." but zip.js swallows errors thrown by progress callbacks,
//! so its own "Invalid uncompressed size" was what surfaced. Here inflation
//! stops at the declared size (and the 32 MB entry limit) with the
//! TypeScript's message; data that ends short of the declared size reports
//! zip.js's "Invalid uncompressed size", and a CRC mismatch its "Invalid
//! signature" (`checkSignature: true`).

use crate::package::{self, NS_ENC};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

/// The largest EPUB file the reader opens (`readEpub`).
pub const INPUT_LIMIT: u64 = 128 * 1024 * 1024;
/// `entryLimit`.
pub const ENTRY_LIMIT: u64 = 32 * 1024 * 1024;
/// `bookLimit`: the declared expanded total.
pub const BOOK_LIMIT: u64 = 256 * 1024 * 1024;
/// The most entries an archive may list.
pub const ENTRY_COUNT_LIMIT: usize = 10_000;

/// `readEpub`'s message for files over [`INPUT_LIMIT`] (electron/vault-epub.ts).
pub const INPUT_LIMIT_MESSAGE: &str = "The EPUB viewer supports files up to 128 MB.";
const EXPANDS: &str = "The EPUB expands beyond its declared size.";
const OVERSIZED: &str = "This EPUB contains an oversized file.";
const DRM: &str = "This book uses unsupported DRM. Open a DRM-free EPUB copy.";
const UNRECOGNIZED: &str = "File format is not recognized";

const IDPF: &str = "http://www.idpf.org/2008/embedding";
const ADOBE: &str = "http://ns.adobe.com/pdf/enc#RC";

/// What `validateEntries` reads of an entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryInfo {
    pub filename: String,
    pub uncompressed_size: u64,
    pub encrypted: bool,
}

/// `validateEntries(entries)`.
pub fn validate_entries(entries: &[EntryInfo]) -> Result<(), String> {
    if entries.len() > ENTRY_COUNT_LIMIT {
        return Err("This book contains too many files (maximum 10,000).".into());
    }
    let mut names = std::collections::HashSet::new();
    let mut total: u64 = 0;
    for entry in entries {
        if entry.encrypted {
            return Err("This book is encrypted. Open a DRM-free EPUB copy.".into());
        }
        let name = entry.filename.as_str();
        if names.contains(name) || name.starts_with('/') || name.split('/').any(|part| part == "..") || name.contains('\\') {
            return Err("This EPUB contains invalid archive paths.".into());
        }
        names.insert(name);
        total = total.saturating_add(entry.uncompressed_size);
        // `Number.isSafeInteger`: at most 2^53 - 1.
        if entry.uncompressed_size > (1 << 53) - 1 || entry.uncompressed_size > ENTRY_LIMIT || total > BOOK_LIMIT {
            return Err("This book is too large to unpack safely (32 MB per file, 256 MB total).".into());
        }
    }
    if !names.contains("META-INF/container.xml") {
        return Err("This file is not a valid EPUB. Its book manifest is missing.".into());
    }
    Ok(())
}

/// A central directory entry.
#[derive(Clone, Debug)]
struct Entry {
    info: EntryInfo,
    method: u16,
    crc32: u32,
    compressed_size: u64,
    offset: u64,
}

/// A font obfuscation algorithm (`deobfuscators`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Algorithm {
    Idpf,
    Adobe,
}

/// The obfuscation keys, from the package document.
#[derive(Clone, Debug, Default)]
struct Keys {
    idpf: Vec<u8>,
    adobe: Vec<u8>,
}

/// An opened EPUB archive. Reads are `&self` and the archive is `Send + Sync`.
#[derive(Debug)]
pub struct Archive {
    bytes: Vec<u8>,
    entries: Vec<Entry>,
    index: HashMap<String, usize>,
    /// Obfuscated resources by URI (`Encryption`'s `#uris`).
    obfuscated: HashMap<String, Algorithm>,
    keys: OnceLock<Keys>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

const EOCD: u32 = 0x0605_4b50;
const ZIP64_LOCATOR: u32 = 0x0706_4b50;
const ZIP64_EOCD: u32 = 0x0606_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const LOCAL: u32 = 0x0403_4b50;
const SPLIT: u32 = 0x0807_4b50;

/// zip.js's CP437 table, used for names without the UTF-8 flag.
const CP437: &str = "\0☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼ !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~⌂ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{A0}";

fn cp437(bytes: &[u8]) -> String {
    let table: Vec<char> = CP437.chars().collect();
    bytes.iter().map(|b| table.get(*b as usize).copied().unwrap_or('\u{FFFD}')).collect()
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(bytes);
    crc.sum()
}

/// The end of central directory record's offset, searching the last 22
/// bytes, then the last 22 + 1048560 as zip.js does.
fn find_eocd(bytes: &[u8]) -> Option<usize> {
    let signature = EOCD.to_le_bytes();
    for window in [22usize, 22 + 1_048_560] {
        let start = bytes.len().saturating_sub(window);
        if let Some(at) = (start..=bytes.len().saturating_sub(22)).rev().find(|&at| bytes[at..at + 4] == signature) {
            return Some(at);
        }
    }
    None
}

/// The central directory: its entries and offset, as `getEntriesGenerator`.
fn read_directory(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    if bytes.len() < 22 {
        return Err(UNRECOGNIZED.into());
    }
    let Some(eocd) = find_eocd(bytes) else {
        return Err(if u32_at(bytes, 0) == Some(SPLIT) { "Split zip file".into() } else { "End of central directory not found".into() });
    };
    let field16 = |at: usize| u16_at(bytes, eocd + at).unwrap_or(0) as u64;
    let field32 = |at: usize| u32_at(bytes, eocd + at).unwrap_or(0) as u64;
    let mut size = field32(12);
    let mut offset = field32(16);
    let mut count = field16(8);
    let mut shift: i128 = 0;
    if offset == 0xFFFF_FFFF || size == 0xFFFF_FFFF || count == 0xFFFF || field16(6) == 0xFFFF {
        let locator = eocd.checked_sub(20).ok_or("End of Zip64 central directory locator not found")?;
        if u32_at(bytes, locator) == Some(ZIP64_LOCATOR) {
            let mut record = u64_at(bytes, locator + 8).unwrap_or(u64::MAX) as usize;
            if u32_at(bytes, record) != Some(ZIP64_EOCD) {
                let expected = locator.checked_sub(56).ok_or("End of Zip64 central directory locator not found")?;
                if record != expected {
                    if expected > record {
                        shift = (expected - record) as i128;
                    }
                    record = expected;
                }
            }
            if u32_at(bytes, record) != Some(ZIP64_EOCD) {
                return Err("End of Zip64 central directory locator not found".into());
            }
            if count == 0xFFFF {
                count = u64_at(bytes, record + 32).unwrap_or(0);
            }
            if size == 0xFFFF_FFFF {
                size = u64_at(bytes, record + 40).unwrap_or(0);
            }
            offset = (record as u64).saturating_sub(size);
        }
    }
    let total = bytes.len() as u64;
    if offset >= total {
        offset = total.saturating_sub(size).saturating_sub(22);
    }
    // Prepended data: the directory sits just before the end record.
    if u32_at(bytes, offset as usize) != Some(CENTRAL) {
        let expected = (eocd as u64).saturating_sub(size);
        if offset != expected {
            if expected > offset {
                shift += (expected - offset) as i128;
            }
            offset = expected;
        }
    }
    if offset >= total {
        return Err(UNRECOGNIZED.into());
    }
    let mut at = offset as usize;
    let mut entries = Vec::new();
    for _ in 0..count {
        if u32_at(bytes, at) != Some(CENTRAL) {
            return Err("Central directory header not found".into());
        }
        let flag = u16_at(bytes, at + 8).unwrap_or(0);
        let method = u16_at(bytes, at + 10).unwrap_or(0);
        let crc32 = u32_at(bytes, at + 16).unwrap_or(0);
        let mut compressed_size = u32_at(bytes, at + 20).unwrap_or(0) as u64;
        let mut uncompressed_size = u32_at(bytes, at + 24).unwrap_or(0) as u64;
        let name_length = u16_at(bytes, at + 28).unwrap_or(0) as usize;
        let extra_length = u16_at(bytes, at + 30).unwrap_or(0) as usize;
        let comment_length = u16_at(bytes, at + 32).unwrap_or(0) as usize;
        let mut local = u32_at(bytes, at + 42).unwrap_or(0) as u64;
        let raw_name = bytes.get(at + 46..at + 46 + name_length).ok_or("Central directory header not found")?;
        let extra = bytes.get(at + 46 + name_length..at + 46 + name_length + extra_length).unwrap_or(&[]);
        let utf8 = flag & 0x800 != 0;
        let mut filename = if utf8 { String::from_utf8_lossy(raw_name).into_owned() } else { cp437(raw_name) };
        for (id, data) in extra_fields(extra) {
            match id {
                // ZIP64: the maxed fields, in order.
                0x0001 => {
                    let mut cursor = 0;
                    for field in [&mut uncompressed_size, &mut compressed_size, &mut local] {
                        if *field == 0xFFFF_FFFF {
                            *field = u64_at(data, cursor).ok_or("Zip64 extra field not found")?;
                            cursor += 8;
                        }
                    }
                }
                // Info-ZIP Unicode path, when its CRC matches the name.
                0x7075 if !utf8 && data.len() >= 5 && u32_at(data, 1) == Some(crc32_of(raw_name)) => {
                    filename = String::from_utf8_lossy(&data[5..]).into_owned();
                }
                _ => {}
            }
        }
        let offset = (local as i128 + shift).max(0) as u64;
        entries.push(Entry {
            info: EntryInfo { filename, uncompressed_size, encrypted: flag & 1 != 0 },
            method,
            crc32,
            compressed_size,
            offset,
        });
        at += 46 + name_length + extra_length + comment_length;
    }
    Ok(entries)
}

fn crc32_of(bytes: &[u8]) -> u32 {
    crc32(bytes)
}

/// An extra field block's `(id, data)` records.
fn extra_fields(extra: &[u8]) -> Vec<(u16, &[u8])> {
    let mut fields = Vec::new();
    let mut at = 0;
    while let (Some(id), Some(length)) = (u16_at(extra, at), u16_at(extra, at + 2)) {
        let Some(data) = extra.get(at + 4..at + 4 + length as usize) else { break };
        fields.push((id, data));
        at += 4 + length as usize;
    }
    fields
}

/// `archive.ts`'s DRM check: every `EncryptionMethod` (any namespace) must
/// be a font obfuscation algorithm. Unparseable XML passes here and fails
/// in [`package::Package::parse`].
fn check_encryption(text: &str) -> Result<HashMap<String, Algorithm>, String> {
    let Ok(doc) = package::parse_xml(text, "META-INF/encryption.xml") else { return Ok(HashMap::new()) };
    let named = |node: &roxmltree::Node, name: &str, ns: Option<&str>| {
        node.is_element() && node.tag_name().name() == name && (ns.is_none() || node.tag_name().namespace() == ns)
    };
    for method in doc.descendants().filter(|node| named(node, "EncryptionMethod", None)) {
        if !matches!(method.attribute("Algorithm").unwrap_or(""), IDPF | ADOBE) {
            return Err(DRM.into());
        }
    }
    // `Encryption.init`: the ENC namespace's `EncryptedData`, its first
    // method and cipher reference.
    let mut obfuscated = HashMap::new();
    for data in doc.descendants().filter(|node| named(node, "EncryptedData", Some(NS_ENC))) {
        let algorithm =
            data.descendants().find(|node| named(node, "EncryptionMethod", Some(NS_ENC))).and_then(|node| node.attribute("Algorithm"));
        let uri = data.descendants().find(|node| named(node, "CipherReference", Some(NS_ENC))).and_then(|node| node.attribute("URI"));
        let algorithm = match algorithm {
            Some(IDPF) => Algorithm::Idpf,
            Some(ADOBE) => Algorithm::Adobe,
            _ => continue,
        };
        if let Some(uri) = uri {
            obfuscated.insert(uri.to_owned(), algorithm);
        }
    }
    Ok(obfuscated)
}

/// `parseInt(pair, 16)` stored in a `Uint8Array`: leading hex digits, NaN
/// as 0, modulo 256.
fn hex_pair(units: &[u16]) -> u8 {
    let text = String::from_utf16_lossy(units);
    let text = crate::js::trim_start(&text);
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let value: i64 = digits.chars().map_while(|c| c.to_digit(16)).fold(0, |n, d| n * 16 + d as i64);
    (if negative { -value } else { value }).rem_euclid(256) as u8
}

impl Archive {
    /// Opens and validates an archive (`openArchive` up to `book.init()`):
    /// the entry limits, then the DRM check. The caller enforces
    /// [`INPUT_LIMIT`] on `bytes`.
    pub fn open(bytes: Vec<u8>) -> Result<Archive, String> {
        let entries = read_directory(&bytes)?;
        let infos: Vec<EntryInfo> = entries.iter().map(|entry| entry.info.clone()).collect();
        validate_entries(&infos)?;
        let index = entries.iter().enumerate().map(|(i, entry)| (entry.info.filename.clone(), i)).collect();
        let mut archive = Archive { bytes, entries, index, obfuscated: HashMap::new(), keys: OnceLock::new() };
        if let Some(encryption) = archive.read_raw("META-INF/encryption.xml")? {
            archive.obfuscated = check_encryption(&String::from_utf8_lossy(&encryption))?;
        }
        Ok(archive)
    }

    /// Reads and opens an EPUB file of at most [`INPUT_LIMIT`] bytes.
    pub fn open_file(path: &Path) -> Result<Archive, String> {
        let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
        let meta = file.metadata().map_err(|error| error.to_string())?;
        if !meta.is_file() || meta.len() > INPUT_LIMIT {
            return Err(INPUT_LIMIT_MESSAGE.into());
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(INPUT_LIMIT).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
        Archive::open(bytes)
    }

    /// Every entry's name, in directory order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|entry| entry.info.filename.as_str())
    }

    /// `getSize`: an entry's declared uncompressed size; 0 when missing.
    pub fn entry_size(&self, name: &str) -> u64 {
        self.index.get(name).map_or(0, |&i| self.entries[i].info.uncompressed_size)
    }

    /// `loadBlob(name)` through foliate's loader: the entry's bytes with
    /// font obfuscation removed; `Ok(None)` when missing.
    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(mut bytes) = self.read_raw(name)? else { return Ok(None) };
        if let Some(algorithm) = self.obfuscated.get(name) {
            let keys = self.keys.get_or_init(|| self.keys_from_package());
            let (key, length) = match algorithm {
                Algorithm::Idpf => (&keys.idpf, 1040),
                Algorithm::Adobe => (&keys.adobe, 1024),
            };
            deobfuscate(key, length, &mut bytes);
        }
        Ok(Some(bytes))
    }

    /// The entry's bytes as stored (`loadBlob` in `archive.ts`), inflated
    /// within its declared size.
    pub fn read_raw(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(&i) = self.index.get(name) else { return Ok(None) };
        self.inflate(&self.entries[i]).map(Some)
    }

    fn inflate(&self, entry: &Entry) -> Result<Vec<u8>, String> {
        if !matches!(entry.method, 0 | 8) {
            return Err("Compression method not supported".into());
        }
        let local = entry.offset as usize;
        if u32_at(&self.bytes, local) != Some(LOCAL) {
            return Err("Local file header not found".into());
        }
        if entry.info.encrypted {
            return Err("File contains encrypted entry".into());
        }
        let name_length = u16_at(&self.bytes, local + 26).unwrap_or(0) as usize;
        let extra_length = u16_at(&self.bytes, local + 28).unwrap_or(0) as usize;
        let start = local + 30 + name_length + extra_length;
        let end = start.saturating_add(entry.compressed_size as usize).min(self.bytes.len());
        let data = self.bytes.get(start..end).unwrap_or(&[]);
        let declared = entry.info.uncompressed_size;
        let bound = declared.min(ENTRY_LIMIT);
        let mut output = Vec::with_capacity(bound as usize);
        if entry.method == 0 {
            if data.len() as u64 > bound {
                return Err(EXPANDS.into());
            }
            output.extend_from_slice(data);
        } else {
            let decoder = flate2::read::DeflateDecoder::new(data);
            decoder.take(bound + 1).read_to_end(&mut output).map_err(|_| "The compressed data was not valid.".to_owned())?;
            if output.len() as u64 > bound {
                return Err(EXPANDS.into());
            }
        }
        if output.len() as u64 > ENTRY_LIMIT {
            return Err(OVERSIZED.into());
        }
        if output.len() as u64 != declared {
            return Err("Invalid uncompressed size".into());
        }
        if crc32(&output) != entry.crc32 {
            return Err("Invalid signature".into());
        }
        Ok(output)
    }

    /// The keys `deobfuscators` derive from the package document; zeros
    /// where it can't be read (the book then fails to open anyway).
    fn keys_from_package(&self) -> Keys {
        let text = |name: &str| self.read_raw(name).ok().flatten().map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        let opf = text("META-INF/container.xml").and_then(|container| {
            let doc = package::parse_xml(&container, "META-INF/container.xml").ok()?;
            text(&package::opf_path(&doc).ok()??)
        });
        let Some(opf) = opf else { return Keys::default() };
        let Ok(doc) = package::parse_xml(&opf, "") else { return Keys::default() };
        let identifier: String = package::identifier(&doc).chars().filter(|c| !matches!(c, ' ' | '\t' | '\r' | '\n')).collect();
        let idpf = Sha1::digest(identifier.as_bytes()).to_vec();
        let uuid: Vec<u16> = package::uuid(&doc).replace('-', "").encode_utf16().collect();
        let adobe = (0..16).map(|i| hex_pair(uuid.get(i * 2..(i * 2 + 2).min(uuid.len())).unwrap_or(&[]))).collect();
        Keys { idpf, adobe }
    }
}

/// `deobfuscate(key, length, blob)`: XORs the first `length` bytes.
fn deobfuscate(key: &[u8], length: usize, bytes: &mut [u8]) {
    if key.is_empty() {
        return;
    }
    for (i, byte) in bytes.iter_mut().take(length).enumerate() {
        *byte ^= key[i % key.len()];
    }
}
