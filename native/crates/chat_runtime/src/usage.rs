//! The Usage page's reading (T3 Code's `UsageService.ts`,
//! `usageTranscriptReader.ts` and `usageScanCache.ts` at 67eebaca2,
//! behaviour only; docs/native-chat.md, November 5, 2026).
//!
//! - **Where from.** The CLIs' own transcripts on this Mac, read only:
//!   Codex's rollouts (`$CODEX_HOME/sessions`, else `~/.codex/sessions`)
//!   and Claude Code's (`$CLAUDE_CONFIG_DIR/projects`, else
//!   `~/.claude/projects`), every session, ours and any other. Hidden runs
//!   read only the folders `NOTOLIBRA_USAGE_CODEX_DIR` and
//!   `NOTOLIBRA_USAGE_CLAUDE_DIR` name, never the real ones.
//! - **Scanning.** Files changed since the window's start (36 hours of
//!   slack for clocks and zones) are listed; one whose size and mtime are
//!   as cached is not read again, one that only grew resumes after its last
//!   whole line (when the 64 bytes before it hash the same), anything else
//!   is read whole. An unfinished last line is parsed but not kept as the
//!   resume point. Four files are read at a time, off the UI thread.
//! - **The cache** (`usage/scan-cache.json` in the support folder) keeps each
//!   file's records and resume point, compactly; files older than 92 days
//!   are dropped from it, and a deleted transcript's records still count
//!   until then.
//! - **Duplicates.** Claude repeats a message's usage on every block and
//!   copies records into resumed and forked transcripts: one per key across
//!   the scan. A Codex session written to more than one file (a resumed
//!   rollout) is keyed by its time, model and counts, so moved copies count
//!   once.
//! - **Prices**: LiteLLM's public table, fetched at most daily and kept on
//!   disk (`usage/model-rates.json`); `NOTOLIBRA_USAGE_RATES` names a local
//!   copy instead (hidden runs never fetch). The user's prices and "Map to"
//!   models are `usage/prices.json`.

use chat_model::usage::aggregate::{Aggregator, Bucket, Options, local_day, resolve_aliases};
use chat_model::usage::pricing::{PriceOverride, RateTable};
use chat_model::usage::report::Window;
use chat_model::usage::{Provider, Speed, Totals, UsageRecord, claude, codex};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const RATES_URL: &str = "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json";
const RATES_API_URL: &str = "https://api.github.com/repos/BerriAI/litellm/contents/model_prices_and_context_window.json";
const RATES_TTL_MS: i64 = 24 * 60 * 60 * 1000;
const RATES_REFRESH_FLOOR_MS: i64 = 60 * 1000;
/// Files changed this long before the window's start are still read.
const MTIME_SLACK_MS: i64 = 36 * 60 * 60 * 1000;
pub const RETENTION_DAYS: i64 = 92;
const READ_CONCURRENCY: usize = 4;
pub const GUARD_LENGTH: u64 = 64;
const CACHE_VERSION: u32 = 1;

// ---------------------------------------------------------------- folders

/// The two transcript folders (`None`: not on this Mac, or a hidden run without one).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dirs {
    pub codex: Option<PathBuf>,
    pub claude: Option<PathBuf>,
}

impl Dirs {
    pub fn of(&self, provider: Provider) -> Option<&Path> {
        match provider {
            Provider::Codex => self.codex.as_deref(),
            Provider::Claude => self.claude.as_deref(),
        }
    }

    /// The real folders, or a hidden run's fixtures.
    pub fn from_env() -> Dirs {
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let hidden = var("NOTOLIBRA_CAPTURE").is_some() || var("NOTOLIBRA_BACKGROUND").is_some() || var("NOTOLIBRA_CHAT_TEST").is_some();
        if hidden || var("NOTOLIBRA_USAGE_CODEX_DIR").is_some() || var("NOTOLIBRA_USAGE_CLAUDE_DIR").is_some() {
            return Dirs { codex: var("NOTOLIBRA_USAGE_CODEX_DIR"), claude: var("NOTOLIBRA_USAGE_CLAUDE_DIR") };
        }
        let home = var("HOME").unwrap_or_default();
        Dirs {
            codex: Some(var("CODEX_HOME").unwrap_or_else(|| home.join(".codex")).join("sessions")),
            claude: Some(var("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude")).join("projects")),
        }
    }
}

/// A transcript file as listed.
#[derive(Clone, Debug)]
pub struct Listed {
    pub path: PathBuf,
    pub size: u64,
    pub mtime_ms: i64,
}

/// `listTranscriptFiles`: `*.jsonl` and `*.jsonl.zst` under `root`, changed
/// since `since_ms`, in walk order (sorted names, so the first copy is stable).
pub fn list_files(root: &Path, since_ms: i64) -> (Vec<Listed>, u32) {
    let (mut files, mut failed) = (Vec::new(), 0);
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            failed += 1;
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        let mut dirs = Vec::new();
        for entry in entries {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                dirs.push(path);
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !(name.ends_with(".jsonl") || name.ends_with(".jsonl.zst")) {
                continue;
            }
            match std::fs::metadata(&path) {
                Ok(meta) => {
                    let mtime_ms =
                        meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
                    if mtime_ms >= since_ms {
                        files.push(Listed { path, size: meta.len(), mtime_ms });
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => failed += 1,
            }
        }
        // Depth first, in name order.
        stack.extend(dirs.into_iter().rev());
    }
    (files, failed)
}

// ---------------------------------------------------------------- reading

/// Where a grown file resumes (`TranscriptParsePosition`): after the last
/// whole line, if the bytes before it are unchanged.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub offset: u64,
    pub guard_length: u64,
    pub guard_hash: u32,
    /// Codex's carried-forward state at `offset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<codex::ScanState>,
}

