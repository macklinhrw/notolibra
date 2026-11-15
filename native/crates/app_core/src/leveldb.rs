//! Chromium's `localStorage` as the Electron app keeps it: a LevelDB
//! database in `<userData>/Local Storage/leveldb`, read and (while the
//! Electron app is closed) appended to, so both apps share the Files
//! pane's bookmarks and recent files (`explorer:<vault root>`, written by
//! `src/explorer/preferences.tsx`).
//!
//! - **Keys:** `_` + origin (`file://`) + `\0` + the key, which Chromium
//!   prefixes with `\x01` and stores as Latin-1, or `\0` and UTF-16LE when a
//!   character is outside Latin-1. Values carry the same prefix.
//! - **Reading** never takes the database's lock: every `.log` (32 KiB
//!   blocks of CRC-checked records holding write batches) and every table
//!   (`.ldb`/`.sst`: blocks with prefix-compressed keys, Snappy or none)
//!   is scanned for the key, and the entry with the highest sequence number
//!   wins. A record or block that fails its checks (a write in progress) is
//!   skipped.
//! - **Writing** happens only while no process holds `LOCK` (the Electron
//!   app is closed): one write batch appended to the newest log, with a
//!   sequence number past every one in the MANIFEST and logs, framed as
//!   LevelDB's log writer frames it. LevelDB replays the log when the
//!   Electron app next opens the database. Before the first write the
//!   database folder is copied aside (`backup`).

use std::fs::{File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

const BLOCK: usize = 32 * 1024;
const HEADER: usize = 7;
const TABLE_MAGIC: u64 = 0xdb47_7524_8b80_fb57;

/// Chromium's `localStorage` key for `key` in the `file://` origin.
pub fn storage_key(key: &str) -> Vec<u8> {
    let mut out = b"_file://\0".to_vec();
    out.extend(encode_string(key));
    out
}

/// A string as Chromium's DOM storage stores it.
pub fn encode_string(text: &str) -> Vec<u8> {
    if text.chars().all(|c| (c as u32) < 0x100) {
        let mut out = vec![1u8];
        out.extend(text.chars().map(|c| c as u32 as u8));
        out
    } else {
        let mut out = vec![0u8];
        for unit in text.encode_utf16() {
            out.extend(unit.to_le_bytes());
        }
        out
    }
}

pub fn decode_string(bytes: &[u8]) -> Option<String> {
    match bytes.first()? {
        1 => Some(bytes[1..].iter().map(|&b| b as char).collect()),
        0 => {
            let units: Vec<u16> = bytes[1..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16(&units).ok()
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Checksums and varints.

fn crc32c_table() -> &'static [u32; 256] {
    use std::sync::OnceLock;
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [0u32; 256];
        for (i, entry) in table.iter_mut().enumerate() {
            let mut crc = i as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0x82f6_3b78 } else { crc >> 1 };
            }
            *entry = crc;
        }
        table
    })
}

fn crc32c(parts: &[&[u8]]) -> u32 {
    let table = crc32c_table();
    let mut crc = !0u32;
    for part in parts {
        for &b in *part {
            crc = table[((crc ^ b as u32) & 0xff) as usize] ^ (crc >> 8);
        }
    }
    !crc
}

fn mask(crc: u32) -> u32 {
    crc.rotate_right(15).wrapping_add(0xa282_ead8)
}

fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    let mut shift = 0;
    loop {
        let byte = *bytes.get(*at)?;
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn slice<'a>(bytes: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let len = varint(bytes, at)? as usize;
    let out = bytes.get(*at..*at + len)?;
    *at += len;
    Some(out)
}

// ---------------------------------------------------------------------------
// Snappy.

