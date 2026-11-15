//! Cookies from a Firefox-family profile: persistent ones from
//! `cookies.sqlite`, session ones from the saved session.
//!
//! **`cookies.sqlite`'s `moz_cookies`** (checked against Zen 1.x / Firefox
//! 14x, `user_version` 17): `name, value, host, path, expiry, lastAccessed,
//! creationTime, updateTime, isSecure, isHttpOnly, sameSite, schemeMap,
//! isPartitionedAttributeSet, originAttributes`.
//! - *Times:* `creationTime`, `lastAccessed` and `updateTime` are PRTime
//!   (µs). `expiry` was seconds until schema 16 and is milliseconds since
//!   (Firefox 13x); every cookie in a version 17 database is above 10^11, a
//!   value no seconds expiry can have (the year 5138), so each value is read
//!   by its size and both schemas work.
//! - *SameSite:* `sameSite` 0 None, 1 Lax, 2 Strict, 256 unset (version 17;
//!   no `rawSameSite`). Older schemas had `rawSameSite`, what the header
//!   said, beside the effective `sameSite`; there, raw 0 is unset or None,
//!   indistinguishable. Chromium refuses `SameSite=None` without `Secure`,
//!   which Firefox keeps; such cookies (and the ambiguous ones that aren't
//!   secure) come over unspecified, Chromium's Lax-by-default.
//! - *`schemeMap`:* bits http 1, https 2, file 4: https alone is a secure
//!   source scheme, http alone a non-secure one.
//! - *Domain:* `host` has a leading dot for domain cookies, none for
//!   host-only ones: Chromium's convention too.
//! - *`originAttributes`:* `^key=value&…`, values percent-encoded. Only the
//!   default context comes over: containers (`userContextId`), private
//!   windows (`privateBrowsingId`), first-party isolation
//!   (`firstPartyDomain`) and GeckoView contexts are left out and counted.
//!   `partitionKey=(scheme,site[,port][,f])` partitions a cookie under a
//!   top-level site: CHIPS cookies (`isPartitionedAttributeSet`, which must
//!   be secure) keep their partition in Chromium; others are Firefox's
//!   Total Cookie Protection keeping a third-party cookie per site, which
//!   Chromium doesn't do, so they are left out (counted) rather than turned
//!   into cross-site cookies.
//!
//! **Session cookies** aren't in `cookies.sqlite`: Firefox keeps them in
//! memory and in the saved session's `cookies` list (`recovery.jsonlz4`
//! while it runs), as `{ host, name, value, path, secure, httponly,
//! sameSite, schemeMap, originAttributes: {…}, isPartitioned }` with no
//! times. Many sign-ins are session cookies. They come over as session
//! cookies (the engine keeps those across restarts, as Zen does).
//! `isPartitioned` doesn't say whether a partitioned one is CHIPS, so
//! partitioned session cookies are left out (counted). A cookie in both
//! (the same name, host, path and partition) is taken from the database.

use super::super::cookies::{Cookie, CookieStore, CookieWrite, Partition, SameSite, SourceScheme};
use super::super::{DataKind, Family, ImportContext, ImportError, Importer, Outcome, Probe, SourceProfile};
use super::{count_label, session};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;

/// Cookies per batch written to the store.
const BATCH: usize = 500;

/// Why a source cookie isn't imported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    /// In a container (`userContextId`).
    pub containers: u64,
    /// From a private window.
    pub private: u64,
    /// Partitioned per top-level site without being CHIPS (Total Cookie Protection).
    pub partitioned: u64,
    /// First-party isolation or another context Chromium has no counterpart for.
    pub other_contexts: u64,
    /// No host, or a scheme other than http(s).
    pub unusable: u64,
}

impl std::ops::AddAssign for Skipped {
    fn add_assign(&mut self, other: Self) {
        self.containers += other.containers;
        self.private += other.private;
        self.partitioned += other.partitioned;
        self.other_contexts += other.other_contexts;
        self.unusable += other.unusable;
    }
}