/// A file read (`TranscriptParseResult`).
#[derive(Clone, Debug, Default)]
pub struct Parsed {
    pub records: Vec<UsageRecord>,
    /// Parsed from an unfinished last line: read again next time.
    pub tail: Vec<UsageRecord>,
    pub malformed: u32,
    pub position: Position,
    pub resumed: bool,
}

fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c9dc5u32, |hash, b| (hash ^ *b as u32).wrapping_mul(0x01000193))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |hash, b| (hash ^ *b as u64).wrapping_mul(0x100000001b3))
}

fn guard(file: &mut std::fs::File, end: u64, length: u64) -> Option<u32> {
    if length == 0 || length > GUARD_LENGTH || end < length {
        return None;
    }
    let mut window = vec![0; length as usize];
    file.seek(SeekFrom::Start(end - length)).ok()?;
    file.read_exact(&mut window).ok()?;
    Some(fnv1a(&window))
}

fn markers(provider: Provider) -> Vec<memchr::memmem::Finder<'static>> {
    let list = match provider {
        Provider::Codex => codex::MARKERS,
        Provider::Claude => claude::MARKERS,
    };
    list.iter().map(|m| memchr::memmem::Finder::new(*m)).collect()
}

/// `readTranscriptRecords`: `None` when the file can't be read (an empty
/// result would hide its usage until it changes).
pub fn read_transcript(path: &Path, provider: Provider, resume: Option<&Position>) -> Option<Parsed> {
    let compressed = path.to_string_lossy().ends_with(".jsonl.zst");
    let mut file = std::fs::File::open(path).ok()?;
    let mut state = codex::ScanState::default();
    let (mut start, mut resumed) = (0, false);
    if let Some(position) = resume
        && !compressed
        && position.offset > 0
        && (provider == Provider::Claude || position.state.is_some())
        && guard(&mut file, position.offset, position.guard_length) == Some(position.guard_hash)
    {
        if let Some(saved) = &position.state {
            state = saved.clone();
        }
        start = position.offset;
        resumed = true;
    }
    file.seek(SeekFrom::Start(start)).ok()?;
    let gate = markers(provider);
    let parse = |line: &[u8], state: &mut codex::ScanState, out: &mut Vec<UsageRecord>| {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if !gate.iter().any(|m| m.find(line).is_some()) {
            return;
        }
        match provider {
            Provider::Codex => out.extend(codex::parse_line(line, state)),
            Provider::Claude => out.extend(claude::parse_line(line)),
        }
    };
    let mut reader: Box<dyn Read> = if compressed {
        Box::new(ruzstd::decoding::StreamingDecoder::new(file.try_clone().ok()?).ok()?)
    } else {
        Box::new(file.try_clone().ok()?)
    };
    let mut records = Vec::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 256 * 1024];
    let (mut offset, mut resume_offset) = (start, start);
    loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        let data = &chunk[..n];
        let mut line_start = 0;
        while let Some(i) = memchr::memchr(b'\n', &data[line_start..]) {
            let end = line_start + i;
            if pending.is_empty() {
                parse(&data[line_start..end], &mut state, &mut records);
            } else {
                pending.extend_from_slice(&data[line_start..end]);
                parse(&pending, &mut state, &mut records);
                pending.clear();
            }
            line_start = end + 1;
            resume_offset = offset + line_start as u64;
        }
        pending.extend_from_slice(&data[line_start..]);
        offset += n as u64;
    }
    // The unfinished tail, against a copy, so the next read replays it.
    let committed = state.clone();
    let mut tail = Vec::new();
    if !pending.is_empty() {
        parse(&pending, &mut state, &mut tail);
    }
    let guard_length = if compressed { 0 } else { GUARD_LENGTH.min(resume_offset) };
    let guard_hash = if guard_length > 0 { guard(&mut file, resume_offset, guard_length)? } else { 0 };
    Some(Parsed {
        records,
        tail,
        malformed: if provider == Provider::Codex { state.malformed } else { 0 },
        position: Position {
            offset: if compressed { 0 } else { resume_offset },
            guard_length,
            guard_hash,
            state: (provider == Provider::Codex).then_some(committed),
        },
        resumed,
    })
}

// ---------------------------------------------------------------- the cache

/// A record kept compactly (T3 interns its cache the same way): names by
/// index, counts as u32, the dedupe key as a 64-bit hash (0: none).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rec {
    ts: i64,
    key: u64,
    cost: Option<f64>,
    totals: [u32; 5],
    model: u32,
    session: u32,
    speed: u8,
}

#[derive(Default)]
struct Strings {
    list: Vec<Arc<str>>,
    index: HashMap<Arc<str>, u32>,
}

