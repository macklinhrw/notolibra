//! A score as timed MIDI for each sound that plays it (docs/sheet-music.md,
//! Playback): what [`crate::playback`] schedules. No audio here.
//!
//! - The built-in sound (Apple's General MIDI synth) is one instrument with
//!   sixteen channels: each staff gets a channel and its program.
//! - Ivory plays every piano staff, on one instance; Pigments one instance
//!   per preset.
//! - BBC Symphony Orchestra plays one patch per instance, shared by the
//!   staves cast as it. Long notes follow the dynamics controller (CC 1),
//!   set from the note's dynamic just before it, as Spitfire's patches
//!   expect; staccato and staccatissimo notes switch to the patch's short
//!   articulation and back, by its keyswitch notes.

use crate::frac::Frac;
use crate::instruments::{Casting, Family};
use crate::midi;
use crate::model::Score;

/// What makes the sound of a staff.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sound {
    /// Apple's built-in General MIDI synth.
    BuiltIn,
    /// Synthogy Ivory 3, American Concert D.
    Ivory,
    /// A BBC Symphony Orchestra Core patch: (family, name), as its own
    /// browser shows them ("Strings", "Violins 1").
    Bbc(&'static str, &'static str),
    /// An Arturia Pigments preset, by name ([`crate::pigments`]).
    Pigments(&'static str),
}

/// The sound libraries Settings → Music turns on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Library {
    pub ivory: bool,
    pub bbc: bool,
    pub pigments: bool,
}

static LIBRARY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The libraries on now (the app follows Settings → Music).
pub fn library() -> Library {
    let bits = LIBRARY.load(std::sync::atomic::Ordering::Relaxed);
    Library { ivory: bits & 1 != 0, bbc: bits & 2 != 0, pigments: bits & 4 != 0 }
}

pub fn set_library(library: Library) {
    LIBRARY.store(library.ivory as u8 | (library.bbc as u8) << 1 | (library.pigments as u8) << 2, std::sync::atomic::Ordering::Relaxed);
}

/// What plays a staff cast as `casting`, given the libraries on.
pub fn sound_for(casting: &Casting, library: Library) -> Sound {
    let instrument = casting.instrument;
    if let Some(sound) = casting.forced {
        return sound;
    }
    if library.pigments
        && let Some(preset) = instrument.pigments
    {
        return Sound::Pigments(preset);
    }
    if instrument.family == Family::Keyboard && instrument.program <= 5 && library.ivory {
        return Sound::Ivory;
    }
    match instrument.bbc {
        // Core has no voices: they play on winds, unless a
        // `midiInstrument` ("choir aahs") asks for General MIDI's.
        Some((family, name)) if library.bbc && !(casting.explicit && instrument.family == Family::Voices) => Sound::Bbc(family, name),
        _ => Sound::BuiltIn,
    }
}

/// A BBC patch's keyswitches: the note that selects its long articulation,
/// and its short one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keyswitches {
    pub long: Option<u8>,
    pub short: Option<u8>,
}

impl Keyswitches {
    /// From a patch's articulations: (name, keyswitch note). "Long" is the
    /// plain sustain (not Legato, which plays one note at a time); the
    /// short one is the first of Staccato, Spiccato, Staccatissimo, Tenuto.
    pub fn choose(articulations: &[(String, u8)]) -> Keyswitches {
        let find = |wanted: &[&str]| wanted.iter().find_map(|w| articulations.iter().find(|(name, _)| name == w).map(|(_, key)| *key));
        Keyswitches {
            long: find(&["Long", "Long CS", "Long Sul Tasto", "Legato"]),
            short: find(&["Short Staccato", "Short Spiccato", "Short Staccatissimo", "Short Tenuto", "Short Marcato", "Short"]),
        }
    }
}

/// A MIDI message at a time. `setup` messages (programs, controllers,
/// keyswitches) are sent even when playing starts after them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub seconds: f64,
    pub bytes: [u8; 3],
    pub setup: bool,
}

