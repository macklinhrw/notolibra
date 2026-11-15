//! The Piano applet's model (`src/piano/model.ts`): MIDI messages, a
//! recording as a note list, its plain-text form, chord names and the
//! keyboard's layout.
//!
//! A recording is a Markdown note whose music is one line per note in a
//! `midi-notes` block:
//!
//! ```text
//! # seconds from the first note; middle C is C4 (MIDI 60)
//! # start  length  note  velocity
//! 0.000    0.412   C4    72
//! 0.003    0.410   E4    68
//! 1.200    2.500   pedal
//! ```
//!
//! This is the note-list form piano transcription datasets use (onset,
//! length, pitch), with velocity. A key's length is how long it was held;
//! the sustain pedal is its own line, as in a MIDI file. Nothing is
//! quantized, so it turns back into MIDI to the millisecond.

use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// A0 to C8, a piano's 88 keys.
pub const LOWEST_KEY: u8 = 21;
pub const HIGHEST_KEY: u8 = 108;

const SHARP_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const ROOT_NAMES: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];

pub fn is_black(note: u8) -> bool {
    matches!(note % 12, 1 | 3 | 6 | 8 | 10)
}

/// `C#4` for MIDI 61, in scientific pitch notation (middle C is C4).
pub fn note_name(note: u8) -> String {
    format!("{}{}", SHARP_NAMES[(note % 12) as usize], (note / 12) as i32 - 1)
}

/// `C♯4`, for display.
pub fn display_name(note: u8) -> String {
    note_name(note).replace('#', "♯")
}