impl Strings {
    fn intern(&mut self, text: &str) -> u32 {
        if let Some(i) = self.index.get(text) {
            return *i;
        }
        let shared: Arc<str> = Arc::from(text);
        let i = self.list.len() as u32;
        self.list.push(shared.clone());
        self.index.insert(shared, i);
        i
    }

    fn get(&self, i: u32) -> &str {
        self.list.get(i as usize).map_or("", |s| s)
    }
}

fn speed_code(speed: Speed) -> u8 {
    match speed {
        Speed::Standard => 0,
        Speed::Fast => 1,
        Speed::Ultrafast => 2,
    }
}

fn speed_of(code: u8) -> Speed {
    match code {
        1 => Speed::Fast,
        2 => Speed::Ultrafast,
        _ => Speed::Standard,
    }
}

fn key_hash(key: &str) -> u64 {
    fnv1a64(key.as_bytes()).max(1)
}

fn compact(record: &UsageRecord, strings: &mut Strings) -> Rec {
    let t = &record.totals;
    let n = |v: i64| v.clamp(0, u32::MAX as i64) as u32;
    Rec {
        ts: record.timestamp_ms,
        key: record.dedupe_key.as_deref().map_or(0, key_hash),
        cost: record.reported_cost_usd,
        totals: [n(t.uncached_input), n(t.cached_input), n(t.cache_creation), n(t.output), n(t.reasoning)],
        model: strings.intern(&record.model),
        session: strings.intern(&record.session_id),
        speed: speed_code(record.speed),
    }
}

/// One file in the cache (`CachedFile`).
struct CachedFile {
    size: u64,
    mtime_ms: i64,
    provider: Provider,
    records: Vec<Rec>,
    tail: Vec<Rec>,
    malformed: u32,
    position: Position,
}

/// How the cache is written: names once, records as number arrays.
#[derive(Serialize, Deserialize)]
struct CacheDoc {
    version: u32,
    strings: Vec<String>,
    files: BTreeMap<String, FileDoc>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileDoc {
    size: u64,
    mtime_ms: i64,
    provider: Provider,
    records: Vec<RecDoc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tail: Vec<RecDoc>,
    #[serde(default)]
    malformed: u32,
    position: Position,
}

/// `[ts, key, cost|null, uncached, cached, write, output, reasoning, model, session, speed]`.
type RecDoc = (i64, u64, Option<f64>, u32, u32, u32, u32, u32, u32, u32, u8);

fn rec_doc(r: &Rec, remap: &mut HashMap<u32, u32>, out: &mut Vec<String>, strings: &Strings) -> RecDoc {
    let mut id = |i: u32| {
        *remap.entry(i).or_insert_with(|| {
            out.push(strings.get(i).to_owned());
            out.len() as u32 - 1
        })
    };
    let [a, b, c, d, e] = r.totals;
    (r.ts, r.key, r.cost, a, b, c, d, e, id(r.model), id(r.session), r.speed)
}

#[derive(Default)]
struct Cache {
    strings: Strings,
    files: HashMap<PathBuf, CachedFile>,
    dirty: bool,
}

impl Cache {
    fn load(path: &Path) -> Cache {
        let mut cache = Cache::default();
        let Some(doc) = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<CacheDoc>(&b).ok()) else { return cache };
        if doc.version != CACHE_VERSION {
            return cache;
        }
        let ids: Vec<u32> = doc.strings.iter().map(|s| cache.strings.intern(s)).collect();
        let id = |i: u32| ids.get(i as usize).copied().unwrap_or(0);
        let recs = |docs: Vec<RecDoc>| {
            docs.into_iter()
                .map(|(ts, key, cost, a, b, c, d, e, model, session, speed)| Rec {
                    ts,
                    key,
                    cost,
                    totals: [a, b, c, d, e],
                    model: id(model),
                    session: id(session),
                    speed,
                })
                .collect()
        };
        for (path, file) in doc.files {
            cache.files.insert(
                PathBuf::from(path),
                CachedFile {
                    size: file.size,
                    mtime_ms: file.mtime_ms,
                    provider: file.provider,
                    records: recs(file.records),
                    tail: recs(file.tail),
                    malformed: file.malformed,
                    position: file.position,
                },
            );
        }
        cache
    }

    fn save(&mut self, path: &Path) -> std::io::Result<()> {
        let (mut remap, mut strings) = (HashMap::new(), Vec::new());
        let mut files = BTreeMap::new();
        for (file_path, file) in &self.files {
            let records = file.records.iter().map(|r| rec_doc(r, &mut remap, &mut strings, &self.strings)).collect();
            let tail = file.tail.iter().map(|r| rec_doc(r, &mut remap, &mut strings, &self.strings)).collect();
            files.insert(
                file_path.to_string_lossy().into_owned(),
                FileDoc {
                    size: file.size,
                    mtime_ms: file.mtime_ms,
                    provider: file.provider,
                    records,
                    tail,
                    malformed: file.malformed,
                    position: file.position.clone(),
                },
            );
        }
        let bytes = serde_json::to_vec(&CacheDoc { version: CACHE_VERSION, strings, files })?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        chat_store::write_file(path, &bytes)?;
        self.dirty = false;
        Ok(())
    }