/// Decompresses a raw Snappy block.
pub fn snappy_decompress(input: &[u8]) -> Option<Vec<u8>> {
    let mut at = 0;
    let len = varint(input, &mut at)? as usize;
    if len > 64 * 1024 * 1024 {
        return None;
    }
    let mut out = Vec::with_capacity(len);
    while at < input.len() {
        let tag = input[at];
        at += 1;
        match tag & 3 {
            0 => {
                let mut size = (tag >> 2) as usize;
                if size >= 60 {
                    let extra = size - 59;
                    let bytes = input.get(at..at + extra)?;
                    size = bytes.iter().rev().fold(0usize, |acc, &b| (acc << 8) | b as usize);
                    at += extra;
                }
                let literal = input.get(at..at + size + 1)?;
                out.extend_from_slice(literal);
                at += size + 1;
            }
            kind => {
                let (length, offset) = match kind {
                    1 => {
                        let next = *input.get(at)? as usize;
                        at += 1;
                        (4 + ((tag >> 2) & 7) as usize, (((tag >> 5) as usize) << 8) | next)
                    }
                    2 => {
                        let bytes = input.get(at..at + 2)?;
                        at += 2;
                        (1 + (tag >> 2) as usize, u16::from_le_bytes([bytes[0], bytes[1]]) as usize)
                    }
                    _ => {
                        let bytes = input.get(at..at + 4)?;
                        at += 4;
                        (1 + (tag >> 2) as usize, u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize)
                    }
                };
                if offset == 0 || offset > out.len() {
                    return None;
                }
                let start = out.len() - offset;
                for i in 0..length {
                    let byte = out[start + i];
                    out.push(byte);
                }
            }
        }
    }
    (out.len() == len).then_some(out)
}

// ---------------------------------------------------------------------------
// Logs.

/// The records of a log file, reassembled (bad ones skipped).
fn log_records(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut records = Vec::new();
    let mut pending: Option<Vec<u8>> = None;
    let mut at = 0;
    while at + HEADER <= bytes.len() {
        let left = BLOCK - at % BLOCK;
        if left < HEADER {
            at += left;
            continue;
        }
        let header = &bytes[at..at + HEADER];
        let length = u16::from_le_bytes([header[4], header[5]]) as usize;
        let kind = header[6];
        if kind == 0 && length == 0 {
            // Zero padding (preallocated space): the rest of the block.
            at += left;
            continue;
        }
        let Some(data) = bytes.get(at + HEADER..at + HEADER + length) else { break };
        let expected = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        at += HEADER + length;
        if mask(crc32c(&[&[kind], data])) != expected {
            pending = None;
            continue;
        }
        match kind {
            1 => records.push(data.to_vec()),
            2 => pending = Some(data.to_vec()),
            3 => {
                if let Some(p) = pending.as_mut() {
                    p.extend_from_slice(data);
                }
            }
            4 => {
                if let Some(mut p) = pending.take() {
                    p.extend_from_slice(data);
                    records.push(p);
                }
            }
            _ => pending = None,
        }
    }
    records
}

/// A write batch's entries: (sequence, key, value or `None` for a deletion).
fn batch_entries(batch: &[u8]) -> Vec<(u64, Vec<u8>, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    if batch.len() < 12 {
        return out;
    }
    let sequence = u64::from_le_bytes(batch[..8].try_into().unwrap());
    let count = u32::from_le_bytes(batch[8..12].try_into().unwrap()) as u64;
    let mut at = 12;
    for i in 0..count {
        let Some(&tag) = batch.get(at) else { break };
        at += 1;
        let Some(key) = slice(batch, &mut at) else { break };
        match tag {
            1 => {
                let Some(value) = slice(batch, &mut at) else { break };
                out.push((sequence + i, key.to_vec(), Some(value.to_vec())));
            }
            0 => out.push((sequence + i, key.to_vec(), None)),
            _ => break,
        }
    }
    out
}

/// The last sequence a batch used.
fn batch_last(batch: &[u8]) -> Option<u64> {
    if batch.len() < 12 {
        return None;
    }
    let sequence = u64::from_le_bytes(batch[..8].try_into().ok()?);
    let count = u32::from_le_bytes(batch[8..12].try_into().ok()?) as u64;
    Some(sequence + count.saturating_sub(1))
}

