//! Card audio (docs/learn-language-courses.md, "Card audio"): the clips a
//! card plays, where they are in the vault, and which one a review plays
//! by itself.
//!
//! - **The `audio` field** names a card's clip, as a vault path or a wiki
//!   link: `audio: "[[Learning/Tobira/Audio/私.mp3]]"`, `![[私.mp3]]`, Anki's
//!   `[sound:私.mp3]`, a Markdown link `![](Audio/私.mp3)` or a bare path.
//!   It is a field like any other: a review lists it on a side
//!   (`back: [reading, meaning, audio]`), and the first look plays it.
//! - **Embeds** in any field or a card's text (`![[taberu.mp3]]` under
//!   `### Examples`, as Obsidian writes audio) play too: the view draws a
//!   player for each, after the field's text.
//! - **Formats:** what the platform's player decodes (AVFoundation on
//!   macOS): mp3, m4a, aac, wav, aiff, flac. Ogg isn't one.
//! - **Resolved** like an Obsidian link from the deck note: the path from
//!   the deck's folder or any folder above it (so a lesson-relative
//!   `Audio/…` works), from the vault's root, then a file of that name
//!   anywhere in the vault, when there is exactly one.

use crate::deck::Card;
use std::ops::Range;

/// The field that names a card's clip.
pub const FIELD: &str = "audio";

/// The extensions a card's clip may have: what the player decodes.
pub const EXTENSIONS: [&str; 6] = ["mp3", "m4a", "aac", "wav", "aiff", "flac"];

/// The formats, as an error names them.
pub const FORMATS: &str = "mp3, m4a, aac, wav, aiff or flac";