    /// `pruneScanCache`.
    fn prune(&mut self, cutoff_ms: i64) {
        let before = self.files.len();
        self.files.retain(|_, f| f.mtime_ms >= cutoff_ms);
        self.dirty |= self.files.len() != before;
    }
}

// ---------------------------------------------------------------- prices

/// The user's prices and "Map to" models (T3's `usagePriceOverrides`, `usageModelAliases`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Prices {
    #[serde(default)]
    pub prices: BTreeMap<String, PriceOverride>,
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
}

impl Prices {
    pub fn path(support: &Path) -> PathBuf {
        support.join("usage").join("prices.json")
    }

    pub fn load(support: &Path) -> Prices {
        std::fs::read(Prices::path(support)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, support: &Path) -> std::io::Result<()> {
        let path = Prices::path(support);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        chat_store::write_file(&path, &serde_json::to_vec_pretty(self)?)
    }
}

/// How current the public prices are (`UsagePricing.status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PricingStatus {
    Fresh,
    Cached,
    Unavailable,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RatesDoc {
    fetched_at_ms: i64,
    document: Value,
}

struct Rates {
    table: RateTable,
    fetched_at: Option<i64>,
    last_failed: Option<i64>,
    status: PricingStatus,
    path: PathBuf,
}

impl Rates {
    fn new(support: &Path) -> Rates {
        Rates {
            table: RateTable::default(),
            fetched_at: None,
            last_failed: None,
            status: PricingStatus::Unavailable,
            path: support.join("usage").join("model-rates.json"),
        }
    }

    /// `loadRates`: the disk copy first, the network when it's older than a
    /// day (a minute when refreshing), not again within a minute of failing.
    fn ensure(&mut self, force: bool, now: i64) {
        let max_age = if force { RATES_REFRESH_FLOOR_MS } else { RATES_TTL_MS };
        if self.fetched_at.is_some_and(|at| now - at < max_age) {
            return;
        }
        // A local copy instead of the network (checks, tests, offline use).
        if let Some(local) = std::env::var_os("NOTOLIBRA_USAGE_RATES") {
            let table = std::fs::read(&local)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .map(|d| RateTable::parse(&d))
                .unwrap_or_default();
            self.status = if table.is_empty() { PricingStatus::Unavailable } else { PricingStatus::Fresh };
            self.table = table;
            self.fetched_at = Some(now);
            return;
        }
        if self.fetched_at.is_none()
            && let Some(doc) = std::fs::read(&self.path).ok().and_then(|b| serde_json::from_slice::<RatesDoc>(&b).ok())
        {
            let table = RateTable::parse(&doc.document);
            if !table.is_empty() {
                self.table = table;
                self.fetched_at = Some(doc.fetched_at_ms);
                self.status = PricingStatus::Cached;
                if now - doc.fetched_at_ms < max_age {
                    return;
                }
            }
        }
        if self.last_failed.is_some_and(|at| now - at < RATES_REFRESH_FLOOR_MS) {
            return;
        }
        // Hidden runs never reach the network.
        let hidden = ["NOTOLIBRA_CAPTURE", "NOTOLIBRA_BACKGROUND", "NOTOLIBRA_CHAT_TEST"].iter().any(|v| std::env::var_os(v).is_some());
        let fetched = if hidden {
            None
        } else {
            fetch_rates(RATES_URL, "application/json").or_else(|| fetch_rates(RATES_API_URL, "application/vnd.github.raw+json"))
        };
        let Some((document, table)) = fetched else {
            self.last_failed = Some(now);
            if !self.table.is_empty() {
                self.status = PricingStatus::Cached;
            }
            return;
        };
        self.table = table;
        self.fetched_at = Some(now);
        self.last_failed = None;
        self.status = PricingStatus::Fresh;
        if let Ok(bytes) = serde_json::to_vec(&RatesDoc { fetched_at_ms: now, document }) {
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = chat_store::write_file(&self.path, &bytes);
        }
    }
}

fn fetch_rates(url: &str, accept: &str) -> Option<(Value, RateTable)> {
    let agent: ureq::Agent =
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).user_agent("Notolibra (usage prices)").build().into();
    let mut response = agent.get(url).header("accept", accept).call().ok()?;
    let bytes = response.body_mut().with_config().limit(64 * 1024 * 1024).read_to_vec().ok()?;
    let document: Value = serde_json::from_slice(&bytes).ok()?;
    let table = RateTable::parse(&document);
    (!table.is_empty()).then_some((document, table))
}

// ---------------------------------------------------------------- a scan

/// A folder's state after a scan (`UsageSource`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceStatus {
    Ok,
    Missing,
    Partial,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub provider: Provider,
    pub dir: Option<PathBuf>,
    pub status: SourceStatus,
    pub scanned_files: u32,
    pub skipped_files: u32,
    /// Files read this time (not from the cache).
    pub read_files: u32,
    pub malformed: u32,
    pub sessions: usize,
    pub message: Option<String>,
}

/// What a scan hands the page (`UsageSummary`).
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub window: Window,
    pub buckets: Vec<Bucket>,
    pub sources: Vec<Source>,
    pub pricing: PricingStatus,
    pub rates_fetched_at: Option<i64>,
    pub duplicates_dropped: u32,
    pub read_at: i64,
    pub scan_ms: u64,
}

