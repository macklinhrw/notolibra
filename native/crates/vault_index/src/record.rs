//! One note as the index keeps it: everything every consumer needs, from
//! one read and one analysis of the note (`readNote` and the knowledge
//! worker's `search.update`/`blocks.update`, which in Electron also share
//! one read).
//!
//! Each part is the analysis its consumer used before the shared index,
//! computed once per version of the note: aliases, tags and references from
//! `knowledgeText` (`readNote`'s metadata), prose blocks for unlinked
//! mentions, the search page, the block page, reminders, the frontmatter
//! text (Properties and bookmark notes), and the link targets a rename
//! checks (`renameLinkTargets`).

use crate::blocks::Page as BlockPage;
use crate::catalog::{Stamp, title_of};
use crate::codec::{Codec, Reader, Writer, fields};
use note_model::frontmatter::{Frontmatter, inspect_frontmatter};
use note_model::references::{MentionExcerpt, MentionRange, NoteReference, knowledge_text, note_references};
use note_model::reminders::{NoteReminder, extract_reminders};
use note_model::search::{PreparedPage, SearchIndex};
use note_model::unlinked::{MentionText, ProseBlock, TextSpan, prose_blocks};
use std::sync::Arc;

/// One note, analysed.
#[derive(Clone, Debug)]
pub struct NoteRecord {
    pub path: String,
    pub title: String,
    /// The file's stamp when it was read.
    pub stamp: Stamp,
    /// A hash of the note's text (its first 8 SHA-256 bytes).
    pub revision: u64,
    pub aliases: Vec<String>,
    /// `extractTags(knowledgeText(content))`.
    pub tags: Vec<String>,
    pub references: Arc<Vec<NoteReference>>,
    /// Paragraphs and headings, for unlinked mentions.
    pub prose: Arc<Vec<ProseBlock>>,
    /// Each prose block's [`Bloom`] of visible text.
    pub prose_grams: Vec<Bloom>,
    pub blocks: Arc<BlockPage>,
    pub reminders: Vec<NoteReminder>,
    /// The frontmatter, delimiters included, when it is valid; else empty.
    pub header: String,
    /// `renameLinkTargets(content)`.
    pub targets: Vec<String>,
    /// A drawing's or artboard's embed metadata (`NoteInfo.drawing`): its size and frames
    /// from the header line, and the file's full SHA-256, which names its cached previews.
    pub drawing: Option<DrawingMeta>,
    /// Its words and their counts, sorted by word, for note suggestions
    /// (`note_model::suggest::note_words` of the file name and the text
    /// after the frontmatter; a canvas note's knowledge text).
    pub words: Arc<note_model::suggest::NoteWords>,
    /// How many words the text has in all.
    pub word_total: usize,
}

/// What a drawing embed needs to reserve its box and find its preview without reading the file.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawingMeta {
    /// Hex SHA-256 of the file's text.
    pub revision: String,
    pub width: f64,
    pub height: f64,
    pub frames: Vec<(String, f64, f64)>,
}

impl NoteRecord {
    pub fn modified_ms(&self) -> f64 {
        self.stamp.modified_ms()
    }

    pub fn created_ms(&self) -> f64 {
        self.stamp.created_ms()
    }

    /// The note as the activity index takes it.
    pub fn activity(&self) -> note_model::activity::ActivityNote {
        note_model::activity::ActivityNote {
            path: self.path.clone(),
            title: self.title.clone(),
            modified: self.modified_ms(),
            created: self.created_ms(),
            aliases: self.aliases.clone(),
            tags: self.tags.clone(),
            references: self.references.iter().map(|r| r.target.clone()).collect(),
        }
    }
}

/// A note's record and its search page (which goes into the search index,
/// not the record).
pub struct Analysis {
    pub record: NoteRecord,
    pub search: PreparedPage,
}

/// The first 8 bytes of the text's SHA-256.
pub fn revision(text: &str) -> u64 {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(text.as_bytes());
    u64::from_le_bytes(digest[..8].try_into().expect("8 bytes"))
}

