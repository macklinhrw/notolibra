//! A score as a Standard MIDI file, for playback: one track per staff on
//! piano (General MIDI program 0), tied notes held as one, loudness from
//! the last dynamic, the tempo from `\tempo` (quarters, 100 a minute when
//! none). Beats are quarter notes from the score's start, so the playhead
//! maps straight back to score time (`whole notes = beats / 4`).

use crate::frac::Frac;
use crate::lilypond::ast::Post;
use crate::model::{Kind, Score};

/// Ticks per quarter note.
pub const TICKS: u32 = 480;
/// The tempo when the score sets none (quarters a minute).
pub const DEFAULT_BPM: f64 = 100.;

fn ticks(time: Frac) -> u32 {
    (time.to_f64() * 4. * TICKS as f64).round().max(0.) as u32
}

fn velocity(dynamic: &str) -> u8 {
    match dynamic {
        "ppppp" | "pppp" | "ppp" => 24,
        "pp" => 36,
        "p" => 50,
        "mp" => 64,
        "mf" => 80,
        "f" => 96,
        "ff" => 110,
        "fff" | "ffff" | "fffff" => 122,
        "sf" | "sfz" | "sff" | "fz" | "rfz" | "fp" | "sfp" => 105,
        _ => 72,
    }
}

fn var_len(mut value: u32, out: &mut Vec<u8>) {
    let mut bytes = vec![(value & 0x7f) as u8];
    value >>= 7;
    while value > 0 {
        bytes.push(((value & 0x7f) as u8) | 0x80);
        value >>= 7;
    }
    bytes.reverse();
    out.extend(bytes);
}

/// Quarter notes a minute at the start (the first `\tempo` with a number).
pub fn bpm(score: &Score) -> f64 {
    score
        .tempos
        .iter()
        .find_map(|t| match (t.unit, t.bpm) {
            (Some((log, dots)), Some(bpm)) => Some(Frac::of_value(log, dots).to_f64() * 4. * bpm as f64),
            _ => None,
        })
        .unwrap_or(DEFAULT_BPM)
}

/// Every sounding note: (start, end, MIDI key, velocity, staff).
pub fn notes(score: &Score) -> Vec<(Frac, Frac, u8, u8, usize)> {
    soundings(score).into_iter().map(|n| (n.start, n.end, n.key, n.velocity, n.staff)).collect()
}

/// A note as it sounds: tied notes as one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sounding {
    pub start: Frac,
    pub end: Frac,
    pub key: u8,
    pub velocity: u8,
    pub staff: usize,
    /// Marked staccato or staccatissimo: a short articulation.
    pub short: bool,
}

/// Every sounding note, in time order.
pub fn soundings(score: &Score) -> Vec<Sounding> {
    let mut out: Vec<Sounding> = Vec::new();
    for (s, staff) in score.staves.iter().enumerate() {
        // Dynamics lines' levels, which a voice's own dynamics override
        // until the line's next.
        let line: Vec<(Frac, u8)> = score
            .line_marks(s)
            .into_iter()
            .filter_map(|(t, p)| if let Post::Dynamic(name) = p { Some((t, velocity(name))) } else { None })
            .collect();
        for voice in &staff.voices {
            let mut level = 72;
            let mut since = None;
            // Notes still held by a tie: key → index in `out`.
            let mut held: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
            for (index, event) in voice.iter().enumerate() {
                for post in &event.post {
                    if let Post::Dynamic(name) = post {
                        level = velocity(name);
                        since = Some(event.time);
                    }
                }
                if let Some(&(time, marked)) = line.iter().rev().find(|(t, _)| *t <= event.time)
                    && since.is_none_or(|s| s < time)
                {
                    level = marked;
                    since = Some(time);
                }
                // Grace notes: a 32nd each, just before the beat, the note
                // they grace on it.
                if let (Some(_), Kind::Note { pitches, .. }) = (event.grace, &event.kind) {
                    let before = voice[index..].iter().take_while(|e| e.grace.is_some() && e.time == event.time).count() as i64;
                    let step = Frac::new(1, 32);
                    let start = event.time - step * Frac::int(before);
                    let start = if start < Frac::ZERO { Frac::ZERO } else { start };
                    for (pitch, _) in pitches {
                        let key = pitch.midi().clamp(0, 127) as u8;
                        // The same key still sounding lets go for it.
                        for earlier in out.iter_mut().rev().take(32) {
                            if earlier.staff == s && earlier.key == key && earlier.start < start && earlier.end > start {
                                earlier.end = start;
                            }
                        }
                        out.push(Sounding {
                            start,
                            end: start + step,
                            key: pitch.midi().clamp(0, 127) as u8,
                            velocity: level,
                            staff: s,
                            short: true,
                        });
                    }
                    continue;
                }
                let Kind::Note { pitches, .. } = &event.kind else {
                    held.clear();
                    continue;
                };
                let end = event.time + event.length;
                let short = event.post.iter().any(|p| matches!(p, Post::Articulation("stacc" | "stacciss")));
                let mut still = std::collections::HashMap::new();
                for (pitch, tie) in pitches {
                    let key = pitch.midi();
                    let index = match held.remove(&key) {
                        Some(index) => {
                            out[index].end = end;
                            index
                        }
                        None => {
                            out.push(Sounding { start: event.time, end, key: key.clamp(0, 127) as u8, velocity: level, staff: s, short });
                            out.len() - 1
                        }
                    };
                    if *tie {
                        still.insert(key, index);
                    }
                }
                held = still;
            }
        }
    }
    out.sort_by(|a, b| a.start.cmp(&b.start));
    out
}

