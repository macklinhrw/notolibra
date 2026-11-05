//! Reading a pack file: opened by mapping it (nothing is read until asked),
//! records found through its raw indexes and decompressed a chunk at a time.

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use memmap2::Mmap;
use serde::de::DeserializeOwned;

use crate::builder::{CHARACTERS_PER_CHUNK, ENTRIES_PER_CHUNK, PoolExample};
use crate::format::{self, Section, u32_at, u64_at};
use crate::kana::{fold, looks_like_romaji, romaji_to_kana};
use crate::meta::Meta;
use crate::model::{Character, Entry, Example};

/// Results `lookup` returns at most.
pub const MAX_RESULTS: usize = 50;

/// Where the app keeps the Japanese pack: `<support>/packs/japanese/japanese.pack`,
/// the support folder being `NOTOLIBRA_SUPPORT_DIR` when set, else
/// `~/Library/Application Support/Notolibra Native Prototype` (as the app's
/// `main.rs` resolves it).
pub fn default_path() -> PathBuf {
    support_dir().join("packs/japanese/japanese.pack")
}

pub fn support_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTOLIBRA_SUPPORT_DIR") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join("Library/Application Support/Notolibra Native Prototype")
}

struct Chunks {
    offsets: Section,
    data: Section,
}

pub struct Pack {
    map: Mmap,
    meta: Meta,
    ids: Section,
    keys: Section,
    key_offsets: Section,
    posting_offsets: Section,
    postings: Section,
    entries: Chunks,
    cps: Section,
    characters: Chunks,
    examples: Chunks,
    entry_cache: Mutex<HashMap<usize, Arc<Vec<Entry>>>>,
    character_cache: Mutex<HashMap<usize, Arc<Vec<Character>>>>,
    pool: OnceLock<Vec<PoolExample>>,
}

const CACHE_CHUNKS: usize = 512;

impl Pack {
    pub fn open(path: &Path) -> io::Result<Pack> {
        let file = File::open(path)?;
        // SAFETY: the pack is written to a temporary file and renamed into
        // place, never changed in place, so the mapping stays valid.
        let map = unsafe { Mmap::map(&file)? };
        let table = format::sections(&map)?;
        let s = |name: &str| format::find(&table, name);
        let meta_section = s("meta")?;
        let meta: Meta = serde_json::from_slice(
            &map[meta_section.offset..meta_section.offset + meta_section.len],
        )
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        Ok(Pack {
            meta,
            ids: s("wids")?,
            keys: s("wkeys")?,
            key_offsets: s("wkoff")?,
            posting_offsets: s("wpoff")?,
            postings: s("wpost")?,
            entries: Chunks {
                offsets: s("wchunks")?,
                data: s("wdata")?,
            },
            cps: s("ccps")?,
            characters: Chunks {
                offsets: s("cchunks")?,
                data: s("cdata")?,
            },
            examples: Chunks {
                offsets: s("xchunks")?,
                data: s("xdata")?,
            },
            map,
            entry_cache: Mutex::new(HashMap::new()),
            character_cache: Mutex::new(HashMap::new()),
            pool: OnceLock::new(),
        })
    }

    /// Opens the pack at `default_path()`.
    pub fn open_default() -> io::Result<Pack> {
        Pack::open(&default_path())
    }

    /// Its sources, versions, hashes, licences and counts.
    pub fn meta(&self) -> &Meta {
        &self.meta
    }

    pub fn entry_count(&self) -> usize {
        self.ids.len / 4
    }

    fn u32_in(&self, s: Section, i: usize) -> u32 {
        u32_at(&self.map, s.offset + i * 4)
    }

    fn key(&self, i: usize) -> &[u8] {
        let a = self.u32_in(self.key_offsets, i) as usize;
        let b = self.u32_in(self.key_offsets, i + 1) as usize;
        &self.map[self.keys.offset + a..self.keys.offset + b]
    }

    fn key_count(&self) -> usize {
        self.key_offsets.len / 4 - 1
    }

    fn postings_of(&self, key_index: usize) -> Vec<u32> {
        let a = self.u32_in(self.posting_offsets, key_index) as usize;
        let b = self.u32_in(self.posting_offsets, key_index + 1) as usize;
        (a..b).map(|i| self.u32_in(self.postings, i)).collect()
    }