/// Analyses one note's text.
pub fn analyse(path: &str, text: &str, stamp: Stamp) -> Analysis {
    let title = title_of(path);
    let knowledge = knowledge_text(text);
    let aliases = note_model::rename::page_aliases(&knowledge);
    let header = match inspect_frontmatter(text) {
        Frontmatter::Valid { body_start, .. } => text[..body_start].to_owned(),
        _ => String::new(),
    };
    // `readNote`: drawings, artboards and libraries hold no reminders.
    let reminders =
        if text.contains("@reminder") && note_model::rename::applet_kind(text).is_none() { extract_reminders(text) } else { Vec::new() };
    let search = SearchIndex::prepare(&title, text, &aliases);
    let body_start = inspect_frontmatter(&knowledge).body_start().unwrap_or(0).min(knowledge.len());
    let (words, word_total) = note_model::suggest::note_words(&title, knowledge.get(body_start..).unwrap_or(""));
    let record = NoteRecord {
        path: path.to_owned(),
        title,
        stamp,
        revision: revision(text),
        aliases,
        tags: note_model::activity::extract_tags(&knowledge),
        references: Arc::new(note_references(&knowledge)),
        prose_grams: Vec::new(),
        prose: Arc::new(prose_blocks(text)),
        blocks: Arc::new(BlockPage::from_file(path, text)),
        reminders,
        header,
        targets: note_model::rename::rename_link_targets(text),
        drawing: drawing_meta(text),
        words: Arc::new(words),
        word_total,
    };
    let mut record = record;
    record.prose_grams = record.prose.iter().map(Bloom::of_prose).collect();
    Analysis { record, search }
}

/// A drawing's or artboard's [`DrawingMeta`], from its header line alone.
fn drawing_meta(text: &str) -> Option<DrawingMeta> {
    use sha2::Digest as _;
    let summary = note_model::embeds::drawing_summary(text)?;
    let revision = sha2::Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    Some(DrawingMeta { revision, width: summary.width, height: summary.height, frames: summary.frames })
}

/// A 512-bit set of byte trigrams of folded text (`indexFold`), so unlinked
/// mentions skip prose blocks that can't contain a name: Electron finds
/// candidates with trigram postings (`SearchIndex.unlinked`); a set per
/// block gives the same candidates, or a few more, in 64 bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bloom(pub [u64; 8]);

impl Bloom {
    fn add(&mut self, text: &str) {
        for w in text.as_bytes().windows(3) {
            let gram = (w[0] as u32) << 16 | (w[1] as u32) << 8 | w[2] as u32;
            let bit = (gram.wrapping_mul(0x9E37_79B1) >> 23) as usize;
            self.0[bit / 64] |= 1 << (bit % 64);
        }
    }

    /// The trigrams of each visible run (a name matches within one run).
    pub fn of_prose(block: &ProseBlock) -> Bloom {
        let mut bloom = Bloom::default();
        for run in &block.prose {
            bloom.add(&note_model::search::index_fold(&run.text));
        }
        bloom
    }

    /// A name's trigrams; `None` when it has none to filter by.
    pub fn of_name(name: &str) -> Option<Bloom> {
        let folded = note_model::search::index_fold(name.trim());
        if folded.len() < 3 {
            return None;
        }
        let mut bloom = Bloom::default();
        bloom.add(&folded);
        Some(bloom)
    }

    pub fn contains(&self, other: &Bloom) -> bool {
        self.0.iter().zip(&other.0).all(|(a, b)| a & b == *b)
    }
}

impl Codec for Bloom {
    fn put(&self, w: &mut Writer) {
        for word in self.0 {
            w.0.extend_from_slice(&word.to_le_bytes());
        }
    }
    fn get(r: &mut Reader) -> Option<Self> {
        let mut bloom = Bloom::default();
        for word in &mut bloom.0 {
            *word = f64::get(r)?.to_bits();
        }
        Some(bloom)
    }
}

// ----- The cache's encoding -----------------------------------------------------

/// Bumped whenever the analyses or the encoding change: older rows are
/// cache misses (5: artboards carry [`DrawingMeta`]; 6: each note's words
/// for note suggestions).
pub const VERSION: u64 = 6;

fields!(MentionRange { from, to });
fields!(MentionExcerpt {
    from,
    to,
    snippet,
    preview,
    block_from,
    context,
    highlights,
    preview_start,
    preview_lead,
    preview_tail,
    preview_scope
});
fields!(NoteReference { target, excerpt });
fields!(TextSpan { at, length, from, to });
fields!(MentionText { text, spans });
fields!(ProseBlock { text, position, context, prose });
fields!(NoteReminder { from, to, date, time, text, recurrence });
fields!(note_model::blocks::BlockRecord { from, to, own_to, id, aliases, text, context, kind, children });
fields!(Stamp { size, modified, changed, created, inode, device });
fields!(DrawingMeta { revision, width, height, frames });