/// The scan cache and prices, kept between reads while the page is open.
pub struct Scanner {
    support: PathBuf,
    dirs: Dirs,
    cache: Cache,
    rates: Rates,
    loaded: bool,
}

impl Scanner {
    pub fn new(support: &Path, dirs: Dirs) -> Scanner {
        Scanner { support: support.to_owned(), dirs, cache: Cache::default(), rates: Rates::new(support), loaded: false }
    }

    pub fn cache_path(support: &Path) -> PathBuf {
        support.join("usage").join("scan-cache.json")
    }

    /// Reads the window (`readSummary`): lists, reads what changed, counts.
    pub fn scan(&mut self, window: &Window, now: i64, refresh_rates: bool) -> Snapshot {
        let started = Instant::now();
        if !self.loaded {
            self.cache = Cache::load(&Scanner::cache_path(&self.support));
            self.loaded = true;
        }
        self.rates.ensure(refresh_rates, now);
        let window_start = window.hours.map(|(since, _)| since).unwrap_or_else(|| day_start_utc(&window.since_day)) - MTIME_SLACK_MS;
        let retention = now - RETENTION_DAYS * 24 * 60 * 60 * 1000;
        let prices = Prices::load(&self.support);
        let overrides = RateTable::overrides(prices.prices.iter());
        let aliases = resolve_aliases(&prices.aliases.clone().into_iter().collect());

        // Each folder's files: read or cached, then the retained ones of deleted transcripts.
        let mut scanned: Vec<(Provider, Option<PathBuf>, Option<Vec<PathBuf>>, u32, u32)> = Vec::new();
        for provider in Provider::ALL {
            let Some(dir) = self.dirs.of(provider).map(Path::to_owned) else {
                scanned.push((provider, None, None, 0, 0));
                continue;
            };
            if !dir.is_dir() {
                scanned.push((provider, Some(dir), None, 0, 0));
                continue;
            }
            let (files, failed_paths) = list_files(&dir, window_start);
            let (read, failed_reads) = self.read_files(&files, provider);
            let mut paths: Vec<PathBuf> = files.iter().map(|f| f.path.clone()).collect();
            let live: HashSet<&PathBuf> = paths.iter().collect();
            let retained_since = window_start.max(retention);
            let mut retained: Vec<PathBuf> = self
                .cache
                .files
                .iter()
                .filter(|(p, f)| f.provider == provider && f.mtime_ms >= retained_since && !live.contains(p) && p.starts_with(&dir))
                .map(|(p, _)| p.clone())
                .collect();
            retained.sort();
            paths.extend(retained);
            scanned.push((provider, Some(dir), Some(paths), failed_paths + failed_reads, read));
        }

        // Codex sessions written to more than one file (`sharedSessions`).
        let mut first_file: HashMap<u32, usize> = HashMap::new();
        let mut shared: HashSet<u32> = HashSet::new();
        let mut index = 0;
        for (provider, _, paths, ..) in &scanned {
            for path in paths.iter().flatten() {
                index += 1;
                if *provider != Provider::Codex {
                    continue;
                }
                let Some(file) = self.cache.files.get(path) else { continue };
                let mut previous = u32::MAX;
                for r in file.records.iter().chain(&file.tail) {
                    if r.session == previous || self.cache.strings.get(r.session).is_empty() {
                        continue;
                    }
                    previous = r.session;
                    match first_file.get(&r.session) {
                        None => {
                            first_file.insert(r.session, index);
                        }
                        Some(first) if *first != index => {
                            shared.insert(r.session);
                        }
                        Some(_) => {}
                    }
                }
            }
        }

        let day_of = local_day;
        let mut aggregator = Aggregator::new(Options {
            day_of: &day_of,
            since_day: window.since_day.clone(),
            until_day: window.until_day.clone(),
            hours: window.hours,
            rates: &self.rates.table,
            overrides: &overrides,
            aliases: &aliases,
        });
        let mut sources = Vec::new();
        let mut record = UsageRecord {
            provider: Provider::Codex,
            timestamp_ms: 0,
            model: String::new(),
            session_id: String::new(),
            totals: Totals::default(),
            reported_cost_usd: None,
            speed: Speed::Standard,
            dedupe_key: None,
        };
        for (provider, dir, paths, unread, read_files) in scanned {
            let (mut scanned_files, mut skipped_files, mut malformed) = (0, 0, 0);
            let mut sessions: HashSet<u32> = HashSet::new();
            for path in paths.iter().flatten() {
                let Some(file) = self.cache.files.get(path) else {
                    continue;
                };
                malformed += file.malformed;
                if file.records.is_empty() && file.tail.is_empty() {
                    skipped_files += 1;
                    continue;
                }
                scanned_files += 1;
                let mut occurrences: HashMap<u64, u32> = HashMap::new();
                for r in file.records.iter().chain(&file.tail) {
                    record.provider = provider;
                    record.timestamp_ms = r.ts;
                    record.session_id.clear();
                    record.session_id.push_str(self.cache.strings.get(r.session));
                    record.model.clear();
                    record.model.push_str(self.cache.strings.get(r.model));
                    let [a, b, c, d, e] = r.totals;
                    record.totals = Totals {
                        uncached_input: a as i64,
                        cached_input: b as i64,
                        cache_creation: c as i64,
                        output: d as i64,
                        reasoning: e as i64,
                    };
                    record.reported_cost_usd = r.cost;
                    record.speed = speed_of(r.speed);
                    let key = if provider == Provider::Codex && shared.contains(&r.session) {
                        // Moved copies count once; repeats within a file still count.
                        let identity = fnv1a64(
                            format!("{}|{}|{}|{}|{:?}", provider.key(), record.session_id, r.ts, record.model, r.totals).as_bytes(),
                        );
                        let n = occurrences.entry(identity).or_default();
                        *n += 1;
                        Some(format!("{identity:x}:{n}"))
                    } else if r.key != 0 {
                        Some(format!("{:x}", r.key))
                    } else {
                        None
                    };
                    record.dedupe_key = key;
                    if aggregator.add(&record) && !record.session_id.is_empty() {
                        sessions.insert(r.session);
                    }
                }
            }
            let status = if paths.is_none() && scanned_files == 0 {
                SourceStatus::Missing
            } else if unread > 0 || malformed > 0 {
                SourceStatus::Partial
            } else {
                SourceStatus::Ok
            };
            let mut message = match (&dir, &paths) {
                (None, _) => Some(format!("No {} transcript folder on this Mac.", provider.label())),
                (Some(_), None) => Some(format!("No {} transcripts on this Mac yet.", provider.label())),
                _ if unread > 0 => Some(format!("{unread} transcript path(s) could not be read; usage may be incomplete.")),
                _ => None,
            };
            if malformed > 0 {
                let warning = format!(
                    "{malformed} usage {} could not be read and {} left out.",
                    if malformed == 1 { "record" } else { "records" },
                    if malformed == 1 { "is" } else { "are" }
                );
                message = Some(message.map_or(warning.clone(), |m| format!("{m} {warning}")));
            }
            sources.push(Source {
                provider,
                dir,
                status,
                scanned_files,
                skipped_files,
                read_files,
                malformed,
                sessions: sessions.len(),
                message,
            });
        }
        self.cache.prune(retention);
        if self.cache.dirty
            && let Err(error) = self.cache.save(&Scanner::cache_path(&self.support))
        {
            log::warn!("usage: the scan cache couldn't be saved: {error}");
        }
        let duplicates_dropped = aggregator.duplicates_dropped;
        Snapshot {
            window: window.clone(),
            buckets: aggregator.finish(),
            sources,
            pricing: self.rates.status,
            rates_fetched_at: self.rates.fetched_at,
            duplicates_dropped,
            read_at: now,
            scan_ms: started.elapsed().as_millis() as u64,
        }
    }

