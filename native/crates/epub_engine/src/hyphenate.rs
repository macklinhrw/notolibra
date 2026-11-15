//! Automatic hyphenation (`hyphens: auto`), as Chromium on macOS does it.
//!
//! Chromium's macOS hyphenation is Core Foundation's
//! (`CFStringGetHyphenationLocationBeforeIndex`, Blink's `HyphenationCF`),
//! so the reader asks the same dictionary, with Blink's rules around it
//! (`Hyphenation::HyphenLocations`, `ShouldHyphenateWord`): words are the
//! text between line-break opportunities without trailing spaces; a word
//! needs 5 characters, at least 2 before and 2 after a hyphen; and English
//! words starting with a capital aren't hyphenated. Platforms without a
//! [`Dictionary`] don't hyphenate.
//!
//! Blitz (vendored, `native/vendor/blitz-dom`, "Notolibra patch") asks
//! [`hook`] where soft hyphens go in each inline formatting context's text
//! (and word joiners that end a word's hyphenation, below);
//! they are inserted into the laid-out text only, never the DOM, so DOM
//! positions and CFIs don't change. The vendored Parley takes a break after
//! one only when the hyphen fits, and `Chapter::paint` draws the hyphen.
//!
//! `hyphens` reaches the reader as `--sb-hyphens` ([`crate::css`]): Stylo's
//! Servo build doesn't parse the property itself.

use blitz_dom::hyphenation::Piece;
use std::cell::RefCell;
use std::collections::HashMap;

/// Blink's `hyphenate-limit-chars: auto`.
const MIN_WORD: usize = 5;
const MIN_PREFIX: usize = 2;
const MIN_SUFFIX: usize = 2;

/// Where a dictionary would hyphenate.
pub trait Dictionary {
    /// Whether `locale` can be hyphenated.
    fn available(&mut self, locale: &str) -> bool;
    /// The last hyphenation point before UTF-16 index `before` in `word`
    /// (a UTF-16 index), if any.
    fn last_before(&mut self, locale: &str, word: &[u16], before: usize) -> Option<usize>;
}