/// Frames `record` as LevelDB's log writer does, after `existing` bytes.
fn frame(record: &[u8], existing: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut offset = existing % BLOCK;
    let mut rest = record;
    let mut first = true;
    loop {
        let left = BLOCK - offset;
        if left < HEADER {
            out.extend(std::iter::repeat_n(0u8, left));
            offset = 0;
            continue;
        }
        let room = left - HEADER;
        let take = rest.len().min(room);
        let last = take == rest.len();
        let kind: u8 = match (first, last) {
            (true, true) => 1,
            (true, false) => 2,
            (false, false) => 3,
            (false, true) => 4,
        };
        let data = &rest[..take];
        out.extend(mask(crc32c(&[&[kind], data])).to_le_bytes());
        out.extend((take as u16).to_le_bytes());
        out.push(kind);
        out.extend_from_slice(data);
        offset = (offset + HEADER + take) % BLOCK;
        rest = &rest[take..];
        first = false;
        if last {
            break;
        }
    }
    out
}

/// A record framed at the start of a new log (a MANIFEST's first edit).
pub fn frame_record(record: &[u8]) -> Vec<u8> {
    frame(record, 0)
}

// ---------------------------------------------------------------------------
// Tables.

fn read_block(file: &[u8], offset: usize, size: usize) -> Option<Vec<u8>> {
    let data = file.get(offset..offset + size)?;
    let kind = *file.get(offset + size)?;
    match kind {
        0 => Some(data.to_vec()),
        1 => snappy_decompress(data),
        _ => None,
    }
}

/// A block's entries (prefix-compressed keys).
fn block_entries(block: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut out = Vec::new();
    if block.len() < 4 {
        return out;
    }
    let restarts = u32::from_le_bytes(block[block.len() - 4..].try_into().unwrap()) as usize;
    let Some(end) = block.len().checked_sub(4 + restarts * 4) else { return out };
    let mut at = 0;
    let mut key: Vec<u8> = Vec::new();
    while at < end {
        let (Some(shared), Some(unshared), Some(length)) = (varint(block, &mut at), varint(block, &mut at), varint(block, &mut at)) else {
            break;
        };
        let (shared, unshared, length) = (shared as usize, unshared as usize, length as usize);
        if shared > key.len() {
            break;
        }
        key.truncate(shared);
        let Some(rest) = block.get(at..at + unshared) else { break };
        key.extend_from_slice(rest);
        at += unshared;
        let Some(value) = block.get(at..at + length) else { break };
        at += length;
        out.push((key.clone(), value.to_vec()));
    }
    out
}