    /// `readFileRecords` for each changed file, four at a time; returns how
    /// many were read and how many couldn't be.
    fn read_files(&mut self, files: &[Listed], provider: Provider) -> (u32, u32) {
        let todo: Vec<(usize, Option<Position>)> = files
            .iter()
            .enumerate()
            .filter_map(|(i, f)| match self.cache.files.get(&f.path) {
                Some(c) if c.size == f.size && c.mtime_ms == f.mtime_ms && c.provider == provider => None,
                // Only a strictly grown file may resume.
                Some(c) if c.provider == provider && f.size > c.size => Some((i, Some(c.position.clone()))),
                _ => Some((i, None)),
            })
            .collect();
        if todo.is_empty() {
            return (0, 0);
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        let results: Mutex<Vec<(usize, Option<Parsed>)>> = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..READ_CONCURRENCY.min(todo.len()) {
                scope.spawn(|| {
                    loop {
                        let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((i, resume)) = todo.get(n) else { break };
                        let parsed = read_transcript(&files[*i].path, provider, resume.as_ref());
                        results.lock().unwrap().push((*i, parsed));
                    }
                });
            }
        });
        let mut results = results.into_inner().unwrap();
        results.sort_by_key(|(i, _)| *i);
        let (mut read, mut failed) = (0, 0);
        for (i, parsed) in results {
            let listed = &files[i];
            // A read failure keeps what was cached (an empty entry would hide the file's usage).
            let Some(parsed) = parsed else {
                failed += 1;
                continue;
            };
            read += 1;
            let base: Vec<Rec> = match self.cache.files.remove(&listed.path) {
                Some(old) if parsed.resumed => old.records,
                _ => Vec::new(),
            };
            // `dedupeWithinFile`, across the kept records, the new ones and the tail.
            let mut seen: HashSet<u64> = base.iter().filter(|r| r.key != 0).map(|r| r.key).collect();
            let mut records = base;
            let mut keep = |r: &UsageRecord, out: &mut Vec<Rec>, strings: &mut Strings| {
                let rec = compact(r, strings);
                if rec.key == 0 || seen.insert(rec.key) {
                    out.push(rec);
                }
            };
            for r in &parsed.records {
                keep(r, &mut records, &mut self.cache.strings);
            }
            let mut tail = Vec::new();
            for r in &parsed.tail {
                keep(r, &mut tail, &mut self.cache.strings);
            }
            self.cache.files.insert(
                listed.path.clone(),
                CachedFile {
                    size: listed.size,
                    mtime_ms: listed.mtime_ms,
                    provider,
                    records,
                    tail,
                    malformed: parsed.malformed,
                    position: parsed.position,
                },
            );
            self.cache.dirty = true;
        }
        (read, failed)
    }

    /// How many records the cache holds (for the numbers in the docs).
    pub fn cached_records(&self) -> usize {
        self.cache.files.values().map(|f| f.records.len() + f.tail.len()).sum()
    }
}