static NOTE_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([A-Ga-g])([#♯b♭]?)(-?\d)$").unwrap());

/// Reads a note name back: sharps, flats, `♯` and `♭`.
pub fn parse_note_name(value: &str) -> Option<u8> {
    let caps = NOTE_NAME.captures(value.trim())?;
    let base = match caps[1].to_ascii_uppercase().as_str() {
        "C" => 0,
        "D" => 2,
        "E" => 4,
        "F" => 5,
        "G" => 7,
        "A" => 9,
        _ => 11,
    };
    let shift = match &caps[2] {
        "#" | "♯" => 1,
        "" => 0,
        _ => -1,
    };
    let octave: i32 = caps[3].parse().ok()?;
    let note = (octave + 1) * 12 + base + shift;
    (0..=127).contains(&note).then_some(note as u8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiEvent {
    On { note: u8, velocity: u8 },
    Off { note: u8 },
    Pedal { down: bool },
}

/// `parseMidi`: a channel message as a key or pedal event; a note-on with
/// velocity 0 is a note-off; controller 64 is the sustain pedal. Others
/// are ignored.
pub fn parse_midi(data: &[u8]) -> Option<MidiEvent> {
    let status = data.first()? & 0xf0;
    let a = data.get(1).copied().unwrap_or(0);
    let b = data.get(2).copied().unwrap_or(0);
    match status {
        0x90 if b > 0 => Some(MidiEvent::On { note: a, velocity: b }),
        0x90 | 0x80 => Some(MidiEvent::Off { note: a }),
        0xb0 if a == 64 => Some(MidiEvent::Pedal { down: b >= 64 }),
        _ => None,
    }
}

/// The messages in a packet's bytes, with running status: each channel
/// message's status and data bytes (system messages skipped).
pub fn split_messages(bytes: &[u8]) -> Vec<[u8; 3]> {
    let mut out = Vec::new();
    let mut status: Option<u8> = None;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte >= 0xf8 {
            // Real-time bytes may sit anywhere.
            index += 1;
            continue;
        }
        if byte >= 0xf0 {
            // System common and exclusive: skip to the next status byte.
            status = None;
            index += 1;
            while index < bytes.len() && bytes[index] < 0x80 {
                index += 1;
            }
            if index < bytes.len() && bytes[index] == 0xf7 {
                index += 1;
            }
            continue;
        }
        let current = if byte >= 0x80 {
            index += 1;
            status = Some(byte);
            byte
        } else {
            match status {
                Some(s) => s,
                None => {
                    index += 1;
                    continue;
                }
            }
        };
        let size = if matches!(current & 0xf0, 0xc0 | 0xd0) { 1 } else { 2 };
        let data: Vec<u8> = bytes[index..].iter().take(size).copied().take_while(|b| *b < 0x80).collect();
        index += data.len();
        if data.len() == size {
            out.push([current, data[0], data.get(1).copied().unwrap_or(0)]);
        }
    }
    out
}

/// One line of a recording; times are seconds from the first note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Played {
    Note { start: f64, length: f64, note: u8, velocity: u8 },
    Pedal { start: f64, length: f64 },
}

impl Played {
    pub fn start(&self) -> f64 {
        match self {
            Played::Note { start, .. } | Played::Pedal { start, .. } => *start,
        }
    }

    pub fn length(&self) -> f64 {
        match self {
            Played::Note { length, .. } | Played::Pedal { length, .. } => *length,
        }
    }

    pub fn is_note(&self) -> bool {
        matches!(self, Played::Note { .. })
    }

    /// `order`: notes by pitch, the pedal after them.
    fn order(&self) -> u32 {
        match self {
            Played::Note { note, .. } => *note as u32,
            Played::Pedal { .. } => 1000,
        }
    }
}

/// Seconds to the millisecond, as `Math.round(seconds * 1000) / 1000`.
fn round(seconds: f64) -> f64 {
    (seconds * 1000.).round() / 1000.
}

/// `Recorder`: key and pedal events into a note list. Times are
/// milliseconds on any one clock; zero is the first key or pedal press.
#[derive(Clone, Debug, Default)]
pub struct Recorder {
    zero: Option<f64>,
    held: BTreeMap<u8, (f64, u8)>,
    pedal_at: Option<f64>,
    played: Vec<Played>,
}

impl Recorder {
    pub fn new() -> Recorder {
        Recorder::default()
    }

    pub fn started(&self) -> bool {
        self.zero.is_some()
    }

    /// When the first key or pedal went down.
    pub fn started_at(&self) -> Option<f64> {
        self.zero
    }

    /// Notes played or held so far.
    pub fn count(&self) -> usize {
        self.played.iter().filter(|p| p.is_note()).count() + self.held.len()
    }

    pub fn add(&mut self, event: MidiEvent, at: f64) {
        if self.zero.is_none() {
            // A recording begins with a key or the pedal going down.
            if matches!(event, MidiEvent::Off { .. } | MidiEvent::Pedal { down: false }) {
                return;
            }
            self.zero = Some(at);
        }
        match event {
            MidiEvent::On { note, velocity } => {
                self.release(note, at);
                self.held.insert(note, (at, velocity));
            }
            MidiEvent::Off { note } => self.release(note, at),
            MidiEvent::Pedal { down: true } => {
                self.pedal_at.get_or_insert(at);
            }
            MidiEvent::Pedal { down: false } => {
                if let Some(start) = self.pedal_at.take() {
                    self.push(start, at, None);
                }
            }
        }
    }

    /// Ends anything still held at `at` and returns the note list in order.
    pub fn finish(&mut self, at: f64) -> Vec<Played> {
        let held: Vec<u8> = self.held.keys().copied().collect();
        for note in held {
            self.release(note, at);
        }
        if let Some(start) = self.pedal_at.take() {
            self.push(start, at, None);
        }
        let mut played = self.played.clone();
        played.sort_by(|a, b| a.start().total_cmp(&b.start()).then(a.order().cmp(&b.order())));
        played
    }

    fn release(&mut self, note: u8, at: f64) {
        if let Some((start, velocity)) = self.held.remove(&note) {
            self.push(start, at, Some((note, velocity)));
        }
    }

    fn push(&mut self, start: f64, end: f64, note: Option<(u8, u8)>) {
        let zero = self.zero.unwrap_or(start);
        let (start, length) = (round((start - zero) / 1000.), round((end - start).max(0.) / 1000.));
        self.played.push(match note {
            Some((note, velocity)) => Played::Note { start, length, note, velocity },
            None => Played::Pedal { start, length },
        });
    }
}

/// `durationOf`: when the last line ends.
pub fn duration_of(played: &[Played]) -> f64 {
    played.iter().map(|p| p.start() + p.length()).fold(0., f64::max)
}

/// `clock`: `0:42`, `12:05` or `1:02:03` (`Math.round`, halves up).
pub fn clock(seconds: f64) -> String {
    let total = (seconds + 0.5).floor().max(0.) as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

pub const NOTE_LIST_HEADER: &str = "# seconds from the first note; middle C is C4 (MIDI 60)\n# start  length  note  velocity";

fn pad_end(text: String, width: usize) -> String {
    let count = text.chars().count();
    if count >= width { text } else { format!("{text}{}", " ".repeat(width - count)) }
}

/// `formatNoteList`: aligned, whitespace-separated lines under the header.
pub fn format_note_list(played: &[Played]) -> String {
    let width = played.iter().map(|p| format!("{:.3}", p.start()).len()).max().unwrap_or(0).max(5);
    let mut lines = vec![NOTE_LIST_HEADER.to_owned()];
    for item in played {
        let start = pad_end(format!("{:.3}", item.start()), width + 2);
        let length = pad_end(format!("{:.3}", item.length()), 8);
        lines.push(match item {
            Played::Note { note, velocity, .. } => format!("{start}{length}{}{velocity}", pad_end(note_name(*note), 6)),
            Played::Pedal { .. } => format!("{start}{length}pedal"),
        });
    }
    lines.join("\n")
}

/// `Number(text)` for the note list's fields.
fn number(text: &str) -> f64 {
    let text = text.trim();
    if text.is_empty() {
        return 0.;
    }
    if text.chars().any(|c| c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E')) {
        return f64::NAN;
    }
    text.parse().unwrap_or(f64::NAN)
}

/// `parseNoteList`: blank lines, `#` comments and lines it can't read are skipped.
pub fn parse_note_list(text: &str) -> Vec<Played> {
    let mut played = Vec::new();
    for line in text.split('\n') {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let Some(first) = fields.first() else { continue };
        if first.starts_with('#') {
            continue;
        }
        let (start, length) = (number(first), number(fields.get(1).copied().unwrap_or("x")));
        if !start.is_finite() || !length.is_finite() || start < 0. || length < 0. {
            continue;
        }
        if fields.get(2).is_some_and(|f| f.to_lowercase() == "pedal") {
            played.push(Played::Pedal { start, length });
            continue;
        }
        let note = fields.get(2).and_then(|f| parse_note_name(f));
        let velocity = fields.get(3).map_or(64., |v| number(v));
        if let Some(note) = note
            && velocity.fract() == 0.
            && (1. ..=127.).contains(&velocity)
        {
            played.push(Played::Note { start, length, note, velocity: velocity as u8 });
        }
    }
    played
}

/// `Monday, October 12, 2026 at 2:03 PM` (`Intl.DateTimeFormat('en-US', …)`).
pub fn spoken_time(when: chrono::NaiveDateTime) -> String {
    use chrono::{Datelike as _, Timelike as _};
    let hour = when.hour() % 12;
    let hour = if hour == 0 { 12 } else { hour };
    format!(
        "{}, {} {}, {} at {}:{:02} {}",
        when.format("%A"),
        when.format("%B"),
        when.day(),
        when.year(),
        hour,
        when.minute(),
        if when.hour() < 12 { "AM" } else { "PM" }
    )
}

/// The recording's title: `2026-10-12 14.03 Recording`, when it was played.
pub fn recording_title(started: chrono::NaiveDateTime) -> String {
    format!("{} Recording", started.format("%Y-%m-%d %H.%M"))
}

/// `recordingNote`: the instrument in its properties, a title, a summary
/// and the note list.
pub fn recording_note(played: &[Played], started: chrono::NaiveDateTime, device: Option<&str>) -> String {
    let notes = played.iter().filter(|p| p.is_note()).count();
    let mut lines = vec!["---".to_owned()];
    if let Some(device) = device {
        lines.push(format!("instrument: {}", serde_json::to_string(device).unwrap_or_default()));
    }
    lines.push("---".into());
    lines.push(format!("# Piano · {}", spoken_time(started)));
    lines.push(String::new());
    lines.push(format!("{} · {notes} {}", clock(duration_of(played)), if notes == 1 { "note" } else { "notes" }));
    lines.push(String::new());
    lines.push("```midi-notes".into());
    lines.push(format_note_list(played));
    lines.push("```".into());
    lines.push(String::new());
    lines.join("\n")
}

static BLOCK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^```midi-notes[^\n]*\n((?s:.*?))^```").unwrap());

/// `notesInNote`: the `midi-notes` blocks in a note, read back.
pub fn notes_in_note(content: &str) -> Vec<Played> {
    BLOCK.captures_iter(content).flat_map(|c| parse_note_list(&c[1])).collect()
}

const QUALITIES: &[(&[u8], &str)] = &[
    (&[0, 4, 7], ""),
    (&[0, 3, 7], "m"),
    (&[0, 3, 6], "dim"),
    (&[0, 4, 8], "aug"),
    (&[0, 2, 7], "sus2"),
    (&[0, 5, 7], "sus4"),
    (&[0, 4, 7, 10], "7"),
    (&[0, 4, 7, 11], "maj7"),
    (&[0, 3, 7, 10], "m7"),
    (&[0, 3, 6, 10], "m7♭5"),
    (&[0, 3, 6, 9], "dim7"),
    (&[0, 3, 7, 11], "m(maj7)"),
    (&[0, 4, 7, 9], "6"),
    (&[0, 3, 7, 9], "m6"),
    (&[0, 5, 7, 10], "7sus4"),
    (&[0, 2, 4, 7], "add9"),
    (&[0, 4, 10], "7"),
    (&[0, 4, 11], "maj7"),
    (&[0, 3, 10], "m7"),
    (&[0, 2, 4, 7, 10], "9"),
    (&[0, 2, 4, 7, 11], "maj9"),
    (&[0, 2, 3, 7, 10], "m9"),
];

/// `chordName`: the chord the notes make (`C`, `Am7`, `F/A`), or nothing
/// for fewer than three pitch classes or no match. The bass is tried as
/// the root first, so A C E G is Am7 and C E G A is C6.
pub fn chord_name(notes: impl IntoIterator<Item = u8>) -> Option<String> {
    let mut sorted: Vec<u8> = notes.into_iter().collect();
    sorted.sort_unstable();
    let bass = sorted.first()? % 12;
    let mut classes: Vec<u8> = Vec::new();
    for note in &sorted {
        if !classes.contains(&(note % 12)) {
            classes.push(note % 12);
        }
    }
    if classes.len() < 3 {
        return None;
    }
    let roots = std::iter::once(bass).chain(classes.iter().copied().filter(|c| *c != bass));
    for root in roots {
        let mut shape: Vec<u8> = classes.iter().map(|c| (c + 12 - root) % 12).collect();
        shape.sort_unstable();
        if let Some((_, suffix)) = QUALITIES.iter().find(|(intervals, _)| *intervals == shape.as_slice()) {
            let slash = if root == bass { String::new() } else { format!("/{}", ROOT_NAMES[bass as usize]) };
            return Some(format!("{}{suffix}{slash}", ROOT_NAMES[root as usize]));
        }
    }
    None
}

/// A key on the keyboard, in white-key widths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub note: u8,
    pub black: bool,
    pub x: f32,
    pub width: f32,
}

/// `keyboardLayout`: where each key sits from `low` to `high`, and how many
/// white keys there are.
pub fn keyboard_layout(low: u8, high: u8) -> (Vec<Key>, u32) {
    let mut keys = Vec::new();
    let mut white = 0u32;
    for note in low..=high {
        if is_black(note) {
            // Black keys sit slightly off-centre between their white neighbours, as on a real keyboard.
            let offset = match note % 12 {
                1 => -0.1,
                3 => 0.1,
                6 => -0.12,
                10 => 0.12,
                _ => 0.,
            };
            keys.push(Key { note, black: true, x: white as f32 - 0.3 + offset, width: 0.6 });
        } else {
            keys.push(Key { note, black: false, x: white as f32, width: 1. });
            white += 1;
        }
    }
    (keys, white)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_notes_in_scientific_pitch_notation_and_reads_them_back() {
        assert_eq!([21, 60, 61, 69, 108].map(note_name), ["A0", "C4", "C#4", "A4", "C8"]);
        assert_eq!(
            ["A0", "C4", "C#4", "c♯4", "Db4", "B♭3", "C8"].map(parse_note_name),
            [Some(21), Some(60), Some(61), Some(61), Some(61), Some(58), Some(108)]
        );
        assert_eq!(parse_note_name("H2"), None);
        assert_eq!(display_name(61), "C♯4");
    }

    #[test]
    fn reads_keys_and_the_pedal_and_treats_a_silent_note_on_as_a_release() {
        assert_eq!(parse_midi(&[0x90, 60, 100]), Some(MidiEvent::On { note: 60, velocity: 100 }));
        assert_eq!(parse_midi(&[0x93, 60, 0]), Some(MidiEvent::Off { note: 60 }));
        assert_eq!(parse_midi(&[0x80, 60, 64]), Some(MidiEvent::Off { note: 60 }));
        assert_eq!(parse_midi(&[0xb0, 64, 127]), Some(MidiEvent::Pedal { down: true }));
        assert_eq!(parse_midi(&[0xb0, 64, 10]), Some(MidiEvent::Pedal { down: false }));
        assert_eq!(parse_midi(&[0xb0, 7, 100]), None);
        assert_eq!(parse_midi(&[0xf8]), None);
        // Running status, real-time bytes inside, and a SysEx skipped.
        assert_eq!(
            split_messages(&[0x90, 60, 90, 64, 80, 0xf8, 67, 70, 0xf0, 1, 2, 0xf7, 0xb0, 64, 127, 0xc0, 5]),
            [[0x90, 60, 90], [0x90, 64, 80], [0x90, 67, 70], [0xb0, 64, 127], [0xc0, 5, 0]]
        );
    }

    #[test]
    fn lays_out_88_keys_with_52_white_ones() {
        let (keys, whites) = keyboard_layout(LOWEST_KEY, HIGHEST_KEY);
        assert_eq!((keys.len(), whites), (88, 52));
        assert_eq!(keys.iter().filter(|k| k.black).count(), 36);
    }

    #[test]
    fn records_from_the_first_key_with_the_pedal_on_its_own_line() {
        let mut recorder = Recorder::new();
        recorder.add(MidiEvent::Off { note: 50 }, 500.); // a key held before recording is not part of it
        recorder.add(MidiEvent::On { note: 60, velocity: 72 }, 1000.);
        recorder.add(MidiEvent::On { note: 64, velocity: 68 }, 1003.);
        recorder.add(MidiEvent::Pedal { down: true }, 1200.);
        recorder.add(MidiEvent::Off { note: 60 }, 1412.);
        recorder.add(MidiEvent::On { note: 64, velocity: 90 }, 1500.); // struck again while held
        recorder.add(MidiEvent::Pedal { down: false }, 3700.);
        assert_eq!(recorder.count(), 3);
        assert_eq!(
            recorder.finish(4000.),
            [
                Played::Note { start: 0., length: 0.412, note: 60, velocity: 72 },
                Played::Note { start: 0.003, length: 0.497, note: 64, velocity: 68 },
                Played::Pedal { start: 0.2, length: 2.5 },
                Played::Note { start: 0.5, length: 2.5, note: 64, velocity: 90 },
            ]
        );
    }

    #[test]
    fn writes_the_note_list_as_aligned_plain_text_and_reads_it_back() {
        let played = [
            Played::Note { start: 0., length: 0.412, note: 60, velocity: 72 },
            Played::Pedal { start: 0.2, length: 2.5 },
            Played::Note { start: 12.5, length: 0.1, note: 61, velocity: 5 },
        ];
        let text = format_note_list(&played);
        assert_eq!(
            text,
            [
                "# seconds from the first note; middle C is C4 (MIDI 60)",
                "# start  length  note  velocity",
                "0.000   0.412   C4    72",
                "0.200   2.500   pedal",
                "12.500  0.100   C#4   5"
            ]
            .join("\n")
        );
        assert_eq!(parse_note_list(&text), played);
        assert_eq!(
            parse_note_list("0 1 C4\n\n# a comment\nnonsense\n1 1 C4 0\n2 0.5 Bb3 99 extra"),
            [
                Played::Note { start: 0., length: 1., note: 60, velocity: 64 },
                Played::Note { start: 2., length: 0.5, note: 58, velocity: 99 }
            ]
        );
    }

    #[test]
    fn makes_a_note_with_the_instrument_a_summary_and_the_note_list() {
        let played = [
            Played::Note { start: 0., length: 1., note: 60, velocity: 80 },
            Played::Note { start: 41.6, length: 1., note: 67, velocity: 80 },
        ];
        let started = chrono::NaiveDate::from_ymd_opt(2026, 10, 12).unwrap().and_hms_opt(14, 3, 0).unwrap();
        let note = recording_note(&played, started, Some("Digital \"Piano\""));
        assert!(note.starts_with("---\ninstrument: \"Digital \\\"Piano\\\"\"\n---\n# Piano · Monday, October 12, 2026 at 2:03 PM\n\n0:43 · 2 notes\n\n```midi-notes\n"), "{note}");
        assert_eq!(notes_in_note(&note), played);
        assert_eq!(clock(3723.), "1:02:03");
        assert_eq!(recording_title(started), "2026-10-12 14.03 Recording");
        let midnight = chrono::NaiveDate::from_ymd_opt(2026, 10, 12).unwrap().and_hms_opt(0, 5, 0).unwrap();
        assert_eq!(spoken_time(midnight), "Monday, October 12, 2026 at 12:05 AM");
    }

    #[test]
    fn reads_the_docs_example() {
        let doc = include_str!("../../../../docs/piano.md");
        let block = doc.split("````markdown\n").nth(1).unwrap().split("\n````").next().unwrap();
        let played = notes_in_note(block);
        assert_eq!(
            played,
            [
                Played::Note { start: 0., length: 0.412, note: 60, velocity: 72 },
                Played::Note { start: 0.003, length: 0.41, note: 64, velocity: 68 },
                Played::Pedal { start: 1.2, length: 2.5 }
            ]
        );
        // The doc's block is the format written, but for its wider first column.
        let written = format_note_list(&played);
        assert_eq!(
            written.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).collect::<Vec<_>>(),
            block
                .split("```midi-notes\n")
                .nth(1)
                .unwrap()
                .split("\n```")
                .next()
                .unwrap()
                .lines()
                .map(|l| l.split_whitespace().collect::<Vec<_>>())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn names_the_chord_held_preferring_the_bass_as_root() {
        assert_eq!(chord_name([60, 64, 67]).as_deref(), Some("C"));
        assert_eq!(chord_name([57, 60, 64]).as_deref(), Some("Am"));
        assert_eq!(chord_name([55, 59, 62, 65]).as_deref(), Some("G7"));
        assert_eq!(chord_name([48, 60, 64, 67, 71]).as_deref(), Some("Cmaj7"));
        assert_eq!(chord_name([60, 63, 66, 70]).as_deref(), Some("Cm7♭5"));
        assert_eq!(chord_name([57, 60, 64, 67]).as_deref(), Some("Am7"));
        assert_eq!(chord_name([60, 64, 67, 69]).as_deref(), Some("C6"));
        assert_eq!(chord_name([57, 65, 72]).as_deref(), Some("F/A"));
        assert_eq!(chord_name([61, 65, 68]).as_deref(), Some("C♯"));
        assert_eq!(chord_name([60, 64]), None);
        assert_eq!(chord_name([60, 61, 62]), None);
    }
}