/// A table's entries for `user_key`: (sequence, value or deletion).
fn table_lookup(file: &[u8], user_key: &[u8]) -> Vec<(u64, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    if file.len() < 48 {
        return out;
    }
    let footer = &file[file.len() - 48..];
    if u64::from_le_bytes(footer[40..48].try_into().unwrap()) != TABLE_MAGIC {
        return out;
    }
    let mut at = 0;
    let (Some(_), Some(_), Some(index_offset), Some(index_size)) =
        (varint(footer, &mut at), varint(footer, &mut at), varint(footer, &mut at), varint(footer, &mut at))
    else {
        return out;
    };
    let Some(index) = read_block(file, index_offset as usize, index_size as usize) else { return out };
    for (_, handle) in block_entries(&index) {
        let mut h = 0;
        let (Some(offset), Some(size)) = (varint(&handle, &mut h), varint(&handle, &mut h)) else { continue };
        let Some(block) = read_block(file, offset as usize, size as usize) else { continue };
        for (key, value) in block_entries(&block) {
            if key.len() < 8 || &key[..key.len() - 8] != user_key {
                continue;
            }
            let tag = u64::from_le_bytes(key[key.len() - 8..].try_into().unwrap());
            let (sequence, kind) = (tag >> 8, tag & 0xff);
            out.push((sequence, (kind == 1).then_some(value)));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The database.

fn numbered(dir: &Path, extensions: &[&str]) -> Vec<(u64, PathBuf)> {
    let mut files: Vec<(u64, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let ext = path.extension()?.to_str()?;
            if !extensions.contains(&ext) {
                return None;
            }
            let number = path.file_stem()?.to_str()?.parse().ok()?;
            Some((number, path))
        })
        .collect();
    files.sort();
    files
}

fn read_file(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path).ok()?.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The value of `key` (a `localStorage` key) and its sequence number;
/// `None` when the database or the key is missing. `Some((seq, None))`
/// when the key was removed.
pub fn read(dir: &Path, key: &str) -> Option<(u64, Option<String>)> {
    let user_key = storage_key(key);
    let mut best: Option<(u64, Option<Vec<u8>>)> = None;
    let mut consider = |sequence: u64, value: Option<Vec<u8>>| {
        if best.as_ref().is_none_or(|(s, _)| sequence > *s) {
            best = Some((sequence, value));
        }
    };
    for (_, path) in numbered(dir, &["log"]) {
        let Some(bytes) = read_file(&path) else { continue };
        for record in log_records(&bytes) {
            for (sequence, k, value) in batch_entries(&record) {
                if k == user_key {
                    consider(sequence, value);
                }
            }
        }
    }
    for (_, path) in numbered(dir, &["ldb", "sst"]) {
        let Some(bytes) = read_file(&path) else { continue };
        for (sequence, value) in table_lookup(&bytes, &user_key) {
            consider(sequence, value);
        }
    }
    let (sequence, value) = best?;
    Some((sequence, value.and_then(|v| decode_string(&v))))
}

/// The MANIFEST's last sequence number (VersionEdit tag 4).
fn manifest_sequence(dir: &Path) -> Option<u64> {
    let current = std::fs::read_to_string(dir.join("CURRENT")).ok()?;
    let bytes = read_file(&dir.join(current.trim()))?;
    let mut last = None;
    for record in log_records(&bytes) {
        let mut at = 0;
        while at < record.len() {
            let Some(tag) = varint(&record, &mut at) else { break };
            match tag {
                1 => {
                    if slice(&record, &mut at).is_none() {
                        break;
                    }
                }
                2 | 3 | 9 => {
                    if varint(&record, &mut at).is_none() {
                        break;
                    }
                }
                4 => match varint(&record, &mut at) {
                    Some(sequence) => last = Some(last.map_or(sequence, |l: u64| l.max(sequence))),
                    None => break,
                },
                5 => {
                    // Compact pointer: level, internal key.
                    if varint(&record, &mut at).is_none() || slice(&record, &mut at).is_none() {
                        break;
                    }
                }
                6 => {
                    // Deleted file: level, number.
                    if varint(&record, &mut at).is_none() || varint(&record, &mut at).is_none() {
                        break;
                    }
                }
                7 => {
                    // New file: level, number, size, smallest, largest.
                    let ok = varint(&record, &mut at).is_some()
                        && varint(&record, &mut at).is_some()
                        && varint(&record, &mut at).is_some()
                        && slice(&record, &mut at).is_some()
                        && slice(&record, &mut at).is_some();
                    if !ok {
                        break;
                    }
                }
                _ => break,
            }
        }
    }
    last
}

/// Whether another process holds the database's lock (the Electron app is
/// running). Holds it for `then` when free.
fn with_lock<T>(dir: &Path, then: impl FnOnce() -> T) -> Result<T, String> {
    use std::os::fd::AsRawFd;
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join("LOCK")).map_err(|e| e.to_string())?;
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as _;
    lock.l_whence = libc::SEEK_SET as _;
    // SAFETY: a valid descriptor and lock description.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLK, &lock) } != 0 {
        return Err("the Electron app has its storage open".into());
    }
    let result = then();
    lock.l_type = libc::F_UNLCK as _;
    // SAFETY: as above.
    unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLK, &lock) };
    Ok(result)
}