/// `${day}T00:00:00Z` in milliseconds.
fn day_start_utc(day: &str) -> i64 {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map_or(0, |t| t.and_utc().timestamp_millis())
}

// ---------------------------------------------------------------- the service

enum Request {
    Read {
        days: u16,
        now: i64,
        refresh: bool,
    },
    /// Saves the cache and lets the memory go (the page closed).
    Release,
}

/// Reads on a thread of its own; the page takes the answers.
pub struct UsageService {
    requests: Sender<Request>,
    answers: Arc<Mutex<Vec<Snapshot>>>,
    busy: Arc<std::sync::atomic::AtomicUsize>,
}

impl UsageService {
    /// `wake` runs on the worker after each answer.
    pub fn start(support: &Path, dirs: Dirs, wake: Arc<dyn Fn() + Send + Sync>) -> UsageService {
        let (requests, inbox): (Sender<Request>, Receiver<Request>) = mpsc::channel();
        let answers: Arc<Mutex<Vec<Snapshot>>> = Arc::default();
        let busy: Arc<std::sync::atomic::AtomicUsize> = Arc::default();
        let (support, out, pending) = (support.to_owned(), answers.clone(), busy.clone());
        let _ = std::thread::Builder::new().name("chat-usage".into()).spawn(move || {
            let mut scanner: Option<Scanner> = None;
            while let Ok(first) = inbox.recv() {
                // Only the latest read matters.
                let mut request = first;
                while let Ok(next) = inbox.try_recv() {
                    pending.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    request = match (request, next) {
                        (Request::Read { refresh, .. }, Request::Read { days, now, refresh: r2 }) => {
                            Request::Read { days, now, refresh: refresh || r2 }
                        }
                        (_, next) => next,
                    };
                }
                match request {
                    Request::Read { days, now, refresh } => {
                        let scanner = scanner.get_or_insert_with(|| Scanner::new(&support, dirs.clone()));
                        let window = Window::new(days, now, &local_day);
                        let snapshot = scanner.scan(&window, now, refresh);
                        out.lock().unwrap().push(snapshot);
                    }
                    Request::Release => scanner = None,
                }
                pending.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                wake();
            }
        });
        UsageService { requests, answers, busy }
    }