    /// Entry ordinals whose folded form is exactly `key` (already folded).
    pub(crate) fn ordinals_for_key(&self, key: &str) -> Vec<u32> {
        let (mut lo, mut hi) = (0usize, self.key_count());
        let k = key.as_bytes();
        while lo < hi {
            let mid = (lo + hi) / 2;
            match self.key(mid).cmp(k) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return self.postings_of(mid),
            }
        }
        Vec::new()
    }

    fn chunk<T: DeserializeOwned>(
        &self,
        chunks: &Chunks,
        n: usize,
        cache: &Mutex<HashMap<usize, Arc<Vec<T>>>>,
    ) -> io::Result<Arc<Vec<T>>> {
        if let Some(hit) = cache.lock().expect("cache").get(&n) {
            return Ok(hit.clone());
        }
        let records = Arc::new(self.read_chunk::<T>(chunks, n)?);
        let mut cache = cache.lock().expect("cache");
        if cache.len() >= CACHE_CHUNKS {
            cache.clear();
        }
        cache.insert(n, records.clone());
        Ok(records)
    }

    fn read_chunk<T: DeserializeOwned>(&self, chunks: &Chunks, n: usize) -> io::Result<Vec<T>> {
        let a = u64_at(&self.map, chunks.offsets.offset + n * 8) as usize;
        let b = u64_at(&self.map, chunks.offsets.offset + (n + 1) * 8) as usize;
        let raw = format::decompress(&self.map[chunks.data.offset + a..chunks.data.offset + b])?;
        serde_json::from_slice(&raw)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }

    /// The entry at an ordinal, with its examples.
    pub(crate) fn entry_at(&self, ordinal: u32) -> Option<Entry> {
        let i = ordinal as usize;
        let chunk = self
            .chunk(&self.entries, i / ENTRIES_PER_CHUNK, &self.entry_cache)
            .ok()?;
        chunk.get(i % ENTRIES_PER_CHUNK).cloned()
    }

    fn ordinal_of(&self, id: &str) -> Option<u32> {
        let id: u32 = id.trim_start_matches("jmdict-").parse().ok()?;
        let (mut lo, mut hi) = (0usize, self.entry_count());
        while lo < hi {
            let mid = (lo + hi) / 2;
            match self.u32_in(self.ids, mid).cmp(&id) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(mid as u32),
            }
        }
        None
    }

    /// The entry with a JMdict id ("1358280", or a card's "jmdict-1358280"),
    /// with every sense's examples.
    pub fn entry(&self, id: &str) -> Option<Entry> {
        self.entry_at(self.ordinal_of(id)?)
    }

    /// Entries for a word: by a kanji form, a kana reading (hiragana or
    /// katakana) or romaji ("taberu"), exact forms only. The best match first:
    /// the query's own form before a reading match, common words, then by
    /// frequency. Senses come without examples (see `examples`).
    pub fn lookup(&self, query: &str) -> Vec<Entry> {
        let q = query.trim();
        if q.is_empty() {
            return Vec::new();
        }
        let mut keys = vec![fold(q)];
        if looks_like_romaji(q) {
            keys.push(fold(&romaji_to_kana(&q.replace(' ', ""))));
        }
        let mut ordinals: Vec<u32> = keys.iter().flat_map(|k| self.ordinals_for_key(k)).collect();
        ordinals.sort_unstable();
        ordinals.dedup();
        let folded = fold(q);
        let mut entries: Vec<(u8, Entry)> = ordinals
            .into_iter()
            .filter_map(|o| self.entry_at(o))
            .map(|mut e| {
                for s in &mut e.sense {
                    s.examples.clear();
                }
                let rank =
                    if e.kanji.iter().any(|k| k.text == q) || e.kana.iter().any(|k| k.text == q) {
                        0
                    } else if e.kanji.iter().any(|k| fold(&k.text) == folded) {
                        1
                    } else {
                        2
                    };
                (rank, e)
            })
            .collect();
        entries.sort_by(|(ra, a), (rb, b)| {
            (
                ra,
                !a.is_common(),
                a.frequency_rank.unwrap_or(u32::MAX),
                a.id.parse::<u64>().unwrap_or(0),
            )
                .cmp(&(
                    rb,
                    !b.is_common(),
                    b.frequency_rank.unwrap_or(u32::MAX),
                    b.id.parse::<u64>().unwrap_or(0),
                ))
        });
        entries.truncate(MAX_RESULTS);
        entries.into_iter().map(|(_, e)| e).collect()
    }

    /// Entries whose folded form starts with `prefix` (for completion), at most `limit`.
    pub fn search_prefix(&self, prefix: &str, limit: usize) -> Vec<Entry> {
        let p = fold(prefix.trim());
        if p.is_empty() {
            return Vec::new();
        }
        let (mut lo, mut hi) = (0usize, self.key_count());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.key(mid) < p.as_bytes() {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        let mut ordinals = Vec::new();
        let mut i = lo;
        while i < self.key_count()
            && self.key(i).starts_with(p.as_bytes())
            && ordinals.len() < limit * 4
        {
            ordinals.extend(self.postings_of(i));
            i += 1;
        }
        ordinals.sort_unstable();
        ordinals.dedup();
        let mut entries: Vec<Entry> = ordinals
            .into_iter()
            .filter_map(|o| self.entry_at(o))
            .collect();
        entries.sort_by_key(|e| (!e.is_common(), e.frequency_rank.unwrap_or(u32::MAX)));
        entries.truncate(limit);
        for e in &mut entries {
            for s in &mut e.sense {
                s.examples.clear();
            }
        }
        entries
    }

    /// A character: a kanji's KANJIDIC2 data, KRADFILE components and
    /// animCJK strokes; a kana's strokes.
    pub fn kanji(&self, ch: char) -> Option<Character> {
        let cp = ch as u32;
        let n = self.cps.len / 4;
        let (mut lo, mut hi) = (0usize, n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            match self.u32_in(self.cps, mid).cmp(&cp) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => {
                    let chunk = self
                        .chunk(
                            &self.characters,
                            mid / CHARACTERS_PER_CHUNK,
                            &self.character_cache,
                        )
                        .ok()?;
                    return chunk.get(mid % CHARACTERS_PER_CHUNK).cloned();
                }
            }
        }
        None
    }

    fn pool(&self) -> &[PoolExample] {
        self.pool.get_or_init(|| {
            let n = self.examples.offsets.len / 8 - 1;
            (0..n)
                .flat_map(|i| {
                    self.read_chunk::<PoolExample>(&self.examples, i)
                        .unwrap_or_default()
                })
                .collect()
        })
    }

    /// Example sentences for one sense of an entry (sense from 0): JMdict's
    /// examples of that sense; when it has none, sentences that contain the
    /// word (Tatoeba's, by the entry's forms), at most 5, marked
    /// `tatoeba-word` since their sense isn't known.
    pub fn examples(&self, id: &str, sense: usize) -> Vec<Example> {
        let Some(entry) = self.entry(id) else {
            return Vec::new();
        };
        let Some(s) = entry.sense.get(sense) else {
            return Vec::new();
        };
        let linked: Vec<Example> = s
            .examples
            .iter()
            .filter_map(|e| {
                let ja = e.sentences.iter().find(|x| x.lang == "jpn")?.text.clone();
                let en = e
                    .sentences
                    .iter()
                    .find(|x| x.lang == "eng")
                    .map(|x| x.text.clone())
                    .unwrap_or_default();
                Some(Example {
                    japanese: ja,
                    english: en,
                    form: e.text.clone(),
                    source: "jmdict".into(),
                    source_id: e.source.value.clone(),
                })
            })
            .collect();
        if !linked.is_empty() {
            return linked;
        }
        // Forms that apply to this sense, kanji first; kana only when long
        // enough not to match inside other words.
        let applies = |list: &[String], text: &str| {
            list.is_empty() || list.iter().any(|a| a == "*" || a == text)
        };
        let mut forms: Vec<&str> = entry
            .kanji
            .iter()
            .filter(|k| applies(&s.applies_to_kanji, &k.text))
            .map(|k| k.text.as_str())
            .collect();
        let uk = s.misc.iter().any(|m| m == "uk");
        if forms.is_empty() || uk {
            forms.extend(
                entry
                    .kana
                    .iter()
                    .filter(|k| applies(&s.applies_to_kana, &k.text) && k.text.chars().count() >= 3)
                    .map(|k| k.text.as_str()),
            );
        }
        // Verbs and い-adjectives inflect: their stem, while it keeps a kanji
        // (食べる → 食べ), finds 食べました too.
        let inflects = s
            .part_of_speech
            .iter()
            .any(|p| (p.starts_with('v') && p != "vs") || p == "adj-i");
        let stems: Vec<String> = if inflects {
            forms
                .iter()
                .filter_map(|f| {
                    let mut chars: Vec<char> = f.chars().collect();
                    chars.pop();
                    let stem: String = chars.into_iter().collect();
                    crate::kana::has_kanji(&stem).then_some(stem)
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut forms: Vec<String> = forms.into_iter().map(String::from).collect();
        forms.extend(stems);
        let mut out = Vec::new();
        for (ja, en, sid) in self.pool() {
            if let Some(f) = forms.iter().find(|f| ja.contains(f.as_str())) {
                out.push(Example {
                    japanese: ja.clone(),
                    english: en.clone(),
                    form: f.to_string(),
                    source: "tatoeba-word".into(),
                    source_id: sid.clone(),
                });
                if out.len() >= 5 {
                    break;
                }
            }
        }
        out
    }
}