/// Writes `value` under `key` when no other process has the database
/// open. Returns the sequence number written.
pub fn write(dir: &Path, key: &str, value: &str, backup: Option<&Path>) -> Result<u64, String> {
    if !dir.join("CURRENT").is_file() {
        return Err("no Electron storage".into());
    }
    with_lock(dir, || {
        let logs = numbered(dir, &["log"]);
        let Some((_, log)) = logs.last().cloned() else { return Err("the Electron storage has no log".to_owned()) };
        let mut last = manifest_sequence(dir).ok_or("the Electron storage's MANIFEST can't be read")?;
        for (_, path) in &logs {
            for record in read_file(path).map(|b| log_records(&b)).unwrap_or_default() {
                if let Some(end) = batch_last(&record) {
                    last = last.max(end);
                }
            }
        }
        if let Some(backup) = backup
            && !backup.exists()
        {
            copy_dir(dir, backup).map_err(|e| format!("backup failed: {e}"))?;
        }
        let sequence = last + 1;
        let mut batch = Vec::new();
        batch.extend(sequence.to_le_bytes());
        batch.extend(1u32.to_le_bytes());
        batch.push(1);
        let user_key = storage_key(key);
        put_varint(&mut batch, user_key.len() as u64);
        batch.extend(&user_key);
        let encoded = encode_string(value);
        put_varint(&mut batch, encoded.len() as u64);
        batch.extend(&encoded);
        let existing = std::fs::metadata(&log).map_err(|e| e.to_string())?.len() as usize;
        let framed = frame(&batch, existing);
        let mut file = OpenOptions::new().append(true).open(&log).map_err(|e| e.to_string())?;
        file.write_all(&framed).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        Ok(sequence)
    })?
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("notolibra-leveldb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A MANIFEST with a last sequence, framed as a log.
    fn manifest(dir: &Path, last: u64) {
        let mut edit = Vec::new();
        put_varint(&mut edit, 1);
        put_varint(&mut edit, 26);
        edit.extend(b"leveldb.BytewiseComparator");
        put_varint(&mut edit, 2);
        put_varint(&mut edit, 3);
        put_varint(&mut edit, 3);
        put_varint(&mut edit, 5);
        put_varint(&mut edit, 4);
        put_varint(&mut edit, last);
        std::fs::write(dir.join("MANIFEST-000002"), frame(&edit, 0)).unwrap();
        std::fs::write(dir.join("CURRENT"), "MANIFEST-000002\n").unwrap();
    }

    /// An uncompressed table holding `entries` (internal keys, sorted).
    fn table(entries: &[(&[u8], u64, Option<&[u8]>)]) -> Vec<u8> {
        let block = |items: &[(Vec<u8>, Vec<u8>)]| {
            let mut out = Vec::new();
            for (key, value) in items {
                put_varint(&mut out, 0);
                put_varint(&mut out, key.len() as u64);
                put_varint(&mut out, value.len() as u64);
                out.extend(key);
                out.extend(value);
            }
            out.extend(0u32.to_le_bytes());
            out.extend(1u32.to_le_bytes());
            out
        };
        let items: Vec<(Vec<u8>, Vec<u8>)> = entries
            .iter()
            .map(|(key, sequence, value)| {
                let mut internal = key.to_vec();
                internal.extend(((sequence << 8) | u64::from(value.is_some())).to_le_bytes());
                (internal, value.map(|v| v.to_vec()).unwrap_or_default())
            })
            .collect();
        let mut file = block(&items);
        let data_size = file.len();
        file.extend([0, 0, 0, 0, 0]);
        let mut handle = Vec::new();
        put_varint(&mut handle, 0);
        put_varint(&mut handle, data_size as u64);
        let index = block(&[(items.last().unwrap().0.clone(), handle)]);
        let index_offset = file.len();
        file.extend(&index);
        file.extend([0, 0, 0, 0, 0]);
        let mut footer = Vec::new();
        put_varint(&mut footer, 0);
        put_varint(&mut footer, 0);
        put_varint(&mut footer, index_offset as u64);
        put_varint(&mut footer, index.len() as u64);
        footer.resize(40, 0);
        footer.extend(TABLE_MAGIC.to_le_bytes());
        file.extend(footer);
        file
    }

    #[test]
    fn strings_round_trip_in_both_encodings() {
        for text in ["explorer:/Users/a/Notes", "日本語 vault", ""] {
            assert_eq!(decode_string(&encode_string(text)).as_deref(), Some(text));
        }
        assert_eq!(encode_string("ab")[0], 1);
        assert_eq!(encode_string("ā")[0], 0);
        assert_eq!(&storage_key("k")[..], b"_file://\0\x01k");
    }

    #[test]
    fn frames_records_across_blocks() {
        let record = vec![7u8; 70_000];
        let bytes = frame(&record, 0);
        assert_eq!(log_records(&bytes), vec![record.clone()]);
        // After existing bytes ending near a block's end, padding first.
        let mut existing = vec![0u8; BLOCK - 3];
        existing.extend(frame(b"x", existing.len()));
        assert_eq!(existing.len(), BLOCK + HEADER + 1);
        assert_eq!(log_records(&existing), vec![b"x".to_vec()]);
    }

    #[test]
    fn snappy_literals_and_copies() {
        // "abcabcabcd": a literal "abc", a copy of 6 at offset 3, a literal "d".
        let compressed = [10u8, 2 << 2, b'a', b'b', b'c', (2 << 2) | 1, 3, 0, b'd'];
        assert_eq!(snappy_decompress(&compressed).as_deref(), Some(&b"abcabcabcd"[..]));
        assert_eq!(snappy_decompress(&[5u8, 0, b'a']), None);
    }

    #[test]
    fn reads_tables_and_logs_and_writes_a_batch_the_reader_sees() {
        let dir = scratch("db");
        manifest(&dir, 10);
        let key = storage_key("explorer:/vault");
        let old = encode_string("{\"bookmarks\":[\"old\"]}");
        std::fs::write(dir.join("000005.ldb"), table(&[(&key, 4, Some(&old))])).unwrap();
        std::fs::write(dir.join("000003.log"), []).unwrap();
        assert_eq!(read(&dir, "explorer:/vault"), Some((4, Some("{\"bookmarks\":[\"old\"]}".into()))));
        assert_eq!(read(&dir, "explorer:/other"), None);
        let backup = dir.with_extension("backup");
        let _ = std::fs::remove_dir_all(&backup);
        let sequence = write(&dir, "explorer:/vault", "{\"bookmarks\":[\"new\"]}", Some(&backup)).unwrap();
        assert_eq!(sequence, 11);
        assert!(backup.join("000005.ldb").is_file());
        assert_eq!(read(&dir, "explorer:/vault"), Some((11, Some("{\"bookmarks\":[\"new\"]}".into()))));
        // A second write follows the first in the same log.
        let next = write(&dir, "explorer:/vault", "{\"bookmarks\":[\"ā\"]}", None).unwrap();
        assert_eq!(next, 12);
        assert_eq!(read(&dir, "explorer:/vault").unwrap().1.as_deref(), Some("{\"bookmarks\":[\"ā\"]}"));
        // A torn record at the end is skipped.
        let mut log = OpenOptions::new().append(true).open(dir.join("000003.log")).unwrap();
        log.write_all(&[1, 2, 3, 4, 50, 0, 1, 9]).unwrap();
        assert_eq!(read(&dir, "explorer:/vault").unwrap().0, 12);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&backup);
    }

    #[test]
    fn refuses_to_write_while_locked() {
        let dir = scratch("locked");
        manifest(&dir, 1);
        std::fs::write(dir.join("000003.log"), []).unwrap();
        // fcntl locks belong to a process, so another one holds it, as the
        // Electron app would (Python's `lockf` is `fcntl(F_SETLK)`).
        let lock = dir.join("LOCK");
        std::fs::write(&lock, []).unwrap();
        let mut child = std::process::Command::new("/usr/bin/python3")
            .arg("-c")
            .arg("import fcntl, sys, time; f = open(sys.argv[1], 'r+'); fcntl.lockf(f, fcntl.LOCK_EX | fcntl.LOCK_NB); print('locked', flush=True); time.sleep(10)")
            .arg(&lock)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = [0u8; 7];
        child.stdout.as_mut().unwrap().read_exact(&mut line).unwrap();
        assert_eq!(&line, b"locked\n");
        let locked = write(&dir, "k", "v", None);
        let _ = child.kill();
        let _ = child.wait();
        assert!(locked.is_err(), "{locked:?}");
        assert_eq!(write(&dir, "k", "v", None), Ok(2));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