    /// Asks for a window, read as of `now`; `refresh` re-fetches prices older than a minute.
    pub fn read(&self, days: u16, now: i64, refresh: bool) {
        self.busy.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.requests.send(Request::Read { days, now, refresh }).is_err() {
            self.busy.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    pub fn release(&self) {
        self.busy.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.requests.send(Request::Release).is_err() {
            self.busy.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// The newest answer since the last take.
    pub fn take(&self) -> Option<Snapshot> {
        self.answers.lock().unwrap().drain(..).last()
    }

    /// A request is still being answered.
    pub fn busy(&self) -> bool {
        self.busy.load(std::sync::atomic::Ordering::SeqCst) > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("notolibra-usage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const CODEX_LINES: [&str; 3] = [
        r#"{"type":"session_meta","timestamp":"2026-11-05T10:00:00.000Z","payload":{"id":"s-1"}}"#,
        r#"{"type":"turn_context","timestamp":"2026-11-05T10:00:00.100Z","payload":{"model":"gpt-6-sol"}}"#,
        r#"{"type":"event_msg","timestamp":"2026-11-05T10:00:05.000Z","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":100,"cached_input_tokens":40,"output_tokens":10,"reasoning_output_tokens":0,"total_tokens":110},"total_token_usage":{"input_tokens":100,"cached_input_tokens":40,"output_tokens":10,"reasoning_output_tokens":0,"total_tokens":110}}}}"#,
    ];

    fn second_request() -> String {
        r#"{"type":"event_msg","timestamp":"2026-11-05T10:01:00.000Z","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":50,"cached_input_tokens":0,"output_tokens":5,"reasoning_output_tokens":0,"total_tokens":55},"total_token_usage":{"input_tokens":150,"cached_input_tokens":40,"output_tokens":15,"reasoning_output_tokens":0,"total_tokens":165}}}}"#.into()
    }

    #[test]
    fn a_grown_file_resumes_and_a_rewritten_one_is_read_whole() {
        let dir = scratch("resume");
        let path = dir.join("rollout.jsonl");
        std::fs::write(&path, format!("{}\n", CODEX_LINES.join("\n"))).unwrap();
        let first = read_transcript(&path, Provider::Codex, None).unwrap();
        assert_eq!((first.records.len(), first.resumed, first.records[0].session_id.as_str()), (1, false, "s-1"));
        // Appended: resumes with the carried model and session; the
        // unfinished half line is a tail, read again next time.
        let line = second_request();
        let (half, rest) = line.split_at(40);
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(format!("{line}\n{half}").as_bytes()).unwrap();
        let second = read_transcript(&path, Provider::Codex, Some(&first.position)).unwrap();
        assert!(second.resumed);
        assert_eq!(
            (second.records.len(), second.records[0].totals.total(), second.records[0].model.as_str(), second.tail.len()),
            (1, 55, "gpt-6-sol", 0)
        );
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(format!("{rest}\n").as_bytes()).unwrap();
        let third = read_transcript(&path, Provider::Codex, Some(&second.position)).unwrap();
        // The finished line repeats the second request's counters exactly: a repeat, not billed.
        assert!(third.resumed && third.records.is_empty() && third.tail.is_empty());
        // Rewritten before the resume point: the guard doesn't match, the file is read whole.
        let text = std::fs::read_to_string(&path).unwrap();
        let end = text.rfind(r#""total_tokens":165"#).unwrap();
        std::fs::write(&path, format!("{} {}", &text[..end], &text[end..])).unwrap();
        let again = read_transcript(&path, Provider::Codex, Some(&third.position)).unwrap();
        assert!(!again.resumed);
        assert_eq!(again.records.iter().map(|r| r.totals.total()).collect::<Vec<_>>(), [110, 55]);
    }

    #[test]
    fn the_scan_caches_dedupes_and_rescans_only_what_changed() {
        let root = scratch("scan");
        let (codex_dir, claude_dir, support) = (root.join("codex"), root.join("claude"), root.join("support"));
        std::fs::create_dir_all(codex_dir.join("2026/11/05")).unwrap();
        std::fs::create_dir_all(claude_dir.join("vault")).unwrap();
        let rollout = codex_dir.join("2026/11/05/rollout-a.jsonl");
        std::fs::write(&rollout, format!("{}\n", CODEX_LINES.join("\n"))).unwrap();
        // The same session resumed in a second rollout that copies the first request.
        std::fs::write(codex_dir.join("2026/11/05/rollout-b.jsonl"), format!("{}\n", CODEX_LINES.join("\n"))).unwrap();
        let claude_line = |id: &str| {
            format!(
                r#"{{"type":"assistant","timestamp":"2026-11-05T11:00:00.000Z","sessionId":"c-1","requestId":"req_{id}","message":{{"id":"msg_{id}","model":"claude-opus-5-5","usage":{{"input_tokens":10,"cache_read_input_tokens":100,"cache_creation_input_tokens":0,"output_tokens":20}}}}}}"#
            )
        };
        // Two blocks of one message, and a copy in a forked transcript.
        std::fs::write(claude_dir.join("vault/c-1.jsonl"), format!("{}\n{}\n", claude_line("1"), claude_line("1"))).unwrap();
        std::fs::write(claude_dir.join("vault/c-2.jsonl"), format!("{}\n{}\n", claude_line("1"), claude_line("2"))).unwrap();
        let dirs = Dirs { codex: Some(codex_dir.clone()), claude: Some(claude_dir) };
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-05T12:00:00Z").unwrap().timestamp_millis();
        let window = Window::new(7, now, &chat_model::usage::aggregate::utc_day);
        let mut scanner = Scanner::new(&support, dirs.clone());
        let snapshot = scanner.scan(&window, now, false);
        let tokens = |s: &Snapshot, p: Provider| s.buckets.iter().filter(|b| b.provider == Some(p)).map(|b| b.totals.total()).sum::<i64>();
        assert_eq!((tokens(&snapshot, Provider::Codex), tokens(&snapshot, Provider::Claude)), (110, 260));
        assert_eq!(
            snapshot.sources.iter().map(|s| (s.read_files, s.scanned_files, s.sessions)).collect::<Vec<_>>(),
            [(2, 2, 1), (2, 2, 1)]
        );
        // A new scanner reads the saved cache: nothing is read again.
        let mut warm = Scanner::new(&support, dirs.clone());
        let again = warm.scan(&window, now, false);
        assert_eq!((again.sources[0].read_files, again.sources[1].read_files, tokens(&again, Provider::Codex)), (0, 0, 110));
        // A grown rollout: only it is read, from where it stopped.
        std::fs::OpenOptions::new().append(true).open(&rollout).unwrap().write_all(format!("{}\n", second_request()).as_bytes()).unwrap();
        let grown = warm.scan(&window, now, false);
        assert_eq!((grown.sources[0].read_files, grown.sources[1].read_files, tokens(&grown, Provider::Codex)), (1, 0, 165));
        // A deleted transcript still counts from the cache.
        std::fs::remove_file(&rollout).unwrap();
        let deleted = warm.scan(&window, now, false);
        assert_eq!(tokens(&deleted, Provider::Codex), 165);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hidden_runs_never_name_the_real_folders() {
        // The test binary isn't hidden by itself; the rule is in `from_env`'s first branch.
        let dirs = Dirs { codex: None, claude: None };
        let mut scanner = Scanner::new(&scratch("hidden"), dirs);
        let now = 1_800_000_000_000;
        let snapshot = scanner.scan(&Window::new(30, now, &local_day), now, false);
        assert!(snapshot.buckets.is_empty() && snapshot.sources.iter().all(|s| s.status == SourceStatus::Missing));
    }
}