/// The hyphenation points of `word` (UTF-16 indices, ascending), with
/// Blink's limits.
pub fn locations(dictionary: &mut dyn Dictionary, locale: &str, word: &str) -> Vec<usize> {
    let units: Vec<u16> = word.encode_utf16().collect();
    if units.len() < MIN_WORD || !dictionary.available(locale) {
        return Vec::new();
    }
    // `ShouldHyphenateWord`: Blink leaves capitalized English words whole.
    let english = locale.get(..2).is_some_and(|prefix| prefix.eq_ignore_ascii_case("en"));
    if english && word.chars().next().is_some_and(char::is_uppercase) {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut before = units.len() - MIN_SUFFIX + 1;
    while let Some(at) = dictionary.last_before(locale, &units, before) {
        if at < MIN_PREFIX || at >= before {
            break;
        }
        found.push(at);
        before = at;
    }
    found.reverse();
    found
}

#[cfg(target_os = "macos")]
mod core_foundation {
    use std::collections::HashMap;
    use std::ffi::c_void;

    type CFTypeRef = *const c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CFRange {
        location: isize,
        length: isize,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCharacters(allocator: CFTypeRef, chars: *const u16, length: isize) -> CFTypeRef;
        fn CFLocaleCreate(allocator: CFTypeRef, identifier: CFTypeRef) -> CFTypeRef;
        fn CFStringIsHyphenationAvailableForLocale(locale: CFTypeRef) -> u8;
        fn CFStringGetHyphenationLocationBeforeIndex(
            string: CFTypeRef,
            location: isize,
            limit: CFRange,
            options: usize,
            locale: CFTypeRef,
            character: *mut u32,
        ) -> isize;
        fn CFRelease(cf: CFTypeRef);
    }

    /// Core Foundation's hyphenation, with one locale object per language
    /// (kept for the thread's life) and the word string of the last call.
    #[derive(Default)]
    pub struct CoreFoundation {
        locales: HashMap<String, Option<usize>>,
        word: Option<(Vec<u16>, usize)>,
    }

    impl CoreFoundation {
        fn locale(&mut self, locale: &str) -> Option<CFTypeRef> {
            if let Some(known) = self.locales.get(locale) {
                return known.map(|pointer| pointer as CFTypeRef);
            }
            let units: Vec<u16> = locale.encode_utf16().collect();
            // SAFETY: plain Core Foundation calls with owned arguments;
            // the identifier string is released after use, the locale kept.
            let created = unsafe {
                let identifier = CFStringCreateWithCharacters(std::ptr::null(), units.as_ptr(), units.len() as isize);
                if identifier.is_null() {
                    None
                } else {
                    let object = CFLocaleCreate(std::ptr::null(), identifier);
                    CFRelease(identifier);
                    if object.is_null() {
                        None
                    } else if CFStringIsHyphenationAvailableForLocale(object) == 0 {
                        CFRelease(object);
                        None
                    } else {
                        Some(object as usize)
                    }
                }
            };
            self.locales.insert(locale.to_owned(), created);
            created.map(|pointer| pointer as CFTypeRef)
        }

        fn string(&mut self, word: &[u16]) -> CFTypeRef {
            if let Some((units, string)) = &self.word
                && units == word
            {
                return *string as CFTypeRef;
            }
            if let Some((_, string)) = self.word.take() {
                // SAFETY: created below by this object and not shared.
                unsafe { CFRelease(string as CFTypeRef) };
            }
            // SAFETY: `word` outlives the call; the string is owned here.
            let string = unsafe { CFStringCreateWithCharacters(std::ptr::null(), word.as_ptr(), word.len() as isize) };
            if !string.is_null() {
                self.word = Some((word.to_vec(), string as usize));
            }
            string
        }
    }

    impl super::Dictionary for CoreFoundation {
        fn available(&mut self, locale: &str) -> bool {
            self.locale(locale).is_some()
        }

        fn last_before(&mut self, locale: &str, word: &[u16], before: usize) -> Option<usize> {
            let locale = self.locale(locale)?;
            let string = self.string(word);
            if string.is_null() {
                return None;
            }
            let limit = CFRange { location: 0, length: word.len() as isize };
            // SAFETY: valid string and locale; `before` is within the string.
            let at = unsafe {
                CFStringGetHyphenationLocationBeforeIndex(string, before.min(word.len()) as isize, limit, 0, locale, std::ptr::null_mut())
            };
            (at >= 0).then_some(at as usize)
        }
    }

    impl Drop for CoreFoundation {
        fn drop(&mut self) {
            // SAFETY: every pointer here was created by this object.
            unsafe {
                if let Some((_, string)) = self.word.take() {
                    CFRelease(string as CFTypeRef);
                }
                for pointer in self.locales.values().flatten() {
                    CFRelease(*pointer as CFTypeRef);
                }
            }
        }
    }
}

/// No dictionary: nothing is hyphenated.
#[derive(Default)]
pub struct NoDictionary;

impl Dictionary for NoDictionary {
    fn available(&mut self, _locale: &str) -> bool {
        false
    }
    fn last_before(&mut self, _locale: &str, _word: &[u16], _before: usize) -> Option<usize> {
        None
    }
}

#[cfg(target_os = "macos")]
type SystemDictionary = core_foundation::CoreFoundation;
#[cfg(not(target_os = "macos"))]
type SystemDictionary = NoDictionary;

// The dictionary, per thread (Core Foundation's locale objects stay with
// the thread that made them).
thread_local! {
    static DICTIONARY: RefCell<SystemDictionary> = RefCell::new(SystemDictionary::default());
}

/// Every hyphenation point of a bare word (no limits), by locale and word,
/// shared by all books: a book's words are mostly known after its first
/// sections, and a relayout reuses them all.
static WORDS: std::sync::RwLock<Option<HashMap<String, HashMap<String, Vec<u16>>>>> = std::sync::RwLock::new(None);

const CACHE_LIMIT: usize = 200_000;

/// Threads looking words up ahead of layout ([`warm`]).
const WARMERS: usize = 2;

fn bare_points(locale: &str, bare: &str) -> Vec<u16> {
    if let Some(found) = WORDS.read().unwrap().as_ref().and_then(|words| words.get(locale)).and_then(|words| words.get(bare)) {
        return found.clone();
    }
    let found = DICTIONARY.with(|dictionary| {
        let mut dictionary = dictionary.borrow_mut();
        let units: Vec<u16> = bare.encode_utf16().collect();
        let mut found = Vec::new();
        if dictionary.available(locale) {
            let mut before = units.len();
            while let Some(at) = dictionary.last_before(locale, &units, before) {
                if at == 0 || at >= before {
                    break;
                }
                found.push(at as u16);
                before = at;
            }
        }
        found.reverse();
        found
    });
    let mut words = WORDS.write().unwrap();
    let words = words.get_or_insert_with(HashMap::new);
    if words.values().map(HashMap::len).sum::<usize>() >= CACHE_LIMIT {
        words.clear();
    }
    words.entry(locale.to_owned()).or_default().insert(bare.to_owned(), found.clone());
    found
}

/// Looks words up ahead of layout, on two threads of their own (Core
/// Foundation serializes more), so the
/// layout's own lookups find them cached: a section's words are known
/// right after parsing, while Stylo styles it. Words a capitalised English
/// rule skips, or too short, aren't asked.
pub fn warm(locale: &str, words: Vec<String>) {
    use std::sync::mpsc::{Sender, channel};
    static POOL: std::sync::OnceLock<Vec<std::sync::Mutex<Sender<(String, Vec<String>)>>>> = std::sync::OnceLock::new();
    let pool = POOL.get_or_init(|| {
        (0..2)
            .map(|index| {
                let (sender, receiver) = channel::<(String, Vec<String>)>();
                let _ = std::thread::Builder::new().name(format!("epub-hyphens-{index}")).spawn(move || {
                    while let Ok((locale, words)) = receiver.recv() {
                        for word in words {
                            bare_points(&locale, &word);
                        }
                    }
                });
                std::sync::Mutex::new(sender)
            })
            .collect()
    });
    let english = locale.get(..2).is_some_and(|prefix| prefix.eq_ignore_ascii_case("en"));
    let fresh: Vec<String> = {
        let known = WORDS.read().unwrap();
        let known = known.as_ref().and_then(|words| words.get(locale));
        let mut seen = std::collections::HashSet::new();
        words
            .into_iter()
            .filter(|word| word.chars().count() >= MIN_WORD - 1 && !(english && word.chars().next().is_some_and(char::is_uppercase)))
            .filter(|word| known.is_none_or(|known| !known.contains_key(word)))
            .filter(|word| seen.insert(word.clone()))
            .collect()
    };
    if fresh.is_empty() {
        return;
    }
    // Interleaved, so each thread starts at the section's beginning.
    let mut parts: Vec<Vec<String>> = (0..WARMERS).map(|_| Vec::new()).collect();
    for (index, word) in fresh.into_iter().enumerate() {
        parts[index % WARMERS].push(word);
    }
    for (sender, part) in pool.iter().zip(parts) {
        if !part.is_empty() {
            let _ = sender.lock().unwrap().send((locale.to_owned(), part));
        }
    }
}

/// The words of a text as the cache keys them (letters, without the
/// punctuation around them; hyphens and dashes split words).
pub fn words_of(text: &str, out: &mut Vec<String>) {
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, '-' | '\u{2010}' | '\u{2013}' | '\u{2014}' | '/')) {
        let bare = word.trim_matches(|c: char| !c.is_alphabetic());
        if bare.chars().count() >= 2 {
            out.push(bare.to_owned());
        }
    }
}

