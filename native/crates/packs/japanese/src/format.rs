//! The pack file: a header, a table of named sections, then the sections.
//!
//! ```text
//! magic "NOTOLIBRA-PACK-J" (16 bytes) · format version u32 · section count u32
//! per section: tag [u8; 8] · offset u64 · length u64 · raw length u64 (0: stored raw)
//! sections, each raw or one zstd frame
//! ```
//!
//! Numbers are little-endian. Indexes are stored raw so the mapped file is
//! searched in place; records are stored in zstd-compressed chunks, so a
//! lookup decompresses only the few chunks it needs.

use std::io::{self, Read, Write};

pub const MAGIC: &[u8; 16] = b"NOTOLIBRA-PACK-J";
pub const FORMAT_VERSION: u32 = 1;

pub struct Writer {
    sections: Vec<([u8; 8], Vec<u8>, u64)>,
}

fn tag(name: &str) -> [u8; 8] {
    let mut t = [0u8; 8];
    t[..name.len()].copy_from_slice(name.as_bytes());
    t
}

pub fn compress(bytes: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(bytes, ruzstd::encoding::CompressionLevel::Fastest)
}

pub fn decompress(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut decoder = ruzstd::decoding::StreamingDecoder::new(bytes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let mut out = Vec::new();
    decoder.read_to_end(&mut out)?;
    Ok(out)
}

impl Writer {
    pub fn new() -> Self {
        Writer {
            sections: Vec::new(),
        }
    }

    pub fn raw(&mut self, name: &str, bytes: Vec<u8>) {
        self.sections.push((tag(name), bytes, 0));
    }

    pub fn compressed(&mut self, name: &str, bytes: &[u8]) {
        self.sections
            .push((tag(name), compress(bytes), bytes.len() as u64));
    }

    pub fn write(&self, out: &mut impl Write) -> io::Result<u64> {
        let header = 16 + 8 + self.sections.len() * 32;
        out.write_all(MAGIC)?;
        out.write_all(&FORMAT_VERSION.to_le_bytes())?;
        out.write_all(&(self.sections.len() as u32).to_le_bytes())?;
        let mut offset = header as u64;
        for (t, bytes, raw) in &self.sections {
            out.write_all(t)?;
            out.write_all(&offset.to_le_bytes())?;
            out.write_all(&(bytes.len() as u64).to_le_bytes())?;
            out.write_all(&raw.to_le_bytes())?;
            offset += bytes.len() as u64;
        }
        for (_, bytes, _) in &self.sections {
            out.write_all(bytes)?;
        }
        Ok(offset)
    }
}

impl Default for Writer {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Section {
    pub offset: usize,
    pub len: usize,
    pub raw_len: usize,
}

/// The section table of a mapped pack.
pub fn sections(bytes: &[u8]) -> io::Result<Vec<([u8; 8], Section)>> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    if bytes.len() < 24 || &bytes[..16] != MAGIC {
        return Err(bad("not a Japanese pack file"));
    }
    let version = u32_at(bytes, 16);
    if version != FORMAT_VERSION {
        return Err(bad(&format!(
            "pack format {version}; this build reads format {FORMAT_VERSION}. Rebuild the pack."
        )));
    }
    let count = u32_at(bytes, 20) as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let at = 24 + i * 32;
        if at + 32 > bytes.len() {
            return Err(bad("truncated section table"));
        }
        let mut t = [0u8; 8];
        t.copy_from_slice(&bytes[at..at + 8]);
        let s = Section {
            offset: u64_at(bytes, at + 8) as usize,
            len: u64_at(bytes, at + 16) as usize,
            raw_len: u64_at(bytes, at + 24) as usize,
        };
        if s.offset + s.len > bytes.len() {
            return Err(bad("truncated section"));
        }
        out.push((t, s));
    }
    Ok(out)
}

pub fn find(table: &[([u8; 8], Section)], name: &str) -> io::Result<Section> {
    let t = tag(name);
    table
        .iter()
        .find(|(x, _)| *x == t)
        .map(|(_, s)| *s)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("pack has no {name} section"),
            )
        })
}

pub fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
}

pub fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"))
}

pub fn u32s(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn u64s(values: &[u64]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Records in chunks of `per_chunk`, each chunk a JSON array in one zstd
/// frame: the data blob and the chunks' offsets into it (count + 1).
pub fn chunked<T: serde::Serialize>(records: &[T], per_chunk: usize) -> (Vec<u8>, Vec<u64>) {
    let mut data = Vec::new();
    let mut offsets = vec![0u64];
    for chunk in records.chunks(per_chunk) {
        let json = serde_json::to_vec(chunk).expect("records serialize");
        data.extend(compress(&json));
        offsets.push(data.len() as u64);
    }
    (data, offsets)
}

/// Sorted string keys in two raw sections' worth: the UTF-8 blob and the
/// offsets (count + 1).
pub fn string_table(keys: &[&str]) -> (Vec<u8>, Vec<u32>) {
    let mut blob = Vec::new();
    let mut offsets = vec![0u32];
    for k in keys {
        blob.extend_from_slice(k.as_bytes());
        offsets.push(blob.len() as u32);
    }
    (blob, offsets)
}