impl Skipped {
    pub fn total(&self) -> u64 {
        self.containers + self.private + self.partitioned + self.other_contexts + self.unusable
    }
}

/// A source profile's cookies, ready for a store.
#[derive(Debug, Default)]
pub struct SourceCookies {
    /// Every importable cookie, database first, one per key.
    pub cookies: Vec<Cookie>,
    /// Of `cookies`, how many are session cookies from the saved session.
    pub from_session: u64,
    pub skipped: Skipped,
}

/// `originAttributes`, as far as the import needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Attributes {
    user_context_id: u64,
    private_browsing_id: u64,
    first_party_domain: String,
    gecko_view_session: String,
    partition_key: String,
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The database's suffix form: empty, or `^key=value&key=value`.
fn parse_suffix(suffix: &str) -> Attributes {
    let mut attributes = Attributes::default();
    for pair in suffix.trim_start_matches('^').split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = percent_decode(value);
        match key {
            "userContextId" => attributes.user_context_id = value.parse().unwrap_or(1),
            "privateBrowsingId" => attributes.private_browsing_id = value.parse().unwrap_or(1),
            "firstPartyDomain" => attributes.first_party_domain = value,
            "geckoViewSessionContextId" => attributes.gecko_view_session = value,
            "partitionKey" => attributes.partition_key = value,
            // inIsolatedMozBrowser and the like: not a context of their own.
            _ => {}
        }
    }
    attributes
}

/// The saved session's object form.
fn parse_object(value: Option<&Value>) -> Attributes {
    let Some(value) = value else { return Attributes::default() };
    let number = |key: &str| value.get(key).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0);
    let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    Attributes {
        user_context_id: number("userContextId"),
        private_browsing_id: number("privateBrowsingId"),
        first_party_domain: text("firstPartyDomain"),
        gecko_view_session: text("geckoViewSessionContextId"),
        partition_key: text("partitionKey"),
    }
}

/// `(https,example.com)`, `(https,example.com,8443)`, `(https,example.com,f)`:
/// the partition's top-level site and whether it had a cross-site ancestor.
fn parse_partition_key(key: &str) -> Option<Partition> {
    let inner = key.strip_prefix('(')?.strip_suffix(')')?;
    let mut parts = inner.split(',');
    let scheme = parts.next()?;
    let site = parts.next()?;
    if !matches!(scheme, "http" | "https") || site.is_empty() {
        return None;
    }
    let mut cross_site_ancestor = false;
    for part in parts {
        match part {
            "f" => cross_site_ancestor = true,
            port if port.parse::<u16>().is_ok() => {}
            _ => return None,
        }
    }
    Some(Partition { top_level_site: format!("{scheme}://{site}"), cross_site_ancestor })
}

enum Context {
    Default,
    Partitioned(Partition),
}

/// Where a cookie belongs, or why it's left out (counted in `skipped`).
fn context(attributes: &Attributes, chips: bool, secure: bool, skipped: &mut Skipped) -> Option<Context> {
    if attributes.private_browsing_id != 0 {
        skipped.private += 1;
        return None;
    }
    if attributes.user_context_id != 0 {
        skipped.containers += 1;
        return None;
    }
    if !attributes.first_party_domain.is_empty() || !attributes.gecko_view_session.is_empty() {
        skipped.other_contexts += 1;
        return None;
    }
    if attributes.partition_key.is_empty() {
        return Some(Context::Default);
    }
    match parse_partition_key(&attributes.partition_key) {
        Some(partition) if chips && secure => Some(Context::Partitioned(partition)),
        _ => {
            skipped.partitioned += 1;
            None
        }
    }
}