/// [`locations`] through the shared cache: the dictionary is asked about
/// the word without its leading and trailing punctuation (Core
/// Foundation finds the same points either way), and Blink's limits apply
/// to the whole word.
fn cached_locations(locale: &str, word: &str) -> Vec<usize> {
    let length = word.encode_utf16().count();
    if length < MIN_WORD {
        return Vec::new();
    }
    let english = locale.get(..2).is_some_and(|prefix| prefix.eq_ignore_ascii_case("en"));
    if english && word.chars().next().is_some_and(char::is_uppercase) {
        return Vec::new();
    }
    let bare = word.trim_matches(|c: char| !c.is_alphabetic());
    if bare.chars().count() < 2 {
        return Vec::new();
    }
    let lead: usize = word[..word.len() - word.trim_start_matches(|c: char| !c.is_alphabetic()).len()].encode_utf16().count();
    bare_points(locale, bare).into_iter().map(|at| at as usize + lead).filter(|&at| at >= MIN_PREFIX && at + MIN_SUFFIX <= length).collect()
}

/// Installs [`hook`] in Blitz (once per process).
pub fn install() {
    blitz_dom::hyphenation::set_hook(hook);
    blitz_dom::hyphenation::set_pretty_hook(pretty);
}

/// Whether a block wraps `pretty` (`--sb-text-wrap`, [`crate::css`]).
fn pretty(style: &style::properties::ComputedValues) -> bool {
    let name = style::Atom::from("sb-text-wrap");
    style.custom_properties().inherited.get(&name).and_then(|value| value.as_universal()).is_some_and(|value| value.css.trim() == "pretty")
}