/// One sound's music.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub sound: Sound,
    pub events: Vec<Event>,
}

/// Quarter notes ↔ seconds, through the score's tempo changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Tempo {
    /// (beats, seconds, seconds a beat) from each change on.
    points: Vec<(f64, f64, f64)>,
}

impl Tempo {
    pub fn of(score: &Score) -> Tempo {
        let mut points = vec![(0., 0., 60. / midi::bpm(score))];
        for tempo in &score.tempos {
            if let (Some((log, dots)), Some(bpm)) = (tempo.unit, tempo.bpm)
                && !tempo.time.is_zero()
            {
                let beats = tempo.time.to_f64() * 4.;
                let quarters = Frac::of_value(log, dots).to_f64() * 4. * bpm as f64;
                let &(b, s, per) = points.last().unwrap();
                if beats > b {
                    points.push((beats, s + (beats - b) * per, 60. / quarters.max(1.)));
                }
            }
        }
        Tempo { points }
    }

    /// One tempo throughout: `bpm` beats a minute (60: a beat a second).
    pub fn constant(bpm: f64) -> Tempo {
        Tempo { points: vec![(0., 0., 60. / bpm)] }
    }

    pub fn seconds(&self, beats: f64) -> f64 {
        let &(b, s, per) = self.points.iter().rev().find(|p| p.0 <= beats).unwrap_or(&self.points[0]);
        s + (beats - b) * per
    }

    pub fn beats(&self, seconds: f64) -> f64 {
        let &(b, s, per) = self.points.iter().rev().find(|p| p.1 <= seconds).unwrap_or(&self.points[0]);
        b + (seconds - s) / per
    }
}

/// The score as each sound plays it.
#[derive(Clone, Debug, PartialEq)]
pub struct Performance {
    pub parts: Vec<Part>,
    pub tempo: Tempo,
}

/// Seconds a keyswitch or controller goes before its note.
const LEAD: f64 = 0.02;

/// `sounds`: each staff's. `keyswitches`: a BBC patch's, once loaded.
pub fn perform(score: &Score, castings: &[Casting], sounds: &[Sound], keyswitches: &dyn Fn(Sound) -> Keyswitches) -> Performance {
    let tempo = Tempo::of(score);
    let at = |time: Frac| tempo.seconds(time.to_f64() * 4.);
    let notes = midi::soundings(score);
    let mut parts: Vec<Part> = Vec::new();
    let part_of = |sound: Sound, parts: &mut Vec<Part>| -> usize {
        match parts.iter().position(|p| p.sound == sound) {
            Some(index) => index,
            None => {
                parts.push(Part { sound, events: Vec::new() });
                parts.len() - 1
            }
        }
    };
    // Built-in channels, skipping 10 (General MIDI's drums).
    let mut channels = 0u8;
    let mut pedalled: Vec<(usize, usize)> = Vec::new();
    for (staff, &sound) in sounds.iter().enumerate() {
        let index = part_of(sound, &mut parts);
        let mine = notes.iter().filter(|n| n.staff == staff);
        let events = &mut parts[index].events;
        match sound {
            Sound::BuiltIn => {
                let channel = [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15][channels as usize % 15];
                channels += 1;
                let program = castings.get(staff).map(|c| c.program).unwrap_or(0);
                events.push(Event { seconds: 0., bytes: [0xc0 | channel, program, 0], setup: true });
                events.push(Event { seconds: 0., bytes: [0xb0 | channel, 7, 100], setup: true });
                pedal(events, channel, &score.pedal(staff), &at);
                for n in mine {
                    note(events, channel, n.key, n.velocity, at(n.start), at(n.end));
                }
            }
            Sound::Ivory | Sound::Pigments(_) => {
                // A piano's hands share its pedal: once a part.
                if !pedalled.contains(&(index, *score.instrument_staves(staff).start())) {
                    pedalled.push((index, *score.instrument_staves(staff).start()));
                    pedal(events, 0, &score.pedal(staff), &at);
                }
                for n in mine {
                    note(events, 0, n.key, n.velocity, at(n.start), at(n.end));
                }
            }
            Sound::Bbc(..) => {
                let switches = keyswitches(sound);
                let first = events.is_empty();
                if first {
                    events.push(Event { seconds: 0., bytes: [0xb0, 11, 127], setup: true });
                    if let Some(key) = switches.long {
                        switch(events, key, 0.);
                    }
                }
                let mut short = false;
                let mut dynamic = None;
                for n in mine {
                    let start = at(n.start);
                    let wanted = n.short && switches.short.is_some();
                    if wanted != short {
                        if let Some(key) = if wanted { switches.short } else { switches.long } {
                            switch(events, key, (start - LEAD).max(0.));
                        }
                        short = wanted;
                    }
                    // A short note at the softest layers is silent.
                    let velocity = if short { n.velocity.max(48) } else { n.velocity };
                    let level = (n.velocity as f64 * 1.1).clamp(15., 127.) as u8;
                    if dynamic != Some(level) {
                        events.push(Event { seconds: (start - LEAD / 2.).max(0.), bytes: [0xb0, 1, level], setup: true });
                        dynamic = Some(level);
                    }
                    note(events, 0, n.key, velocity, start, at(n.end));
                }
            }
        }
    }
    for part in &mut parts {
        // In time order; at one time, setup first, then offs, then ons.
        let rank = |e: &Event| {
            if e.setup {
                0
            } else if e.bytes[0] & 0xf0 == 0x80 {
                1
            } else {
                2
            }
        };
        part.events.sort_by(|a, b| a.seconds.total_cmp(&b.seconds).then(rank(a).cmp(&rank(b))));
    }
    Performance { parts, tempo }
}