/// `sameSite` (and an older schema's `rawSameSite`) to Chromium's SameSite.
fn same_site(effective: Option<i64>, raw: Option<i64>, secure: bool) -> SameSite {
    let none = if secure { SameSite::None } else { SameSite::Unspecified };
    match raw {
        Some(1) => SameSite::Lax,
        Some(2) => SameSite::Strict,
        // Unset or None: Firefox didn't tell them apart here. Lax by default
        // made the effective value Lax, so that one was unset.
        Some(0) => {
            if effective == Some(0) {
                none
            } else {
                SameSite::Unspecified
            }
        }
        Some(_) => SameSite::Unspecified,
        None => match effective {
            Some(0) => none,
            Some(1) => SameSite::Lax,
            Some(2) => SameSite::Strict,
            // 256: unset.
            _ => SameSite::Unspecified,
        },
    }
}

fn source_scheme(scheme_map: i64) -> SourceScheme {
    match scheme_map & 3 {
        1 => SourceScheme::NonSecure,
        2 => SourceScheme::Secure,
        _ => SourceScheme::Unset,
    }
}

/// `expiry` to µs: milliseconds in schema 16 and later, seconds before
/// (module docs). Saturates: Firefox's "never" is the largest 64-bit value.
pub fn expiry_us(expiry: i64) -> i64 {
    if expiry <= 0 {
        // Expired long ago (0 would read as a session cookie).
        1
    } else if expiry > 100_000_000_000 {
        expiry.saturating_mul(1000)
    } else {
        expiry.saturating_mul(1_000_000)
    }
}

fn usable_host(host: &str) -> bool {
    let bare = host.trim_start_matches('.');
    !bare.is_empty() && !bare.contains('/') && !bare.contains(' ')
}