/// The score as a format 1 Standard MIDI file.
pub fn write(score: &Score) -> Vec<u8> {
    let notes = notes(score);
    let staves = score.staves.len().max(1);
    let mut file = Vec::new();
    file.extend(b"MThd");
    file.extend(6u32.to_be_bytes());
    file.extend(1u16.to_be_bytes());
    file.extend(((staves + 1) as u16).to_be_bytes());
    file.extend((TICKS as u16).to_be_bytes());
    // The tempo track: every `\tempo` with a number.
    let mut tempo_events: Vec<(u32, Vec<u8>)> = Vec::new();
    let first = (60_000_000. / bpm(score)).round() as u32;
    tempo_events.push((0, vec![0xff, 0x51, 3, (first >> 16) as u8, (first >> 8) as u8, first as u8]));
    for tempo in &score.tempos {
        if let (Some((log, dots)), Some(bpm)) = (tempo.unit, tempo.bpm)
            && !tempo.time.is_zero()
        {
            let quarters = Frac::of_value(log, dots).to_f64() * 4. * bpm as f64;
            let us = (60_000_000. / quarters.max(1.)).round() as u32;
            tempo_events.push((ticks(tempo.time), vec![0xff, 0x51, 3, (us >> 16) as u8, (us >> 8) as u8, us as u8]));
        }
    }
    let mut tracks = vec![tempo_events];
    for s in 0..staves {
        let channel = (s % 16) as u8;
        let mut events: Vec<(u32, Vec<u8>)> = vec![(0, vec![0xc0 | channel, 0])];
        for (time, down) in score.pedal(s) {
            events.push((ticks(time), vec![0xb0 | channel, 64, if down { 127 } else { 0 }]));
        }
        for (start, end, key, vel, _) in notes.iter().filter(|n| n.4 == s) {
            events.push((ticks(*start), vec![0x90 | channel, *key, *vel]));
            // Off just before the next on of the same key.
            events.push((ticks(*end).saturating_sub(1).max(ticks(*start) + 1), vec![0x80 | channel, *key, 0]));
        }
        tracks.push(events);
    }
    for mut events in tracks {
        // Offs before ons at the same tick.
        events.sort_by_key(|(tick, bytes)| (*tick, bytes[0] & 0xf0 != 0x80));
        let mut data = Vec::new();
        let mut now = 0;
        for (tick, bytes) in events {
            var_len(tick - now, &mut data);
            now = tick;
            data.extend(bytes);
        }
        data.extend([0x00, 0xff, 0x2f, 0x00]);
        file.extend(b"MTrk");
        file.extend((data.len() as u32).to_be_bytes());
        file.extend(data);
    }
    file
}

#[cfg(test)]
mod tests {
    #[test]
    fn ties_hold_and_tempo() {
        let score = crate::read_lilypond("{ \\tempo 4 = 120 c'4~\\f c'4 d'2\\p }").unwrap();
        let notes = super::notes(&score);
        assert_eq!(notes.len(), 2);
        assert_eq!((notes[0].1, notes[0].3), (crate::frac::Frac::new(1, 2), 96));
        assert_eq!(notes[1].3, 50);
        assert_eq!(super::bpm(&score), 120.);
        let file = super::write(&score);
        assert!(file.starts_with(b"MThd"));
        assert_eq!(file.windows(4).filter(|w| *w == b"MTrk").count(), 2);
    }
}
