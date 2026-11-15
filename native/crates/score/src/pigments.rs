//! Arturia Pigments' presets, by name (docs/sheet-music.md, Playback): the
//! factory and user preset files under `/Library/Arturia/Presets/Pigments`.
//!
//! A preset file is the plugin's own saved state (a Boost text archive:
//! `22 serialization::archive …`, then the preset's name, bank, author and
//! type as length-prefixed strings), the same text the Audio Unit keeps
//! as "Controller State" in its class info, so loading one is putting the
//! file there.

use std::path::PathBuf;
use std::sync::OnceLock;

pub const FOLDER: &str = "/Library/Arturia/Presets/Pigments";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    /// Pigments' type: Lead, Pad, Bass, Keys, Strings, Brass, Organ…
    pub kind: String,
    pub path: PathBuf,
}

/// Every preset installed, read once.
pub fn presets() -> &'static [Preset] {
    static PRESETS: OnceLock<Vec<Preset>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        let mut out = Vec::new();
        walk(&PathBuf::from(FOLDER), &mut out);
        out.sort_by(|a, b| a.name.cmp(b.name));
        out
    })
}

fn walk(dir: &std::path::Path, out: &mut Vec<Preset>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if let Some((name, kind)) = std::fs::read(&path).ok().and_then(|bytes| header(&bytes[..bytes.len().min(600)])) {
            // Names are kept for the app's life: a few thousand at most.
            out.push(Preset { name: Box::leak(name.into_boxed_str()), kind, path });
        }
    }
}

/// A preset file's name and type.
fn header(bytes: &[u8]) -> Option<(String, String)> {
    let text = String::from_utf8_lossy(bytes);
    let rest = text.strip_prefix("22 serialization::archive ")?;
    // Five numbers (archive version and class tags), then the strings.
    let mut at = 0;
    for _ in 0..5 {
        at += rest[at..].find(' ')? + 1;
    }
    let read = |at: &mut usize| -> Option<String> {
        let space = rest[*at..].find(' ')? + *at;
        let len: usize = rest[*at..space].parse().ok()?;
        let value = rest.get(space + 1..space + 1 + len)?.to_string();
        *at = space + 2 + len;
        Some(value)
    };
    let name = read(&mut at)?;
    let _bank = read(&mut at)?;
    // A number between the bank and the author.
    at += rest[at..].find(' ')? + 1;
    let _author = read(&mut at)?;
    let kind = read(&mut at)?;
    Some((name, kind))
}

/// The preset with this name, any case.
pub fn find(name: &str) -> Option<&'static Preset> {
    let name = name.trim();
    presets().iter().find(|p| p.name.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_a_preset_header() {
        let text =
            b"22 serialization::archive 10 0 7 0 7 19 Miami Guitar Nights 12 Pigments 2.0 22 10 Starcadian 4 Lead 0 0 12 0 7 Ambient";
        assert_eq!(super::header(text), Some(("Miami Guitar Nights".into(), "Lead".into())));
        assert_eq!(super::header(b"not a preset"), None);
    }
}