fn columns(connection: &Connection) -> rusqlite::Result<HashSet<String>> {
    let mut statement = connection.prepare("SELECT name FROM pragma_table_info('moz_cookies')")?;
    let names = statement.query_map([], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<HashSet<String>>>()?;
    Ok(names)
}

/// The persistent cookies in a copy of `cookies.sqlite`.
pub fn read_database(connection: &Connection) -> rusqlite::Result<(Vec<Cookie>, Skipped)> {
    let columns = columns(connection)?;
    if columns.is_empty() {
        return Ok((Vec::new(), Skipped::default()));
    }
    let optional = |name: &str| if columns.contains(name) { name.to_owned() } else { "NULL".to_owned() };
    let sql = format!(
        "SELECT name, value, host, path, expiry, lastAccessed, creationTime, isSecure, isHttpOnly, {}, {}, {}, {}, {}, {} FROM moz_cookies",
        optional("sameSite"),
        optional("rawSameSite"),
        optional("schemeMap"),
        optional("isPartitionedAttributeSet"),
        optional("originAttributes"),
        optional("updateTime"),
    );
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query([])?;
    let mut cookies = Vec::new();
    let mut skipped = Skipped::default();
    while let Some(row) = rows.next()? {
        let host: String = row.get::<_, Option<String>>(2)?.unwrap_or_default();
        let secure = row.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0;
        let attributes = parse_suffix(&row.get::<_, Option<String>>(13)?.unwrap_or_default());
        let chips = row.get::<_, Option<i64>>(12)?.unwrap_or(0) != 0;
        let Some(context) = context(&attributes, chips, secure, &mut skipped) else { continue };
        if !usable_host(&host) {
            skipped.unusable += 1;
            continue;
        }
        let creation_us = row.get::<_, Option<i64>>(6)?.unwrap_or(0);
        let path = row.get::<_, Option<String>>(3)?.filter(|p| !p.is_empty()).unwrap_or_else(|| "/".into());
        cookies.push(Cookie {
            name: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
            value: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            domain: host,
            path,
            creation_us,
            expiry_us: expiry_us(row.get::<_, Option<i64>>(4)?.unwrap_or(0)),
            last_access_us: row.get::<_, Option<i64>>(5)?.unwrap_or(0),
            last_update_us: row.get::<_, Option<i64>>(14)?.filter(|t| *t > 0).unwrap_or(creation_us),
            secure,
            http_only: row.get::<_, Option<i64>>(8)?.unwrap_or(0) != 0,
            same_site: same_site(row.get(9)?, row.get(10)?, secure),
            source_scheme: source_scheme(row.get::<_, Option<i64>>(11)?.unwrap_or(0)),
            partition: match context {
                Context::Default => None,
                Context::Partitioned(partition) => Some(partition),
            },
        });
    }
    Ok((cookies, skipped))
}

/// The session cookies in a parsed saved session.
pub fn read_session(session: &Value) -> (Vec<Cookie>, Skipped) {
    let mut cookies = Vec::new();
    let mut skipped = Skipped::default();
    for value in session.get("cookies").and_then(Value::as_array).into_iter().flatten() {
        let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
        let flag = |key: &str| value.get(key).and_then(Value::as_bool).unwrap_or(false);
        let secure = flag("secure");
        let attributes = parse_object(value.get("originAttributes"));
        // `isPartitioned` doesn't say CHIPS (module docs): never treat as such.
        let Some(Context::Default) = context(&attributes, false, secure, &mut skipped) else { continue };
        let host = text("host");
        if !usable_host(&host) {
            skipped.unusable += 1;
            continue;
        }
        let path = Some(text("path")).filter(|p| !p.is_empty()).unwrap_or_else(|| "/".into());
        cookies.push(Cookie {
            name: text("name"),
            value: text("value"),
            domain: host,
            path,
            creation_us: 0,
            expiry_us: 0,
            last_access_us: 0,
            last_update_us: 0,
            secure,
            http_only: flag("httponly"),
            same_site: same_site(value.get("sameSite").and_then(Value::as_i64), None, secure),
            source_scheme: source_scheme(value.get("schemeMap").and_then(Value::as_i64).unwrap_or(0)),
            partition: None,
        });
    }
    (cookies, skipped)
}

/// Database cookies, then session cookies whose key the database lacks;
/// within each, the last of a key wins. Returns how many came from the
/// session.
pub fn merge(database: Vec<Cookie>, session: Vec<Cookie>) -> (Vec<Cookie>, u64) {
    let mut index = std::collections::HashMap::new();
    let mut out: Vec<Cookie> = Vec::with_capacity(database.len() + session.len());
    for cookie in database {
        match index.get(&cookie.key()) {
            Some(&at) => out[at] = cookie,
            None => {
                index.insert(cookie.key(), out.len());
                out.push(cookie);
            }
        }
    }
    let from_database = out.len();
    for cookie in session {
        match index.get(&cookie.key()) {
            Some(&at) if at < from_database => {}
            Some(&at) => out[at] = cookie,
            None => {
                index.insert(cookie.key(), out.len());
                out.push(cookie);
            }
        }
    }
    let from_session = (out.len() - from_database) as u64;
    (out, from_session)
}

/// The newest readable saved session that has a `cookies` list.
fn newest_session(cx: &ImportContext<'_>) -> Result<Option<Value>, ImportError> {
    let mut best: Option<Value> = None;
    for file in session::SESSION_FILES {
        let Some(path) = cx.file(file)? else { continue };
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(text) = session::decode_mozlz4(&bytes) else { continue };
        let Ok(value) = serde_json::from_slice::<Value>(&text) else { continue };
        if value.get("cookies").is_none() {
            continue;
        }
        if best.as_ref().is_none_or(|b| session::collected(&value) > session::collected(b)) {
            best = Some(value);
        }
    }
    Ok(best)
}

/// Reads a profile's cookies from private copies.
pub fn read(cx: &ImportContext<'_>) -> Result<Option<SourceCookies>, ImportError> {
    let database = cx.sqlite("cookies.sqlite")?;
    let session = newest_session(cx)?;
    if database.is_none() && session.is_none() {
        return Ok(None);
    }
    let mut skipped = Skipped::default();
    let persistent = match &database {
        Some(connection) => {
            let (cookies, skip) = read_database(connection)?;
            skipped += skip;
            cookies
        }
        None => Vec::new(),
    };
    drop(database);
    let session_cookies = match &session {
        Some(value) => {
            let (cookies, skip) = read_session(value);
            skipped += skip;
            cookies
        }
        None => Vec::new(),
    };
    let (cookies, from_session) = merge(persistent, session_cookies);
    Ok(Some(SourceCookies { cookies, from_session, skipped }))
}

/// Cookies into the engine's profile (or any [`CookieStore`]).
pub struct CookiesImporter {
    store: Arc<dyn CookieStore>,
}

impl CookiesImporter {
    pub fn new(store: Arc<dyn CookieStore>) -> Self {
        CookiesImporter { store }
    }
}

impl Importer for CookiesImporter {
    fn kind(&self) -> DataKind {
        DataKind::Cookies
    }

    fn family(&self) -> Family {
        Family::Firefox
    }

    fn probe(&self, profile: &SourceProfile) -> Probe {
        if let Err(reason) = self.store.ready() {
            return Probe::Unavailable(reason);
        }
        // What an import would bring, from fresh copies (a few thousand rows
        // and one session file: cheap).
        let snapshots = super::super::snapshot::Snapshots::new();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let cx = ImportContext::for_test(profile, DataKind::Cookies, &snapshots, &cancel);
        match read(&cx) {
            Ok(Some(source)) if !source.cookies.is_empty() => {
                Probe::Available { detail: Some(count_label(source.cookies.len() as u64, "cookie", "cookies")) }
            }
            Ok(_) => Probe::Unavailable("No cookies".into()),
            Err(error) => Probe::Unavailable(error.to_string()),
        }
    }

    fn import(&self, cx: &ImportContext<'_>) -> Result<Outcome, ImportError> {
        self.store.ready().map_err(ImportError::Destination)?;
        let source = read(cx)?.ok_or_else(|| ImportError::Source("no cookies.sqlite or saved session in this profile".into()))?;
        let total = source.cookies.len() as u64;
        cx.progress(0, Some(total));
        let mut written = CookieWrite::default();
        let mut done = 0u64;
        for batch in source.cookies.chunks(BATCH) {
            cx.check_cancelled()?;
            written += self.store.write(batch).map_err(ImportError::Destination)?;
            done += batch.len() as u64;
            cx.progress(done, Some(total));
        }
        Ok(outcome(&source, &written))
    }
}

/// The report: counts only.
fn outcome(source: &SourceCookies, written: &CookieWrite) -> Outcome {
    let skipped = source.skipped;
    let mut notes = Vec::new();
    let mut note = |n: u64, text: &str| {
        if n > 0 {
            notes.push(format!("{} {text}", count_label(n, "cookie", "cookies")));
        }
    };
    note(source.from_session, "from the open session (session cookies)");
    note(written.unchanged, "already here");
    note(written.kept_newer, "set more recently here, kept");
    note(skipped.containers, "in containers, left out");
    note(skipped.private, "from private windows, left out");
    note(skipped.partitioned, "kept per site by Zen’s tracking protection (third-party), left out");
    note(skipped.other_contexts, "in isolated contexts, left out");
    note(skipped.unusable + written.invalid, "Chromium can’t store, left out");
    note(written.expired, "expired, left out");
    note(written.refused, "refused by the cookie store");
    Outcome {
        added: written.added,
        updated: written.updated,
        skipped: written.unchanged + written.kept_newer + written.expired + written.invalid + written.refused + skipped.total(),
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::import::{Decline, ImportRequest, Registry};
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    /// A cookie store keyed as Chromium's is, with its rules for
    /// unchanged and newer cookies.
    type Key = (String, String, String, Option<Partition>);

    #[derive(Default)]
    struct MapStore {
        cookies: Mutex<HashMap<Key, Cookie>>,
        batches: Mutex<usize>,
    }

    impl CookieStore for MapStore {
        fn ready(&self) -> Result<(), String> {
            Ok(())
        }
        fn write(&self, cookies: &[Cookie]) -> Result<CookieWrite, String> {
            *self.batches.lock().unwrap() += 1;
            let mut map = self.cookies.lock().unwrap();
            let mut write = CookieWrite::default();
            for cookie in cookies {
                match map.get(&cookie.key()) {
                    Some(here) if here == cookie => write.unchanged += 1,
                    Some(here) if here.last_update_us > cookie.last_update_us && cookie.last_update_us != 0 => write.kept_newer += 1,
                    Some(_) => {
                        write.updated += 1;
                        map.insert(cookie.key(), cookie.clone());
                    }
                    None => {
                        write.added += 1;
                        map.insert(cookie.key(), cookie.clone());
                    }
                }
            }
            Ok(write)
        }
    }

    fn setup() -> (tempfile::TempDir, SourceProfile) {
        let home = tempfile::tempdir().unwrap();
        let profile_dir = fixtures::write_zen_install(home.path()).unwrap();
        fixtures::write_web_data(&profile_dir, fixtures::NOW_MS, "https://app.example.test").unwrap();
        let profile = crate::import::discover(home.path()).into_iter().find(|p| p.browser.id == "zen").unwrap();
        (home, profile)
    }

    fn read_fixture(profile: &SourceProfile) -> SourceCookies {
        let snapshots = crate::import::snapshot::Snapshots::new();
        let cancel = AtomicBool::new(false);
        let cx = ImportContext::for_test(profile, DataKind::Cookies, &snapshots, &cancel);
        read(&cx).unwrap().unwrap()
    }

    fn find<'a>(cookies: &'a [Cookie], name: &str) -> Option<&'a Cookie> {
        cookies.iter().find(|c| c.name == name)
    }

    #[test]
    fn maps_the_fields() {
        let (_home, profile) = setup();
        let source = read_fixture(&profile);
        let cookies = &source.cookies;

        let plain = find(cookies, "nl_plain").unwrap();
        assert_eq!(plain.domain, "app.example.test", "host-only keeps its host");
        assert_eq!(plain.path, "/");
        assert_eq!(plain.same_site, SameSite::Unspecified, "256 is unset");
        assert_eq!(plain.source_scheme, SourceScheme::NonSecure);
        assert_eq!(plain.creation_us, fixtures::NOW_MS * 1000 - 86_400_000_000);
        assert_eq!(plain.last_access_us, fixtures::NOW_MS * 1000 - 3_600_000_000);
        assert_eq!(plain.last_update_us, fixtures::NOW_MS * 1000 - 7_200_000_000, "updateTime");
        assert_eq!(plain.expiry_us, (fixtures::NOW_MS + 30 * 86_400_000) * 1000, "milliseconds (schema 17)");
        assert!(!plain.secure && !plain.http_only && plain.partition.is_none());

        let http = find(cookies, "nl_http").unwrap();
        assert_eq!(http.domain, ".example.test", "a domain cookie keeps its dot");
        assert!(http.http_only);
        assert_eq!(http.same_site, SameSite::Lax);

        let secure = find(cookies, "nl_secure").unwrap();
        assert!(secure.secure);
        assert_eq!((secure.same_site, secure.source_scheme), (SameSite::None, SourceScheme::Secure));
        assert_eq!(find(cookies, "nl_strict").unwrap().same_site, SameSite::Strict);
        assert_eq!(find(cookies, "nl_none_insecure").unwrap().same_site, SameSite::Unspecified, "Chromium refuses None without Secure");
        assert_eq!(find(cookies, "nl_path").unwrap().path, "/private");

        let chips = find(cookies, "nl_chips").unwrap();
        assert_eq!(chips.partition, Some(Partition { top_level_site: "https://top.example.test".into(), cross_site_ancestor: false }));
        let aba = find(cookies, "nl_chips_aba").unwrap();
        assert_eq!(aba.partition, Some(Partition { top_level_site: "https://top.example.test".into(), cross_site_ancestor: true }));

        // Left out: containers, private windows, Total Cookie Protection's
        // partitions (not CHIPS), first-party isolation, file: cookies.
        for name in ["nl_container", "nl_private", "nl_tcp", "nl_fpi", "nl_file", "nl_session_container", "nl_session_partitioned"] {
            assert!(find(cookies, name).is_none(), "{name} is left out");
        }
        assert_eq!(source.skipped, Skipped { containers: 2, private: 1, partitioned: 2, other_contexts: 1, unusable: 1 });

        // Session cookies from the saved session, the database's copy winning.
        let session = find(cookies, "nl_session").unwrap();
        assert!(session.is_session() && session.http_only && session.secure);
        assert_eq!(session.domain, ".example.test");
        assert_eq!(find(cookies, "nl_both").unwrap().value, "from-database");
        assert_eq!(cookies.iter().filter(|c| c.name == "nl_both").count(), 1);
        assert_eq!(source.from_session, 2);
        assert_eq!(cookies.len(), fixtures::IMPORTED_COOKIES);
    }

    #[test]
    fn reads_seconds_and_raw_same_site_from_an_old_schema() {
        let dir = tempfile::tempdir().unwrap();
        let connection = Connection::open(dir.path().join("cookies.sqlite")).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, baseDomain TEXT, originAttributes TEXT NOT NULL DEFAULT '', name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, lastAccessed INTEGER, creationTime INTEGER, isSecure INTEGER, isHttpOnly INTEGER, inBrowserElement INTEGER DEFAULT 0, sameSite INTEGER DEFAULT 0, rawSameSite INTEGER DEFAULT 0, schemeMap INTEGER DEFAULT 0);
                 PRAGMA user_version = 12;
                 INSERT INTO moz_cookies (name, value, host, path, expiry, lastAccessed, creationTime, isSecure, isHttpOnly, sameSite, rawSameSite, schemeMap) VALUES
                   ('unset', 'v', 'old.example', '/', 1800000000, 1700000000000000, 1700000000000000, 0, 0, 1, 0, 2),
                   ('none', 'v', 'old.example', '/', 1800000000, 1700000000000000, 1700000000000000, 1, 0, 0, 0, 2),
                   ('lax', 'v', 'old.example', '/', 1800000000, 1700000000000000, 1700000000000000, 1, 0, 1, 1, 2);",
            )
            .unwrap();
        let (cookies, _) = read_database(&connection).unwrap();
        assert_eq!(cookies[0].expiry_us, 1_800_000_000_000_000, "seconds before schema 16");
        assert_eq!(cookies[0].last_update_us, 1_700_000_000_000_000, "no updateTime: its creation");
        assert_eq!(cookies.iter().map(|c| c.same_site).collect::<Vec<_>>(), [SameSite::Unspecified, SameSite::None, SameSite::Lax]);
    }

    #[test]
    fn parses_partition_keys_and_attributes() {
        assert_eq!(
            parse_partition_key("(https,example.com,8443,f)"),
            Some(Partition { top_level_site: "https://example.com".into(), cross_site_ancestor: true })
        );
        assert_eq!(parse_partition_key("(file,)"), None);
        assert_eq!(parse_partition_key("(resource,x)"), None);
        let attributes = parse_suffix("^partitionKey=%28https%2Cexample.com%29&userContextId=3");
        assert_eq!((attributes.partition_key.as_str(), attributes.user_context_id), ("(https,example.com)", 3));
        assert_eq!(expiry_us(1_800_000_000), 1_800_000_000_000_000);
        assert_eq!(expiry_us(1_800_000_000_000), 1_800_000_000_000_000);
        assert_eq!(expiry_us(i64::MAX), i64::MAX, "never saturates");
    }

    #[test]
    fn imports_once_and_again_adds_nothing() {
        let (_home, profile) = setup();
        let store = Arc::new(MapStore::default());
        let mut registry = Registry::new();
        registry.register(Arc::new(CookiesImporter::new(store.clone())));
        assert_eq!(
            registry.available(&profile),
            [(DataKind::Cookies, Probe::Available { detail: Some(format!("{} cookies", fixtures::IMPORTED_COOKIES)) })]
        );
        let before = std::fs::read(profile.path.join("cookies.sqlite")).unwrap();
        let request = ImportRequest { profile: profile.clone(), kinds: vec![DataKind::Cookies] };
        let report = registry.run(&request, &|_| {}, &AtomicBool::new(false), &Decline);
        assert_eq!(std::fs::read(profile.path.join("cookies.sqlite")).unwrap(), before, "the source is never written");
        let first = report.kinds[0].result.clone().unwrap();
        assert_eq!(first.added, fixtures::IMPORTED_COOKIES as u64);
        assert_eq!(first.skipped, 7, "the left-out ones");
        assert!(first.notes.iter().any(|n| n == "2 cookies from the open session (session cookies)"), "{:?}", first.notes);
        assert!(first.notes.iter().any(|n| n.starts_with("2 cookies kept per site")), "{:?}", first.notes);
        let stored = store.cookies.lock().unwrap().len();

        let again = registry.run(&request, &|_| {}, &AtomicBool::new(false), &Decline).kinds[0].result.clone().unwrap();
        assert_eq!((again.added, again.updated), (0, 0));
        assert_eq!(again.skipped, 7 + fixtures::IMPORTED_COOKIES as u64);
        assert!(again.notes.iter().any(|n| n == &format!("{} cookies already here", fixtures::IMPORTED_COOKIES)), "{:?}", again.notes);
        assert_eq!(store.cookies.lock().unwrap().len(), stored, "nothing doubled");
    }

    #[test]
    fn a_cookie_set_here_since_is_kept() {
        let (_home, profile) = setup();
        let store = Arc::new(MapStore::default());
        let mut newer = read_fixture(&profile).cookies.into_iter().find(|c| c.name == "nl_plain").unwrap();
        newer.value = "signed-in-here".into();
        newer.last_update_us = fixtures::NOW_MS * 1000;
        store.write(&[newer]).unwrap();
        let mut registry = Registry::new();
        registry.register(Arc::new(CookiesImporter::new(store.clone())));
        let request = ImportRequest { profile, kinds: vec![DataKind::Cookies] };
        let outcome = registry.run(&request, &|_| {}, &AtomicBool::new(false), &Decline).kinds[0].result.clone().unwrap();
        assert!(outcome.notes.iter().any(|n| n == "1 cookie set more recently here, kept"), "{:?}", outcome.notes);
        let map = store.cookies.lock().unwrap();
        assert_eq!(map.values().find(|c| c.name == "nl_plain").unwrap().value, "signed-in-here");
    }

    #[test]
    fn cancelling_writes_no_further_batch() {
        let (_home, profile) = setup();
        let store = Arc::new(MapStore::default());
        let mut registry = Registry::new();
        registry.register(Arc::new(CookiesImporter::new(store.clone())));
        let cancel = AtomicBool::new(false);
        let request = ImportRequest { profile, kinds: vec![DataKind::Cookies] };
        let report = registry.run(
            &request,
            &|event| {
                if let crate::import::ImportEvent::Progress { done: 0, .. } = event {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            },
            &cancel,
            &Decline,
        );
        assert!(report.cancelled);
        assert_eq!(*store.batches.lock().unwrap(), 0);
    }

    #[test]
    fn debug_leaves_values_out() {
        let (_home, profile) = setup();
        let cookie = read_fixture(&profile).cookies.into_iter().find(|c| c.name == "nl_http").unwrap();
        assert!(!format!("{cookie:?}").contains(&cookie.value));
    }
}