/// Whether a style asks for automatic hyphenation (`--sb-hyphens: auto`).
fn hyphens_auto(style: &style::properties::ComputedValues) -> bool {
    let name = style::Atom::from("sb-hyphens");
    style
        .custom_properties()
        .inherited
        .get(&name)
        .and_then(|value| value.as_universal())
        .is_some_and(|value| value.css.trim().eq_ignore_ascii_case("auto"))
}

fn locale_of(style: &style::properties::ComputedValues) -> String {
    let lang = style.get_font()._x_lang.0.to_string();
    if lang.is_empty() { "en".to_owned() } else { lang }
}

/// Blitz's hook: soft hyphens for each piece of an inline formatting
/// context's text.
pub fn hook(pieces: &[Piece<'_>]) -> Vec<Vec<(usize, char)>> {
    let mut out = vec![Vec::new(); pieces.len()];
    // `NOTOLIBRA_EPUB_NO_HYPHENS` turns it off, to measure its cost.
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *OFF.get_or_init(|| std::env::var_os("NOTOLIBRA_EPUB_NO_HYPHENS").is_some()) {
        return out;
    }
    let any = pieces.iter().any(|piece| piece.text.is_some() && piece.style.as_deref().is_some_and(hyphens_auto));
    if !any {
        return out;
    }
    let started = std::time::Instant::now();
    hyphenate_context(pieces, &mut out);
    HOOK_NANOS.fetch_add(started.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
    out
}

/// Time spent in [`hook`] (all threads), for measurements.
pub static HOOK_NANOS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Blink's `IsBreakableSpace` with other space separators
/// (`shaping_line_breaker.cc`).
fn is_space(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\n' || (c != '\u{A0}' && c != '\u{202F}' && c != '\u{2007}' && c.is_whitespace() && !c.is_control())
}

/// Hyphenates an inline formatting context's text as Blink's line breaker
/// sees it: one string, atomic inlines as U+FFFC, so a word may span
/// several pieces (word-beginning emphasis splits words).
fn hyphenate_context(pieces: &[Piece<'_>], out: &mut [Vec<(usize, char)>]) {
    let mut text = String::new();
    let mut starts = Vec::with_capacity(pieces.len());
    for piece in pieces {
        starts.push(text.len());
        text.push_str(piece.text.unwrap_or("\u{FFFC}"));
    }
    // Each piece's `hyphens` and language, once.
    let auto: Vec<bool> = pieces.iter().map(|piece| piece.text.is_some() && piece.style.as_deref().is_some_and(hyphens_auto)).collect();
    let locales: Vec<String> = pieces
        .iter()
        .zip(&auto)
        .map(|(piece, &auto)| if auto { piece.style.as_deref().map(locale_of).unwrap_or_default() } else { String::new() })
        .collect();
    let piece_at = |byte: usize| starts.partition_point(|&start| start <= byte).saturating_sub(1);
    // Blink's `ShouldHyphenate`: not the paragraph's last word, unless it's
    // its only word.
    let last_end = text.trim_end_matches(is_space).len();
    let segmenter = icu_segmenter::LineSegmenter::new_for_non_complex_scripts(Default::default());
    let mut word_start = 0;
    for end in segmenter.segment_str(&text).filter(|&end| end > 0) {
        let segment = &text[word_start..end];
        let start = word_start;
        word_start = end;
        let word = segment.trim_end_matches(is_space);
        if word.chars().count() < MIN_WORD {
            continue;
        }
        if start + word.len() == last_end && !text[..start].chars().all(is_space) {
            continue;
        }
        let piece = piece_at(start);
        if !auto[piece] {
            continue;
        }
        let found = cached_locations(&locales[piece], word);
        if found.is_empty() {
            continue;
        }
        // UTF-16 indices → byte offsets in the text.
        let (mut units, mut next) = (0, 0);
        for (byte, c) in word.char_indices() {
            while next < found.len() && found[next] < units {
                next += 1;
            }
            if next < found.len() && found[next] == units {
                place(start + byte, '\u{AD}', &starts, pieces, out);
                next += 1;
            }
            units += c.len_utf16();
        }
        // Blink asks Core Foundation for the last point before the overflow
        // (at most `length - 2`), and Core Foundation finds none when that
        // index is past the word's last letter. So once a word's letters
        // all fit and two or more characters of trailing punctuation
        // follow, Blink doesn't hyphenate it. A word joiner there tells the
        // vendored Parley (it ends the word's hyphenation once it fits).
        let letters = word.trim_end_matches(|c: char| !c.is_alphabetic()).len();
        if word[letters..].encode_utf16().count() >= MIN_SUFFIX {
            place(start + letters, '\u{2060}', &starts, pieces, out);
        }
    }
}

/// A soft hyphen at run byte `at`: in the piece holding the character
/// before it, at that piece's end when `at` starts the next piece.
fn place(at: usize, inserted: char, starts: &[usize], pieces: &[Piece<'_>], out: &mut [Vec<(usize, char)>]) {
    let piece = starts.partition_point(|&start| start < at).saturating_sub(1);
    let offset = at - starts[piece];
    if offset > pieces[piece].text.map_or(0, str::len) {
        return;
    }
    out[piece].push((offset, inserted));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dictionary from fixed points.
    struct Fixed(Vec<usize>);

    impl Dictionary for Fixed {
        fn available(&mut self, _locale: &str) -> bool {
            true
        }
        fn last_before(&mut self, _locale: &str, _word: &[u16], before: usize) -> Option<usize> {
            self.0.iter().rev().copied().find(|&at| at < before)
        }
    }

    #[test]
    fn blink_limits() {
        // con-ver-sa-tion, with a point too near each end.
        let mut fixed = Fixed(vec![1, 3, 6, 8, 11]);
        assert_eq!(locations(&mut fixed, "en", "conversation"), vec![3, 6, 8]);
        // Too short; capitalized English.
        assert!(locations(&mut fixed, "en", "cats").is_empty());
        assert!(locations(&mut fixed, "en-GB", "Conversation").is_empty());
        assert_eq!(locations(&mut fixed, "de", "Unterhaltung"), vec![3, 6, 8]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn core_foundation_matches_chromium_on_macos() {
        let mut cf = core_foundation::CoreFoundation::default();
        assert_eq!(locations(&mut cf, "en", "conversation"), vec![3, 6, 8]);
        assert_eq!(locations(&mut cf, "en", "understanding"), vec![2, 5, 10]);
        assert!(locations(&mut cf, "en", "Reading").is_empty());
        assert!(!cf.available("ja"));
        // Through the cache, punctuation around a word changes nothing but
        // the offsets.
        for (word, bare_at) in [("“understanding,", 1), ("(conversation)", 1), ("attention.", 0)] {
            let bare = word.trim_matches(|c: char| !c.is_alphabetic());
            let expected: Vec<usize> = locations(&mut cf, "en", word);
            assert_eq!(cached_locations("en", word), expected, "{word}");
            assert_eq!(cached_locations("en", bare).iter().map(|at| at + bare_at).collect::<Vec<_>>(), expected, "{word}");
        }
    }
}
