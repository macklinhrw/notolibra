//! The music a LilyPond snippet holds, as written (pitches still relative).

use crate::frac::Frac;
use std::ops::Range;

/// A written pitch: `step` 0–6 from C, `alter` in semitones, `marks` the
/// octave marks (`'` +1, `,` −1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pitch {
    pub step: i32,
    pub alter: i32,
    /// Octave marks, then (after resolving) the octave: 4 is middle C's.
    pub octave: i32,
    /// `!`: always show the accidental.
    pub forced: bool,
}

impl Pitch {
    /// Diatonic steps from C0.
    pub fn diatonic(&self) -> i32 {
        self.octave * 7 + self.step
    }

    /// The MIDI key.
    pub fn midi(&self) -> i32 {
        const SEMITONES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
        (self.octave + 1) * 12 + SEMITONES[self.step as usize] + self.alter
    }
}

/// A duration as written: `log` 0 whole, 2 quarter, −1 breve; `*n/d`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Duration {
    pub log: i32,
    pub dots: u32,
    pub scale: Frac,
}

impl Duration {
    pub fn length(&self) -> Frac {
        Frac::of_value(self.log, self.dots) * self.scale
    }
}

/// Marks after a note (`post-events`).
#[derive(Clone, Debug, PartialEq)]
pub enum Post {
    Dynamic(String),
    Crescendo,
    Diminuendo,
    HairpinEnd,
    /// An MEI `artic` value.
    Articulation(&'static str),
    Fermata,
    Trill,
    Fingering(u32),
    /// `\sustainOn` / `\sustainOff`: the sustain pedal down or up.
    SustainOn,
    SustainOff,
    Text {
        above: bool,
        text: String,
    },
    SlurStart,
    SlurEnd,
    BeamStart,
    BeamEnd,
    Tie,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RestKind {
    /// `r`
    Rest,
    /// `s`: takes time, draws nothing.
    Space,
    /// `R`: whole bars of rest.
    Bars,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// One pitch, or a chord's (`<c e g>`); each with its own tie (`<c~ e>`).
    pub pitches: Vec<(Pitch, bool)>,
    pub chord: bool,
    pub duration: Duration,
    pub post: Vec<Post>,
    pub span: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Syllable {
    pub text: String,
    /// `--` follows: the word goes on.
    pub hyphen: bool,
    /// `__` follows: held over the next notes.
    pub extender: bool,
    /// `_`: this note gets no syllable.
    pub skip: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChordSymbol {
    /// As shown: `G7`, `B♭maj7`, `F/A`; empty for a rest.
    pub text: String,
    /// As written in `\chordmode`, without its duration: `g:7`, `f/a`, `r`.
    pub name: String,
    pub duration: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextKind {
    Staff,
    PianoStaff,
    GrandStaff,
    StaffGroup,
    ChoirStaff,
    Voice,
    ChordNames,
    /// `\new Dynamics`: a line of marks (dynamics, hairpins, pedal) on
    /// spacer rests, under the staff before it.
    Dynamics,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Music {
    Sequential(Vec<Music>),
    /// `<< … >>`; `voices` when its parts are separated by `\\`.
    Simultaneous {
        parts: Vec<Music>,
        voices: bool,
    },
    Note(Note),
    Rest {
        kind: RestKind,
        duration: Duration,
        post: Vec<Post>,
        span: Range<usize>,
    },
    BarCheck,
    Relative {
        start: Option<Pitch>,
        body: Box<Music>,
    },
    Fixed {
        start: Pitch,
        body: Box<Music>,
    },
    /// `\new Staff = "name" \with { instrumentName = "…" } { … }`: the
    /// context's name (voices are named for `\lyricsto`) and its settings.
    Context {
        kind: ContextKind,
        name: Option<String>,
        with: Vec<(String, String)>,
        body: Box<Music>,
    },
    /// `\lyricmode { … }`: syllables, sung by `\lyricsto`.
    LyricsBlock(Vec<Syllable>),
    /// `\new Lyrics \lyricsto "voice" …`: syllables for a named voice.
    LyricsTo {
        voice: String,
        lyrics: Box<Music>,
    },
    Repeat {
        volta: bool,
        times: u32,
        body: Box<Music>,
        alternatives: Vec<Music>,
    },
    Tuplet {
        num: i64,
        den: i64,
        body: Box<Music>,
    },
    /// `\grace`, `\acciaccatura`, `\appoggiatura` or `\slashedGrace` (the
    /// command's name) before its music: notes that take no time.
    Grace {
        kind: &'static str,
        body: Box<Music>,
    },
    Lyrics {
        music: Box<Music>,
        verses: Vec<Vec<Syllable>>,
    },
    Chords(Vec<ChordSymbol>),
    Key {
        fifths: i32,
        mode: &'static str,
    },
    Time {
        count: u32,
        unit: u32,
    },
    Clef(&'static str),
    Tempo {
        text: Option<String>,
        unit: Option<Duration>,
        bpm: Option<u32>,
    },
    Partial(Duration),
    Bar(String),
    Variable(String, Range<usize>),
}

/// A whole snippet: its header and its music.
#[derive(Clone, Debug, Default)]
pub struct File {
    pub header: Vec<(String, String)>,
    pub music: Vec<Music>,
    pub variables: Vec<(String, Music)>,
}