/// Whether `target` (a path or file name) ends in a clip's extension.
pub fn is_audio(target: &str) -> bool {
    let name = target.split(['#', '|']).next().unwrap_or("").trim();
    name.rsplit_once('.').is_some_and(|(_, ext)| EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// Whether a field's name is the audio field.
pub fn is_field(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case(FIELD)
}

/// `%20` and other escapes in a Markdown link's address (wiki links aren't escaped).
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&text[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// The target of one link or path, as written in a field: `[[x.mp3]]`,
/// `![[x.mp3|label]]`, `[sound:x.mp3]`, `![](x.mp3)`, `[x](x.mp3)`, or a
/// bare path; quotes around it are dropped.
fn target_of(value: &str) -> String {
    let mut v = value.trim();
    for q in ['"', '\''] {
        if v.len() >= 2 && v.starts_with(q) && v.ends_with(q) {
            v = &v[1..v.len() - 1];
        }
    }
    let v = v.trim().trim_start_matches('!');
    if let Some(inner) = v.strip_prefix("[[").and_then(|r| r.strip_suffix("]]")) {
        return inner.split('|').next().unwrap_or("").split('#').next().unwrap_or("").trim().to_owned();
    }
    if let Some(inner) = v.strip_prefix("[sound:").and_then(|r| r.strip_suffix(']')) {
        return inner.trim().to_owned();
    }
    if v.starts_with('[')
        && let Some(open) = v.find("](")
        && v.ends_with(')')
    {
        let address = v[open + 2..v.len() - 1].trim();
        let address = address.strip_prefix('<').and_then(|a| a.strip_suffix('>')).unwrap_or(address);
        return decoded(address.split('#').next().unwrap_or("")).trim().to_owned();
    }
    v.to_owned()
}

/// The clip an `audio` field's value names, or why it names none.
pub fn clip_of(value: &str) -> Result<String, String> {
    let target = target_of(value);
    if target.is_empty() {
        return Err("`audio` is a clip's vault path or link: \"[[Audio/私.mp3]]\".".into());
    }
    if target.contains("://") {
        return Err(format!("`audio` is a clip in the vault, not an address: {target}."));
    }
    if !is_audio(&target) {
        return Err(format!("`audio` is a clip ({FORMATS}), not {target}."));
    }
    Ok(target)
}

/// The audio embeds in Markdown, each one's byte range and target:
/// `![[x.mp3]]`, `![label](x.mp3)` and Anki's `[sound:x.mp3]`. Links that
/// aren't embeds (`[[x.mp3]]`) stay links. Code isn't looked in.
pub fn embeds(markdown: &str) -> Vec<(Range<usize>, String)> {
    let mut out = Vec::new();
    let mut fence = false;
    let mut offset = 0;
    for line in markdown.split_inclusive('\n') {
        let at = offset;
        offset += line.len();
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        let mut i = 0;
        while i < line.len() {
            let rest = &line[i..];
            let found = if rest.starts_with("![[") {
                rest.find("]]").map(|end| end + 2)
            } else if rest.starts_with("[sound:") {
                rest.find(']').map(|end| end + 1)
            } else if rest.starts_with("![") {
                rest.find("](").and_then(|open| rest[open..].find(')').map(|close| open + close + 1))
            } else {
                None
            };
            match found {
                Some(len) => {
                    let text = &rest[..len];
                    let target = target_of(text);
                    if is_audio(&target) && !text.contains('\n') {
                        out.push((at + i..at + i + len, target));
                    }
                    i += len;
                }
                None => i += rest.chars().next().map_or(1, char::len_utf8),
            }
        }
    }
    out
}

/// Markdown without its audio embeds (blank lines left by them closed up),
/// and the clips they named, in order: a view draws the text, then a
/// player for each.
pub fn split(markdown: &str) -> (String, Vec<String>) {
    let found = embeds(markdown);
    if found.is_empty() {
        return (markdown.to_owned(), Vec::new());
    }
    let mut text = String::with_capacity(markdown.len());
    let mut last = 0;
    for (range, _) in &found {
        text.push_str(&markdown[last..range.start]);
        last = range.end;
    }
    text.push_str(&markdown[last..]);
    let mut out: Vec<&str> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() && out.last().is_none_or(|l| l.trim().is_empty()) {
            continue;
        }
        out.push(line.trim_end());
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    (out.join("\n"), found.into_iter().map(|(_, t)| t).collect())
}

/// The clips a review's side plays, in order: its `audio` field's, then
/// those embedded in its other fields.
pub fn side_clips(parts: &[(String, String)]) -> Vec<String> {
    let mut out: Vec<String> = parts.iter().filter(|(f, _)| is_field(f)).filter_map(|(_, v)| clip_of(v).ok()).collect();
    for (field, value) in parts {
        if !is_field(field) {
            out.extend(embeds(value).into_iter().map(|(_, t)| t));
        }
    }
    dedup(out)
}

/// The clips a card's first look (and the Cards tab) plays: its `audio`
/// field's, then those embedded in its text and other fields.
pub fn card_clips(card: &Card) -> Vec<String> {
    let mut out: Vec<String> = card.field(FIELD).and_then(|v| clip_of(v).ok()).into_iter().collect();
    for (key, value) in &card.properties {
        if !is_field(key) {
            out.extend(embeds(value).into_iter().map(|(_, t)| t));
        }
    }
    out.extend(embeds(&card.text).into_iter().map(|(_, t)| t));
    for (heading, value) in &card.fields {
        if !is_field(heading) {
            out.extend(embeds(value).into_iter().map(|(_, t)| t));
        }
    }
    dedup(out)
}

fn dedup(clips: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for clip in clips {
        if !out.contains(&clip) {
            out.push(clip);
        }
    }
    out
}

/// What the review screen shows of a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// Its first look.
    Look,
    /// A review's front, before the answer.
    Front,
    /// The answer revealed: the front and the back.
    Back,
}

/// What plays by itself when `shown` appears, if autoplay is on: the first
/// look's clip; a front's (a listening review); once the answer shows, the
/// back's (a clip the front played isn't played again). `kind_front`: a
/// pack's kind draws the front its own way (pitch-listen), so its front's
/// clips are neither drawn nor played.
pub fn autoplay(on: bool, shown: Shown, look: &[String], front: &[String], back: &[String], kind_front: bool) -> Option<String> {
    if !on {
        return None;
    }
    match shown {
        Shown::Look => look.first().cloned(),
        Shown::Front if kind_front => None,
        Shown::Front => front.first().cloned(),
        Shown::Back => back.iter().find(|c| kind_front || !front.contains(c)).cloned(),
    }
}

/// What the replay key plays: the clip of what shows, the back's first
/// once the answer shows, else the front's.
pub fn replay(shown: Shown, look: &[String], front: &[String], back: &[String], kind_front: bool) -> Option<String> {
    let front = if kind_front { &[][..] } else { front };
    match shown {
        Shown::Look => look.first().cloned(),
        Shown::Front => front.first().cloned(),
        Shown::Back => back.first().or(front.first()).cloned(),
    }
}

/// The vault path of `clip`, named in the deck note at `deck`: the path
/// from the deck's folder or a folder above it, from the vault's root,
/// then the one file in the vault with its name. `is_file` says whether a
/// vault path is a file; `named` lists the vault paths of files with a
/// name (the vault index's catalog, in the app).
pub fn resolve(deck: &str, clip: &str, is_file: impl Fn(&str) -> bool, named: impl FnOnce(&str) -> Vec<String>) -> Result<String, String> {
    let clip = clip.trim().trim_start_matches('/');
    if clip.is_empty() || clip.split('/').any(|p| p == ".." || p.starts_with('.')) {
        return Err(format!("{clip}: a clip is a visible path inside the vault."));
    }
    if !is_audio(clip) {
        return Err(format!("{clip}: a card's audio is {FORMATS}."));
    }
    let folders: Vec<&str> = deck.split('/').collect();
    let folders = &folders[..folders.len().saturating_sub(1)];
    for depth in (0..=folders.len()).rev() {
        let path = if depth == 0 { clip.to_owned() } else { format!("{}/{clip}", folders[..depth].join("/")) };
        if is_file(&path) {
            return Ok(path);
        }
    }
    let name = clip.rsplit('/').next().unwrap_or(clip);
    let suffix = format!("/{clip}");
    let found: Vec<String> = named(name).into_iter().filter(|p| p == clip || p.ends_with(&suffix)).collect();
    match found.len() {
        1 => Ok(found.into_iter().next().unwrap_or_default()),
        0 => Err(format!("{clip} isn't in the vault.")),
        n => Err(format!("{clip}: {n} files have that name ({}); give its path.", found.join(", "))),
    }
}

/// A deck's cards whose clips aren't in the vault, each `heading: why`
/// (`write_deck` and `lesson_tool check` report them).
pub fn missing(deck_path: &str, cards: &[Card], is_file: impl Fn(&str) -> bool, named: impl Fn(&str) -> Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for card in cards {
        if let Some(value) = card.field(FIELD)
            && let Err(e) = clip_of(value)
        {
            out.push(format!("{}: {e}", card.heading));
        }
        for clip in card_clips(card) {
            if let Err(e) = resolve(deck_path, &clip, &is_file, |n| named(n)) {
                out.push(format!("{}: {e}", card.heading));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::Deck;

    const DECK: &str = "---\ntype: memory-deck\nlesson: \"[[Tobira]]\"\nfields: [reading, meaning]\nreviews:\n  - name: recognition\n    front: [word]\n    back: [reading, meaning, audio]\n  - name: listening\n    front: [audio]\n    back: [word, meaning]\n  - name: production\n    kind: type\n    front: [meaning]\n    back: [word, reading, audio]\n---\n\n## 私\nid: jmdict-1311110\nreading: わたし\nmeaning: I; me\naudio: \"[[Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3]]\"\ntaught_in: \"[[Tobira.pdf#page=34]]\"\n\n### Examples\n\n- **私**は学生です。\n\n![[watashi example.mp3]]\n\n## 本\nid: jmdict-1522150\nreading: ほん\nmeaning: book\ntaught_in: \"[[Tobira.pdf#page=34]]\"\n";

    #[test]
    fn clips_are_read_in_every_form() {
        for value in [
            "[[Audio/私.mp3]]",
            "\"[[Audio/私.mp3]]\"",
            "![[Audio/私.mp3|私]]",
            "[sound:Audio/私.mp3]",
            "![私](Audio/%E7%A7%81.mp3)",
            "Audio/私.mp3",
            "'Audio/私.mp3'",
        ] {
            assert_eq!(clip_of(value).as_deref(), Ok("Audio/私.mp3"), "{value}");
        }
        assert_eq!(clip_of("[[a.M4A]]").as_deref(), Ok("a.M4A"));
        assert!(clip_of("[[私.ogg]]").unwrap_err().contains("mp3, m4a"));
        assert!(clip_of("[[私.png]]").is_err());
        assert!(clip_of("https://example.com/a.mp3").unwrap_err().contains("not an address"));
        assert!(clip_of("").is_err());
    }

    #[test]
    fn embeds_are_found_and_split_out() {
        let text = "- **私**は学生です。\n\n![[watashi example.mp3]]\n\nA [[link.mp3]] stays, [sound:anki.mp3] plays, ![a](b%20c.wav) too, ![[picture.png]] isn't audio.\n```\n![[in code.mp3]]\n```\n";
        let found: Vec<String> = embeds(text).into_iter().map(|(_, t)| t).collect();
        assert_eq!(found, ["watashi example.mp3", "anki.mp3", "b c.wav"]);
        let (rest, clips) = split("- **私**は学生です。\n\n![[watashi example.mp3]]\n\nMore.");
        assert_eq!(rest, "- **私**は学生です。\n\nMore.");
        assert_eq!(clips, ["watashi example.mp3"]);
        assert_eq!(split("No audio."), ("No audio.".to_owned(), Vec::new()));
    }

    #[test]
    fn a_deck_lists_audio_on_its_sides_and_the_first_look_plays_it() {
        let deck = Deck::parse("Learning/Tobira/Atoms/Decks/Beginning 1 vocabulary.md", DECK).unwrap();
        let card = &deck.cards[0];
        assert_eq!(card.field("audio"), Some("[[Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3]]"));
        assert_eq!(card_clips(card), ["Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3", "watashi example.mp3"]);
        // The first look leaves the field's text out: a player draws it.
        let look = deck.first_look(card, None);
        assert!(!look.contains("Audio") && look.contains("わたし"), "{look}");
        let atoms = deck.atoms(&crate::deck::Schedule::default(), &[]);
        let of = |title: &str| atoms.iter().find(|a| a.title == title).and_then(|a| a.card.clone()).unwrap();
        // Recognition: the clip on the back, and none on the front.
        let recognition = of("私");
        assert_eq!(
            recognition.back.iter().find(|(f, _)| f == "audio").map(|(_, v)| v.as_str()),
            Some("[[Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3]]")
        );
        assert!(side_clips(&recognition.front).is_empty());
        assert_eq!(side_clips(&recognition.back), ["Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3"]);
        // The joined text (the tutor's, a type review's answer) leaves the link out.
        let atom = atoms.iter().find(|a| a.title == "私").unwrap();
        assert!(!atom.answer.contains("mp3") && atom.answer.contains("わたし"), "{}", atom.answer);
        // A listening review: the clip is its front.
        let listening = of("私 · listening");
        assert_eq!(side_clips(&listening.front), ["Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3"]);
        // A type review's answer is checked against the back's first field, never the clip.
        let production = atoms.iter().find(|a| a.title == "私 · production").unwrap();
        assert!(production.answer.starts_with("私"), "{}", production.answer);
        // 本 has no audio: no listening review (its front would be empty), the others as before.
        assert!(atoms.iter().any(|a| a.title == "本 · production"));
        assert!(!atoms.iter().any(|a| a.title == "本 · listening"));
    }

    #[test]
    fn autoplay_and_replay_follow_what_shows() {
        let clip = |s: &str| vec![s.to_owned()];
        let (look, front, back) = (clip("look.mp3"), Vec::new(), clip("back.mp3"));
        assert_eq!(autoplay(true, Shown::Look, &look, &front, &back, false).as_deref(), Some("look.mp3"));
        assert_eq!(autoplay(true, Shown::Front, &look, &front, &back, false), None);
        assert_eq!(autoplay(true, Shown::Back, &look, &front, &back, false).as_deref(), Some("back.mp3"));
        assert_eq!(autoplay(false, Shown::Back, &look, &front, &back, false), None);
        // A listening review plays its front, and doesn't play it again with the answer.
        let listening = clip("word.mp3");
        assert_eq!(autoplay(true, Shown::Front, &look, &listening, &listening, false).as_deref(), Some("word.mp3"));
        assert_eq!(autoplay(true, Shown::Back, &look, &listening, &listening, false), None);
        assert_eq!(replay(Shown::Back, &look, &listening, &[], false).as_deref(), Some("word.mp3"));
        // A pack's kind draws its own front (pitch-listen): its front's clip never plays.
        assert_eq!(autoplay(true, Shown::Front, &look, &listening, &back, true), None);
        assert_eq!(replay(Shown::Front, &look, &listening, &back, true), None);
        assert_eq!(autoplay(true, Shown::Back, &look, &listening, &back, true).as_deref(), Some("back.mp3"));
    }

    #[test]
    fn clips_resolve_like_links_and_missing_ones_are_reported() {
        let files =
            ["Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3", "Learning/Tobira/Atoms/Decks/near.mp3", "A/same.mp3", "B/same.mp3"];
        let is_file = |p: &str| files.contains(&p);
        let named = |n: &str| files.iter().filter(|p| p.rsplit('/').next() == Some(n)).map(|p| p.to_string()).collect::<Vec<_>>();
        let deck = "Learning/Tobira/Atoms/Decks/Beginning 1 vocabulary.md";
        assert_eq!(
            resolve(deck, "Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3", is_file, named).unwrap(),
            "Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3"
        );
        // From the lesson's folder, a folder above the deck's.
        assert_eq!(
            resolve(deck, "Audio/Beginning 1 vocabulary/私.mp3", is_file, named).unwrap(),
            "Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3"
        );
        assert_eq!(resolve(deck, "near.mp3", is_file, named).unwrap(), "Learning/Tobira/Atoms/Decks/near.mp3");
        // A bare name anywhere in the vault, when one file has it.
        assert_eq!(resolve(deck, "私.mp3", is_file, named).unwrap(), "Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3");
        assert!(resolve(deck, "same.mp3", is_file, named).unwrap_err().contains("2 files"));
        assert!(resolve(deck, "gone.mp3", is_file, named).unwrap_err().contains("isn't in the vault"));
        assert!(resolve(deck, "../outside.mp3", is_file, named).is_err());
        let parsed = Deck::parse(deck, &DECK.replace("Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3", "Audio/gone.mp3")).unwrap();
        let problems = missing(deck, &parsed.cards, is_file, named);
        assert_eq!(problems, ["私: Audio/gone.mp3 isn't in the vault.", "私: watashi example.mp3 isn't in the vault."]);
        let parsed = Deck::parse(deck, &DECK.replace("[[Learning/Tobira/Audio/Beginning 1 vocabulary/私.mp3]]", "[[私.ogg]]")).unwrap();
        assert!(missing(deck, &parsed.cards, is_file, named)[0].contains("not 私.ogg"));
    }
}