impl Codec for u32 {
    fn put(&self, w: &mut Writer) {
        w.varint(u64::from(*self));
    }
    fn get(r: &mut Reader) -> Option<Self> {
        u32::try_from(r.varint()?).ok()
    }
}

impl Codec for BlockPage {
    fn put(&self, w: &mut Writer) {
        self.blocks.put(w);
        w.varint(self.grams.len() as u64);
        for word in &self.grams {
            w.0.extend_from_slice(&word.to_le_bytes());
        }
    }
    fn get(r: &mut Reader) -> Option<Self> {
        let blocks: Vec<note_model::blocks::BlockRecord> = Codec::get(r)?;
        let n = usize::get(r)?;
        if !(n == 0 || (n.is_power_of_two() && n <= 1 << 10)) {
            return None;
        }
        let mut grams = Vec::with_capacity(n);
        for _ in 0..n {
            grams.push(f64::get(r)?.to_bits());
        }
        // `path` and `title` are the record's.
        Some(BlockPage { path: String::new(), title: String::new(), blocks, grams })
    }
}

/// A cache row's payload: the record (without its path, the row's key)
/// and the search page, LZ4-compressed.
pub fn encode(analysis: &Analysis) -> Vec<u8> {
    let r = &analysis.record;
    let mut w = Writer::default();
    r.title.put(&mut w);
    r.stamp.put(&mut w);
    r.revision.put(&mut w);
    r.aliases.put(&mut w);
    r.tags.put(&mut w);
    r.references.as_ref().put(&mut w);
    r.prose.as_ref().put(&mut w);
    r.prose_grams.put(&mut w);
    r.blocks.as_ref().put(&mut w);
    r.reminders.put(&mut w);
    r.header.put(&mut w);
    r.targets.put(&mut w);
    r.drawing.put(&mut w);
    let (words, counts) = r.words.parts();
    words.to_owned().put(&mut w);
    counts.to_vec().put(&mut w);
    r.word_total.put(&mut w);
    let (revision, title, names, blocks) = analysis.search.parts();
    revision.put(&mut w);
    title.to_owned().put(&mut w);
    names.to_vec().put(&mut w);
    let blocks: Vec<(String, String, usize)> = blocks.map(|(t, f, p)| (t.to_owned(), f.to_owned(), p)).collect();
    blocks.put(&mut w);
    lz4_flex::compress_prepend_size(&w.0)
}

/// [`encode`] read back, for `path`.
pub fn decode(path: &str, bytes: &[u8]) -> Option<Analysis> {
    let bytes = lz4_flex::decompress_size_prepended(bytes).ok()?;
    let mut r = Reader::new(&bytes);
    let title: String = Codec::get(&mut r)?;
    let stamp = Codec::get(&mut r)?;
    let revision = Codec::get(&mut r)?;
    let aliases = Codec::get(&mut r)?;
    let tags = Codec::get(&mut r)?;
    let references: Vec<NoteReference> = Codec::get(&mut r)?;
    let prose: Vec<ProseBlock> = Codec::get(&mut r)?;
    let prose_grams: Vec<Bloom> = Codec::get(&mut r)?;
    let mut blocks: BlockPage = Codec::get(&mut r)?;
    let reminders = Codec::get(&mut r)?;
    let header = Codec::get(&mut r)?;
    let targets = Codec::get(&mut r)?;
    let drawing = Codec::get(&mut r)?;
    let words = note_model::suggest::NoteWords::from_parts(Codec::get(&mut r)?, Codec::get(&mut r)?)?;
    let word_total = Codec::get(&mut r)?;
    let search_revision: u64 = Codec::get(&mut r)?;
    let search_title: String = Codec::get(&mut r)?;
    let names: Vec<String> = Codec::get(&mut r)?;
    let search_blocks: Vec<(String, String, usize)> = Codec::get(&mut r)?;
    if !r.done() || title != title_of(path) || prose_grams.len() != prose.len() {
        return None;
    }
    blocks.path = path.to_owned();
    blocks.title = title.clone();
    let record = NoteRecord {
        path: path.to_owned(),
        title,
        stamp,
        revision,
        aliases,
        tags,
        references: Arc::new(references),
        prose: Arc::new(prose),
        prose_grams,
        blocks: Arc::new(blocks),
        reminders,
        header,
        targets,
        drawing,
        words: Arc::new(words),
        word_total,
    };
    Some(Analysis { record, search: PreparedPage::from_parts(search_revision, search_title, names, search_blocks) })
}