fn note(events: &mut Vec<Event>, channel: u8, key: u8, velocity: u8, start: f64, end: f64) {
    events.push(Event { seconds: start, bytes: [0x90 | channel, key, velocity.max(1)], setup: false });
    // Off just before the next note of the same key.
    events.push(Event { seconds: (end - 0.002).max(start + 0.001), bytes: [0x80 | channel, key, 0], setup: false });
}

/// The sustain pedal (CC 64). A change (up and down at once) lifts as the
/// new notes sound and goes down just after, so it catches them and not
/// the old harmony.
fn pedal(events: &mut Vec<Event>, channel: u8, changes: &[(Frac, bool)], at: &dyn Fn(Frac) -> f64) {
    for (i, &(time, down)) in changes.iter().enumerate() {
        let lifted = i > 0 && changes[i - 1] == (time, false);
        let seconds = at(time) + if down && lifted { 0.04 } else { 0. };
        events.push(Event { seconds, bytes: [0xb0 | channel, 64, if down { 127 } else { 0 }], setup: true });
    }
}

/// A keyswitch: a short note on the patch's selector key.
fn switch(events: &mut Vec<Event>, key: u8, at: f64) {
    events.push(Event { seconds: at, bytes: [0x90, key, 100], setup: true });
    events.push(Event { seconds: at + 0.005, bytes: [0x80, key, 0], setup: true });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments::cast;

    #[test]
    fn tempo_maps_both_ways() {
        let score = crate::read_lilypond("{ \\tempo 4 = 120 c'1 \\tempo 4 = 60 c'1 c'1 }").unwrap();
        let tempo = Tempo::of(&score);
        assert_eq!(tempo.seconds(4.), 2.);
        assert_eq!(tempo.seconds(8.), 6.);
        assert_eq!(tempo.beats(6.), 8.);
        assert_eq!(tempo.beats(1.), 2.);
    }

    #[test]
    fn sounds_follow_the_library() {
        let source = "<< \\new Staff \\with { instrumentName = \"Violino I\" } { c''4-. d''2. } \\new Staff \\with { instrumentName = \"Piano\" } { c'1 } \\new Staff \\with { instrumentName = \"Soprano\" midiInstrument = \"choir aahs\" } { c''1 } >>";
        let score = crate::read_lilypond(source).unwrap();
        let castings = cast(&score);
        let off: Vec<Sound> = castings.iter().map(|c| sound_for(c, Library::default())).collect();
        assert_eq!(off, [Sound::BuiltIn; 3]);
        let on: Vec<Sound> = castings.iter().map(|c| sound_for(c, Library { ivory: true, bbc: true, pigments: true })).collect();
        assert_eq!(on, [Sound::Bbc("Strings", "Violins 1"), Sound::Ivory, Sound::BuiltIn]);
        // Synths play on Pigments' defaults; off, on General MIDI's synths.
        let synths = crate::read_lilypond("<< \\new Staff \\with { instrumentName = \"Synth Pad\" } { c'1 } \\new Staff \\with { midiInstrument = \"lead 2 (sawtooth)\" } { c'1 } >>").unwrap();
        let synth_castings = cast(&synths);
        let pigments: Vec<Sound> = synth_castings.iter().map(|c| sound_for(c, Library { pigments: true, ..Library::default() })).collect();
        assert_eq!(pigments, [Sound::Pigments("Voyage"), Sound::Pigments("Back To Analog")]);
        assert_eq!(synth_castings.iter().map(|c| c.program).collect::<Vec<_>>(), [89, 81]);

        // Built-in: a channel and program per staff.
        let plain = perform(&score, &castings, &off, &|_| Keyswitches::default());
        assert_eq!(plain.parts.len(), 1);
        let programs: Vec<[u8; 3]> = plain.parts[0].events.iter().filter(|e| e.bytes[0] & 0xf0 == 0xc0).map(|e| e.bytes).collect();
        assert_eq!(programs, [[0xc0, 48, 0], [0xc1, 0, 0], [0xc2, 52, 0]]);

        // BBC: long keyswitch at the start, short for the staccato note and back.
        let switches = Keyswitches { long: Some(1), short: Some(5) };
        let played = perform(&score, &castings, &on, &|_| switches);
        let violins = played.parts.iter().find(|p| p.sound == Sound::Bbc("Strings", "Violins 1")).unwrap();
        let keys: Vec<(u8, bool)> = violins.events.iter().filter(|e| e.bytes[0] == 0x90).map(|e| (e.bytes[1], e.setup)).collect();
        assert_eq!(keys, [(1, true), (5, true), (72, false), (1, true), (74, false)]);
        assert!(violins.events.iter().any(|e| e.bytes[..2] == [0xb0, 1]));
    }

    #[test]
    fn the_pedal_plays_once_for_both_hands() {
        let source = "\\new PianoStaff << \\new Staff { \\tempo 4 = 60 c''1 c''1 } \\new Staff { c1 c1 } \\new Dynamics { s1\\sustainOn s1\\sustainOff\\sustainOn s4\\sustainOff } >>";
        let score = crate::read_lilypond(source).unwrap();
        let castings = cast(&score);
        let pedal = |sounds: &[Sound]| -> Vec<Vec<(f64, u8)>> {
            perform(&score, &castings, sounds, &|_| Keyswitches::default())
                .parts
                .iter()
                .map(|p| {
                    p.events.iter().filter(|e| e.bytes[0] & 0xf0 == 0xb0 && e.bytes[1] == 64).map(|e| (e.seconds, e.bytes[2])).collect()
                })
                .collect()
        };
        // On Ivory, one part: the pedal once, the change's down just after its up.
        assert_eq!(pedal(&[Sound::Ivory, Sound::Ivory]), [vec![(0., 127), (4., 0), (4.04, 127), (8., 0)]]);
        // Built in, each hand's channel has it.
        let built_in = pedal(&[Sound::BuiltIn, Sound::BuiltIn]);
        assert_eq!(built_in[0].len(), 8);
    }
}
