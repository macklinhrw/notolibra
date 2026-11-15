//! Editing a score as Dorico edits one (docs/sheet-music.md, Editing as in
//! Dorico), without a UI: a caret for note input, a selection, and
//! [`Command`]s. Input overwrites what's under the caret, as Dorico's
//! default does: what a new note covers goes, a note it cuts into is
//! shortened, and what's left of one it ends inside becomes a rest. Every
//! change can be undone. The score editor component maps keys to commands
//! and draws [`Editor::score`].

use crate::frac::{Frac, note_values};
use crate::lilypond::ast::{Pitch, Post};
use crate::model::{Event, Kind, Score, Staff, Tuplet};

/// Where note input writes next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    pub staff: usize,
    pub voice: usize,
    pub time: Frac,
}

/// How a letter picks its octave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Nearest,
    Above,
    Below,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transpose {
    Step,
    Chromatic,
    Octave,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// ⇧N: start note input at the selection (or after the music).
    StartInput,
    /// Esc / Return: stop note input; Esc again clears the selection.
    Escape,
    /// 1–9 as Dorico numbers them (6 quarter); pressed twice, dotted.
    Duration(u8),
    /// `.`: dotted on or off.
    ToggleDot,
    /// `-` `0` `=`: flat, natural, sharp.
    Accidental(i32),
    /// A–G (0 is C).
    Pitch {
        step: i32,
        direction: Direction,
    },
    /// `,`: rests instead of notes.
    ToggleRests,
    /// Q: chords.
    ToggleChord,
    /// Space in note input: advance the caret (writing a rest in rest input).
    Advance,
    /// T: tie (in input, a tied note of the same pitch).
    Tie,
    /// S / ⇧S.
    SlurStart,
    SlurEnd,
    /// `;` (3:2) and `:`.
    TupletStart,
    TupletStop,
    Crescendo,
    Diminuendo,
    /// `[` `]` `\` `{` `}`: MEI names.
    Articulation(&'static str),
    Dynamic(String),
    /// ← →: the caret by an eighth, or the selection to the next item.
    Move {
        by: i32,
        extend: bool,
    },
    /// ↑ ↓ in input: the caret to the staff above or below.
    Staff(i32),
    Transpose {
        how: Transpose,
        by: i32,
    },
    /// ⌥← →: swap with the neighbouring note.
    Shift(i32),
    /// ⌥- ⌥=: respell with the letter below or above.
    Respell(i32),
    /// R: the selection again after itself.
    Repeat,
    /// Delete: notes become rests.
    Delete,
    Undo,
    Redo,
    /// A click: select the item (`extend` adds to the selection).
    Select {
        staff: usize,
        voice: usize,
        id: String,
        extend: bool,
    },
    /// A click in note input: the caret there.
    Place(Caret),
    /// A click on a staff in note input: a note of that pitch (steps from
    /// C0) there, as a letter would write it.
    WriteAt {
        caret: Caret,
        diatonic: i32,
    },
    /// Popovers (⇧K ⇧M ⇧C ⇧T): at the caret or the selection.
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
        bpm: Option<u32>,
    },
    SelectAll,
    /// The Instruments panel: a staff's `midiInstrument` (`None`: the
    /// defaults decide).
    SetSound {
        staff: usize,
        value: Option<String>,
    },
}

/// What a command did, for the view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effect {
    /// The music changed: engrave and save.
    pub changed: bool,
    /// Keys to sound now (the note just written).
    pub sound: Vec<u8>,
}

/// A selected item: (staff, voice, event id).
pub type Selected = (usize, usize, String);

#[derive(Clone, Debug)]
pub struct Editor {
    pub score: Score,
    /// Note input's caret; `None` outside note input.
    pub caret: Option<Caret>,
    pub selection: Vec<Selected>,
    /// The note value input writes (`log`, dots): a quarter to begin.
    pub value: (i32, u32),
    pub accidental: Option<i32>,
    pub rests: bool,
    pub chord: bool,
    /// The triplet being written into: its id and where it ends.
    tuplet: Option<(Tuplet, Frac)>,
    /// The note written last, its event id, and its pitch for "nearest".
    last_input: Option<(usize, usize, String)>,
    last_pitch: Option<Pitch>,
    last_duration_key: Option<u8>,
    undo: Vec<Score>,
    redo: Vec<Score>,
    next_id: u64,
}

const EIGHTH: Frac = Frac { num: 1, den: 8 };

impl Editor {
    pub fn new(score: Score) -> Editor {
        let mut editor = Editor {
            score,
            caret: None,
            selection: Vec::new(),
            value: (2, 0),
            accidental: None,
            rests: false,
            chord: false,
            tuplet: None,
            last_input: None,
            last_pitch: None,
            last_duration_key: None,
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
        };
        if editor.score.staves.is_empty() {
            editor.score.staves.push(Staff::default());
        }
        for staff in &mut editor.score.staves {
            if staff.voices.is_empty() {
                staff.voices.push(Vec::new());
            }
        }
        editor
    }

    /// An empty score: one treble staff in 4/4, a bar of rest.
    pub fn blank() -> Score {
        let mut score = Score::default();
        score.meters.push((Frac::ZERO, 4, 4));
        let mut staff = Staff::default();
        staff.voices.push(vec![Event {
            grace: None,
            time: Frac::ZERO,
            length: Frac::int(1),
            written: (0, 0),
            tuplet: None,
            kind: Kind::BarRest,
            post: Vec::new(),
            id: "e0".into(),
            span: 0..0,
            lyrics: Vec::new(),
        }]);
        score.staves.push(staff);
        score
    }

    fn id(&mut self) -> String {
        loop {
            let id = format!("e{}", self.next_id);
            self.next_id += 1;
            if !self.score.staves.iter().flat_map(|s| s.voices.iter().flatten()).any(|e| e.id == id) {
                return id;
            }
        }
    }

    fn snapshot(&mut self) {
        self.undo.push(self.score.clone());
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Replaces the music (its LilyPond was edited), as one undoable step.
    pub fn set_score(&mut self, score: Score) {
        self.snapshot();
        self.score = score;
        let score = &self.score;
        self.selection.retain(|(s, v, id)| {
            score.staves.get(*s).and_then(|st| st.voices.get(*v)).is_some_and(|voice| voice.iter().any(|e| &e.id == id))
        });
        self.caret = None;
        self.last_input = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    fn event(&self, staff: usize, voice: usize, id: &str) -> Option<&Event> {
        self.score.staves.get(staff)?.voices.get(voice)?.iter().find(|e| e.id == id)
    }

    fn event_mut(&mut self, staff: usize, voice: usize, id: &str) -> Option<&mut Event> {
        self.score.staves.get_mut(staff)?.voices.get_mut(voice)?.iter_mut().find(|e| e.id == id)
    }

    fn voice_mut(&mut self, staff: usize, voice: usize) -> &mut Vec<Event> {
        while self.score.staves.len() <= staff {
            self.score.staves.push(Staff::default());
        }
        let voices = &mut self.score.staves[staff].voices;
        while voices.len() <= voice {
            voices.push(Vec::new());
        }
        &mut voices[voice]
    }

    /// The key at `time` on `staff`.
    pub fn fifths_at(&self, staff: usize, time: Frac) -> i32 {
        self.score.staves.get(staff).and_then(|s| s.keys.iter().rev().find(|k| k.0 <= time)).map(|k| k.1).unwrap_or(0)
    }

    /// The clef at `time` on `staff`.
    pub fn clef_at(&self, staff: usize, time: Frac) -> &'static str {
        let mut clef = None;
        if let Some(staff) = self.score.staves.get(staff) {
            for event in staff.voices.iter().flatten() {
                if let Kind::Clef(name) = event.kind
                    && event.time <= time
                {
                    clef = Some(name);
                }
            }
            if clef.is_none() {
                return crate::mei::default_clef(staff);
            }
        }
        clef.unwrap_or("treble")
    }

    /// The selected events, in time order.
    fn selected_events(&self) -> Vec<(usize, usize, Event)> {
        let mut out: Vec<(usize, usize, Event)> =
            self.selection.iter().filter_map(|(s, v, id)| self.event(*s, *v, id).map(|e| (*s, *v, e.clone()))).collect();
        out.sort_by(|a, b| a.2.time.cmp(&b.2.time).then(a.0.cmp(&b.0)));
        out
    }

    /// The input length of the current value (inside a triplet, two thirds).
    fn input_length(&self) -> Frac {
        let base = Frac::of_value(self.value.0, self.value.1);
        match &self.tuplet {
            Some((t, _)) => base * Frac::new(t.den, t.num),
            None => base,
        }
    }

    pub fn apply(&mut self, command: Command) -> Effect {
        let duration_key = if let Command::Duration(key) = &command { Some(*key) } else { None };
        let effect = self.run(command);
        self.last_duration_key = duration_key;
        if effect.changed {
            self.tidy();
        }
        effect
    }

    fn run(&mut self, command: Command) -> Effect {
        let mut effect = Effect::default();
        match command {
            Command::StartInput => {
                let caret = match self.selected_events().first() {
                    Some((s, v, e)) => Caret { staff: *s, voice: *v, time: e.time },
                    None => {
                        // After the last note of the top voice.
                        let voice = self.score.staves.first().and_then(|s| s.voices.first());
                        let end = voice
                            .and_then(|v| v.iter().rev().find(|e| matches!(e.kind, Kind::Note { .. })))
                            .map(|e| e.time + e.length)
                            .unwrap_or(Frac::ZERO);
                        Caret { staff: 0, voice: 0, time: end }
                    }
                };
                self.caret = Some(caret);
                self.selection.clear();
                self.chord = false;
                self.last_input = None;
            }
            Command::Escape => {
                if self.caret.is_some() {
                    // The note written last stays selected, as in Dorico.
                    self.selection = self.last_input.take().map(|(s, v, id)| vec![(s, v, id)]).unwrap_or_default();
                    self.caret = None;
                    self.tuplet = None;
                    self.chord = false;
                } else {
                    self.selection.clear();
                }
            }
            Command::Duration(key) => {
                let log = match key {
                    1 => 7,
                    2 => 6,
                    3 => 5,
                    4 => 4,
                    5 => 3,
                    6 => 2,
                    7 => 1,
                    8 => 0,
                    _ => -1,
                };
                // Twice in a row: dotted.
                let dots = if self.last_duration_key == Some(key) && self.value == (log, 0) { 1 } else { 0 };
                self.value = (log, dots);
                if self.caret.is_none() {
                    effect.changed = self.set_selection_value();
                }
            }
            Command::ToggleDot => {
                self.value.1 = if self.value.1 == 0 { 1 } else { 0 };
                if self.caret.is_none() {
                    effect.changed = self.set_selection_value();
                }
            }
            Command::Accidental(alter) => {
                if self.caret.is_some() {
                    self.accidental = if self.accidental == Some(alter) { None } else { Some(alter) };
                } else {
                    effect.changed = self.map_selected_pitches(|p, _| {
                        p.alter = alter;
                        p.forced = alter == 0;
                    });
                }
            }
            Command::Pitch { step, direction } => {
                let Some(caret) = self.caret else { return effect };
                let pitch = self.pick_pitch(caret, step, direction);
                self.write_pitch(caret, pitch, &mut effect);
            }
            Command::WriteAt { caret, diatonic } => {
                // A click in note input: the note there, the key's (or the
                // chosen) accidental.
                let step = diatonic.rem_euclid(7);
                let alter = self.accidental.unwrap_or_else(|| crate::mei::key_alter(self.fifths_at(caret.staff, caret.time), step));
                let pitch = Pitch { step, alter, octave: diatonic.div_euclid(7), forced: self.accidental == Some(0) };
                self.caret = Some(caret);
                self.tuplet = None;
                self.write_pitch(caret, pitch, &mut effect);
            }
            Command::ToggleRests => self.rests = !self.rests,
            Command::ToggleChord => self.chord = !self.chord,
            Command::Advance => {
                let Some(mut caret) = self.caret else { return effect };
                if self.rests {
                    self.input(caret, None);
                    effect.changed = true;
                } else {
                    caret.time = caret.time + self.input_length();
                    self.caret = Some(caret);
                    self.end_tuplet_if_full();
                }
            }
            Command::Tie => {
                if let Some(caret) = self.caret {
                    let Some((s, v, id)) = self.last_input.clone() else { return effect };
                    let Some(Kind::Note { pitches, .. }) = self.event(s, v, &id).map(|e| e.kind.clone()) else { return effect };
                    if let Some(event) = self.event_mut(s, v, &id)
                        && let Kind::Note { pitches, .. } = &mut event.kind
                    {
                        pitches.iter_mut().for_each(|(_, tie)| *tie = true);
                    }
                    self.input(caret, Some(pitches.into_iter().map(|(p, _)| (p, false)).collect()));
                    effect.changed = true;
                } else {
                    let selected = self.selected_events();
                    if selected.len() >= 2 {
                        self.snapshot();
                        for (s, v, e) in &selected[..selected.len() - 1] {
                            if let Some(event) = self.event_mut(*s, *v, &e.id)
                                && let Kind::Note { pitches, .. } = &mut event.kind
                            {
                                pitches.iter_mut().for_each(|(_, tie)| *tie = true);
                            }
                        }
                        effect.changed = true;
                    }
                }
            }
            Command::SlurStart | Command::SlurEnd | Command::Crescendo | Command::Diminuendo => {
                let (start, end) = match command {
                    Command::SlurStart | Command::SlurEnd => (Post::SlurStart, Post::SlurEnd),
                    Command::Crescendo => (Post::Crescendo, Post::HairpinEnd),
                    _ => (Post::Diminuendo, Post::HairpinEnd),
                };
                effect.changed = if self.caret.is_some() {
                    // In input: on the note written last.
                    let mark = if command == Command::SlurEnd { end } else { start };
                    self.mark_last_input(mark)
                } else {
                    let selected = self.selected_events();
                    match (selected.first(), selected.last()) {
                        (Some(first), Some(last)) if first.2.id != last.2.id => {
                            self.snapshot();
                            self.add_post(first.0, first.1, &first.2.id, start);
                            self.add_post(last.0, last.1, &last.2.id, end);
                            true
                        }
                        _ => false,
                    }
                };
            }
            Command::TupletStart => {
                if let Some(caret) = self.caret {
                    let id = 1 + self
                        .score
                        .staves
                        .iter()
                        .flat_map(|s| s.voices.iter().flatten())
                        .filter_map(|e| e.tuplet.as_ref().map(|t| t.id))
                        .max()
                        .unwrap_or(0);
                    let tuplet = Tuplet { id, num: 3, den: 2 };
                    // A triplet spans two of the current value.
                    let end = caret.time + Frac::of_value(self.value.0, self.value.1) * Frac::int(2);
                    self.tuplet = Some((tuplet, end));
                }
            }
            Command::TupletStop => self.tuplet = None,
            Command::Articulation(name) => {
                effect.changed = if self.caret.is_some() {
                    self.mark_last_input(Post::Articulation(name))
                } else {
                    let selected = self.selected_events();
                    if selected.is_empty() {
                        false
                    } else {
                        self.snapshot();
                        let all = selected.iter().all(|(_, _, e)| e.post.contains(&Post::Articulation(name)));
                        for (s, v, e) in selected {
                            if let Some(event) = self.event_mut(s, v, &e.id)
                                && matches!(event.kind, Kind::Note { .. })
                            {
                                event.post.retain(|p| *p != Post::Articulation(name));
                                if !all {
                                    event.post.push(Post::Articulation(name));
                                }
                            }
                        }
                        true
                    }
                };
            }
            Command::Dynamic(name) => {
                let target = if self.caret.is_some() {
                    self.last_input.clone()
                } else {
                    self.selected_events().first().map(|(s, v, e)| (*s, *v, e.id.clone()))
                };
                if let Some((s, v, id)) = target {
                    self.snapshot();
                    if let Some(event) = self.event_mut(s, v, &id) {
                        event.post.retain(|p| !matches!(p, Post::Dynamic(_)));
                        event.post.push(Post::Dynamic(name));
                    }
                    effect.changed = true;
                }
            }
            Command::Move { by, extend } => {
                if let Some(mut caret) = self.caret {
                    let t = caret.time + EIGHTH * Frac::int(by as i64);
                    caret.time = if t < Frac::ZERO { Frac::ZERO } else { Frac::int((t / EIGHTH).floor()) * EIGHTH };
                    self.caret = Some(caret);
                    self.tuplet = None;
                } else {
                    self.move_selection(by, extend);
                }
            }
            Command::Staff(by) => {
                if let Some(mut caret) = self.caret {
                    let staff = caret.staff as i32 + by;
                    if staff >= 0 && (staff as usize) < self.score.staves.len() {
                        caret.staff = staff as usize;
                        caret.voice = 0;
                        self.caret = Some(caret);
                        self.last_pitch = None;
                    }
                }
            }
            Command::Transpose { how, by } => {
                let mut sounded = Vec::new();
                effect.changed = self.map_selected_pitches(|p, fifths| {
                    match how {
                        Transpose::Step => {
                            let d = p.diatonic() + by;
                            p.step = d.rem_euclid(7);
                            p.octave = d.div_euclid(7);
                            p.alter = crate::mei::key_alter(fifths, p.step);
                        }
                        Transpose::Chromatic => *p = spell(p.midi() + by, fifths, by),
                        Transpose::Octave => p.octave += by,
                    }
                    p.forced = false;
                    sounded.push(p.midi().clamp(0, 127) as u8);
                });
                effect.sound = sounded;
            }
            Command::Shift(by) => effect.changed = self.shift_selection(by),
            Command::Respell(by) => {
                effect.changed = self.map_selected_pitches(|p, _| {
                    let midi = p.midi();
                    let d = p.diatonic() + by;
                    let mut q = Pitch { step: d.rem_euclid(7), octave: d.div_euclid(7), alter: 0, forced: false };
                    q.alter = midi - q.midi();
                    if q.alter.abs() <= 2 {
                        *p = q;
                    }
                });
            }
            Command::Repeat => effect.changed = self.repeat_selection(),
            Command::Delete => {
                let selected = self.selected_events();
                if !selected.is_empty() {
                    self.snapshot();
                    for (s, v, e) in selected {
                        if let Some(event) = self.event_mut(s, v, &e.id)
                            && matches!(event.kind, Kind::Note { .. })
                        {
                            event.kind = Kind::Rest;
                            event.post.retain(|p| matches!(p, Post::BeamStart | Post::BeamEnd));
                            event.lyrics.clear();
                        }
                    }
                    effect.changed = true;
                }
            }
            Command::Undo => {
                if let Some(previous) = self.undo.pop() {
                    self.redo.push(std::mem::replace(&mut self.score, previous));
                    self.selection.retain(|(s, v, id)| {
                        self.score.staves.get(*s).and_then(|st| st.voices.get(*v)).is_some_and(|voice| voice.iter().any(|e| &e.id == id))
                    });
                    effect.changed = true;
                }
            }
            Command::Redo => {
                if let Some(next) = self.redo.pop() {
                    self.undo.push(std::mem::replace(&mut self.score, next));
                    effect.changed = true;
                }
            }
            Command::Select { staff, voice, id, extend } => {
                let item = (staff, voice, id);
                if extend {
                    if let Some(at) = self.selection.iter().position(|s| *s == item) {
                        self.selection.remove(at);
                    } else {
                        self.selection.push(item);
                    }
                } else {
                    self.selection = vec![item];
                }
                if let Some(Kind::Note { pitches, .. }) =
                    self.selection.last().and_then(|(s, v, id)| self.event(*s, *v, id)).map(|e| e.kind.clone())
                {
                    effect.sound = pitches.iter().map(|(p, _)| p.midi().clamp(0, 127) as u8).collect();
                }
            }
            Command::Place(caret) => {
                self.caret = Some(caret);
                self.selection.clear();
                self.last_input = None;
                self.tuplet = None;
            }
            Command::Key { fifths, mode } => {
                let time = self.command_time();
                self.snapshot();
                for staff in &mut self.score.staves {
                    staff.keys.retain(|k| k.0 != time);
                    staff.keys.push((time, fifths, mode));
                    staff.keys.sort_by_key(|k| k.0);
                }
                effect.changed = true;
            }
            Command::Time { count, unit } => {
                // At the bar the caret or selection is in.
                let time = self.command_time();
                let barlines = self.score.barlines();
                let bar = barlines[barlines.partition_point(|b| *b <= time).saturating_sub(1)];
                self.snapshot();
                self.score.meters.retain(|m| m.0 != bar);
                self.score.meters.push((bar, count, unit));
                self.score.meters.sort_by_key(|m| m.0);
                effect.changed = true;
            }
            Command::Clef(name) => {
                let time = self.command_time();
                let staff = self.caret.map(|c| c.staff).or_else(|| self.selection.first().map(|s| s.0)).unwrap_or(0);
                self.snapshot();
                let id = self.id();
                let voice = self.voice_mut(staff, 0);
                voice.retain(|e| !(matches!(e.kind, Kind::Clef(_)) && e.time == time));
                let at = voice.partition_point(|e| e.time < time);
                voice.insert(
                    at,
                    Event {
                        grace: None,
                        time,
                        length: Frac::ZERO,
                        written: (0, 0),
                        tuplet: None,
                        kind: Kind::Clef(name),
                        post: Vec::new(),
                        id,
                        span: 0..0,
                        lyrics: Vec::new(),
                    },
                );
                effect.changed = true;
            }
            Command::Tempo { text, bpm } => {
                let time = self.command_time();
                self.snapshot();
                self.score.tempos.retain(|t| t.time != time);
                self.score.tempos.push(crate::model::Tempo { time, text, unit: bpm.map(|_| (2, 0)), bpm });
                self.score.tempos.sort_by_key(|t| t.time);
                effect.changed = true;
            }
            Command::SetSound { staff, value } => {
                if self.score.staves.get(staff).is_some_and(|s| s.midi_instrument != value) {
                    self.snapshot();
                    self.score.staves[staff].midi_instrument = value;
                    effect.changed = true;
                }
            }
            Command::SelectAll => {
                self.caret = None;
                self.selection = self
                    .score
                    .staves
                    .iter()
                    .enumerate()
                    .flat_map(|(s, staff)| {
                        staff.voices.iter().enumerate().flat_map(move |(v, voice)| {
                            voice.iter().filter(|e| matches!(e.kind, Kind::Note { .. } | Kind::Rest)).map(move |e| (s, v, e.id.clone()))
                        })
                    })
                    .collect();
            }
        }
        effect
    }

    /// Where a popover's item goes: the caret, else the selection's start.
    fn command_time(&self) -> Frac {
        self.caret.map(|c| c.time).or_else(|| self.selected_events().first().map(|(_, _, e)| e.time)).unwrap_or(Frac::ZERO)
    }

    /// The pitch a letter means at the caret: the octave nearest the last
    /// note (or the staff's middle), or above or below it; the key's
    /// accidental unless one was chosen.
    fn pick_pitch(&self, caret: Caret, step: i32, direction: Direction) -> Pitch {
        let before = self.score.staves.get(caret.staff).and_then(|s| s.voices.get(caret.voice)).and_then(|voice| {
            voice
                .iter()
                .rev()
                .filter(|e| e.time < caret.time)
                .find_map(|e| if let Kind::Note { pitches, .. } = &e.kind { pitches.first().map(|(p, _)| *p) } else { None })
        });
        let reference = self.last_pitch.or(before).unwrap_or_else(|| {
            // The staff's middle line.
            let middle = match self.clef_at(caret.staff, caret.time) {
                "bass" | "bass_8" | "bass^8" => (1, 3),
                "alto" => (0, 4),
                "tenor" => (5, 3),
                _ => (6, 4),
            };
            Pitch { step: middle.0, alter: 0, octave: middle.1, forced: false }
        });
        let mut diff = (step - reference.step).rem_euclid(7);
        match direction {
            Direction::Nearest => {
                if diff > 3 {
                    diff -= 7;
                }
            }
            Direction::Above => {
                if diff == 0 {
                    diff = 7;
                }
            }
            Direction::Below => {
                diff -= 7;
            }
        }
        let d = reference.diatonic() + diff;
        let alter = self.accidental.unwrap_or_else(|| crate::mei::key_alter(self.fifths_at(caret.staff, caret.time), step));
        Pitch { step, alter, octave: d.div_euclid(7), forced: self.accidental == Some(0) }
    }

    /// A pitch at the caret: a rest in rest input, another note of the
    /// chord in chord input, else a note.
    fn write_pitch(&mut self, caret: Caret, pitch: Pitch, effect: &mut Effect) {
        effect.sound.push(pitch.midi().clamp(0, 127) as u8);
        if self.rests {
            self.input(caret, None);
        } else if self.chord
            && let Some((s, v, id)) = self.last_input.clone()
            && self.event(s, v, &id).is_some_and(|e| e.time + e.length == caret.time || e.time == caret.time)
        {
            self.snapshot();
            if let Some(event) = self.event_mut(s, v, &id)
                && let Kind::Note { pitches, chord } = &mut event.kind
                && !pitches.iter().any(|(p, _)| p.midi() == pitch.midi())
            {
                pitches.push((pitch, false));
                pitches.sort_by_key(|(p, _)| p.diatonic());
                *chord = true;
            }
            self.last_pitch = Some(pitch);
        } else {
            self.input(caret, Some(vec![(pitch, false)]));
        }
        self.accidental = None;
        effect.changed = true;
    }

    /// Writes a note (or a rest, `None`) of the current value at the caret
    /// and moves the caret past it.
    fn input(&mut self, caret: Caret, pitches: Option<Vec<(Pitch, bool)>>) {
        self.snapshot();
        let length = self.input_length();
        let id = self.id();
        let chord = pitches.as_ref().is_some_and(|p| p.len() > 1);
        let kind = match &pitches {
            Some(p) => Kind::Note { pitches: p.clone(), chord },
            None => Kind::Rest,
        };
        if let Some((p, _)) = pitches.as_ref().and_then(|p| p.first()) {
            self.last_pitch = Some(*p);
        }
        let event = Event {
            grace: None,
            time: caret.time,
            length,
            written: self.value,
            tuplet: self.tuplet.as_ref().map(|t| t.0.clone()),
            kind,
            post: Vec::new(),
            id: id.clone(),
            span: 0..0,
            lyrics: Vec::new(),
        };
        let voice = self.voice_mut(caret.staff, caret.voice);
        overwrite(voice, caret.time, vec![event]);
        self.last_input = Some((caret.staff, caret.voice, id));
        // In chords, the caret stays for the next note of the chord.
        if !self.chord || pitches.is_none() {
            self.caret = Some(Caret { time: caret.time + length, ..caret });
            self.end_tuplet_if_full();
        }
    }

    fn end_tuplet_if_full(&mut self) {
        if let (Some((_, end)), Some(caret)) = (&self.tuplet, self.caret)
            && caret.time >= *end
        {
            self.tuplet = None;
        }
    }

    fn mark_last_input(&mut self, mark: Post) -> bool {
        let Some((s, v, id)) = self.last_input.clone() else { return false };
        self.snapshot();
        self.add_post(s, v, &id, mark);
        true
    }

    fn add_post(&mut self, staff: usize, voice: usize, id: &str, mark: Post) {
        if let Some(event) = self.event_mut(staff, voice, id)
            && !event.post.contains(&mark)
        {
            event.post.push(mark);
        }
    }

    fn map_selected_pitches(&mut self, mut f: impl FnMut(&mut Pitch, i32)) -> bool {
        let selected = self.selected_events();
        if !selected.iter().any(|(_, _, e)| matches!(e.kind, Kind::Note { .. })) {
            return false;
        }
        self.snapshot();
        for (s, v, e) in selected {
            let fifths = self.fifths_at(s, e.time);
            if let Some(event) = self.event_mut(s, v, &e.id)
                && let Kind::Note { pitches, .. } = &mut event.kind
            {
                for (pitch, _) in pitches.iter_mut() {
                    f(pitch, fifths);
                }
                pitches.sort_by_key(|(p, _)| p.diatonic());
            }
        }
        true
    }

    /// Gives the selected notes and rests the current value, overwriting
    /// what follows or leaving rests.
    fn set_selection_value(&mut self) -> bool {
        let selected = self.selected_events();
        if selected.is_empty() {
            return false;
        }
        self.snapshot();
        let length = Frac::of_value(self.value.0, self.value.1);
        for (s, v, e) in selected {
            if e.tuplet.is_some() || !matches!(e.kind, Kind::Note { .. } | Kind::Rest) {
                continue;
            }
            let event = Event { length, written: self.value, ..e.clone() };
            let shorter = length < e.length;
            let voice = self.voice_mut(s, v);
            overwrite(voice, e.time, vec![event]);
            if shorter {
                // What it left is a rest.
                let gap = Event {
                    grace: None,
                    time: e.time + length,
                    length: e.length - length,
                    written: (0, 0),
                    tuplet: None,
                    kind: Kind::Rest,
                    post: Vec::new(),
                    id: String::new(),
                    span: 0..0,
                    lyrics: Vec::new(),
                };
                let id = self.id();
                let voice = self.voice_mut(s, v);
                overwrite(voice, gap.time, vec![Event { id, ..gap }]);
            }
        }
        true
    }

    fn move_selection(&mut self, by: i32, extend: bool) {
        let Some((s, v, id)) = self.selection.last().cloned() else {
            // Nothing selected: the first item.
            if let Some(event) = self
                .score
                .staves
                .first()
                .and_then(|st| st.voices.first())
                .and_then(|voice| voice.iter().find(|e| matches!(e.kind, Kind::Note { .. } | Kind::Rest | Kind::BarRest)))
            {
                self.selection = vec![(0, 0, event.id.clone())];
            }
            return;
        };
        let Some(voice) = self.score.staves.get(s).and_then(|st| st.voices.get(v)) else { return };
        let items: Vec<&Event> = voice.iter().filter(|e| matches!(e.kind, Kind::Note { .. } | Kind::Rest | Kind::BarRest)).collect();
        let Some(at) = items.iter().position(|e| e.id == id) else { return };
        let next = at as i32 + by;
        if next < 0 || next as usize >= items.len() {
            return;
        }
        let item = (s, v, items[next as usize].id.clone());
        if extend {
            if !self.selection.contains(&item) {
                self.selection.push(item);
            }
        } else {
            self.selection = vec![item];
        }
    }

    /// Swaps each selected note with its neighbour in its voice.
    fn shift_selection(&mut self, by: i32) -> bool {
        let selected = self.selected_events();
        if selected.len() != 1 {
            return false;
        }
        let (s, v, e) = &selected[0];
        let Some(voice) = self.score.staves.get(*s).and_then(|st| st.voices.get(*v)) else { return false };
        let Some(at) = voice.iter().position(|x| x.id == e.id) else { return false };
        let other = at as i32 + by;
        if other < 0
            || other as usize >= voice.len()
            || voice[other as usize].length.is_zero()
            || voice[other as usize].tuplet.is_some()
            || e.tuplet.is_some()
        {
            return false;
        }
        self.snapshot();
        let voice = self.voice_mut(*s, *v);
        let (a, b) = (at.min(other as usize), at.max(other as usize));
        let start = voice[a].time;
        voice.swap(a, b);
        voice[a].time = start;
        voice[b].time = start + voice[a].length;
        true
    }

    /// R: the selection's span again, right after it.
    fn repeat_selection(&mut self) -> bool {
        let selected = self.selected_events();
        let Some((s, v, _)) = selected.first().cloned() else { return false };
        let same: Vec<Event> = selected.into_iter().filter(|(a, b, _)| *a == s && *b == v).map(|(_, _, e)| e).collect();
        let start = same[0].time;
        let end = same.iter().map(|e| e.time + e.length).max().unwrap_or(start);
        self.snapshot();
        let mut copies = Vec::new();
        let mut ids = Vec::new();
        for event in &same {
            let id = self.id();
            ids.push((s, v, id.clone()));
            copies.push(Event { time: event.time + (end - start), id, lyrics: Vec::new(), ..event.clone() });
        }
        let voice = self.voice_mut(s, v);
        overwrite(voice, end, copies);
        self.selection = ids;
        true
    }

    /// After a change: no gaps or overlaps in a voice, trailing rests
    /// trimmed and the last bar of each top voice filled with rest, rests
    /// laid out along the beats, and the selection still pointing at events.
    fn tidy(&mut self) {
        for staff in &mut self.score.staves {
            for (v, voice) in staff.voices.iter_mut().enumerate() {
                voice.sort_by(|a, b| a.time.cmp(&b.time).then((!a.length.is_zero()).cmp(&!b.length.is_zero())));
                let mut filled: Vec<Event> = Vec::new();
                let mut t = Frac::ZERO;
                for event in voice.drain(..) {
                    if event.time > t && !(v > 0 && filled.is_empty()) {
                        filled.push(blank_rest(t, event.time - t, v));
                    }
                    t = t.max(event.time + event.length);
                    filled.push(event);
                }
                while filled
                    .last()
                    .is_some_and(|e| matches!(e.kind, Kind::Rest | Kind::BarRest | Kind::Space) && e.post.is_empty() && e.tuplet.is_none())
                {
                    filled.pop();
                }
                *voice = filled;
            }
        }
        let barlines_now = self.score.barlines();
        let end = self.score.end().max(barlines_now.get(1).copied().unwrap_or(Frac::int(1)));
        let barlines = self.score.barlines();
        let bar_end = barlines.iter().copied().find(|b| *b >= end).unwrap_or(end);
        for staff in &mut self.score.staves {
            for (v, voice) in staff.voices.iter_mut().enumerate() {
                let t = voice.last().map(|e| e.time + e.length).unwrap_or(Frac::ZERO);
                if v == 0 && t < bar_end {
                    voice.push(blank_rest(t, bar_end - t, 0));
                }
                *voice = beat_rests(std::mem::take(voice), &barlines, &self.score.meters);
            }
        }
        // Every event has an id.
        for s in 0..self.score.staves.len() {
            for v in 0..self.score.staves[s].voices.len() {
                for i in 0..self.score.staves[s].voices[v].len() {
                    if self.score.staves[s].voices[v][i].id.is_empty() {
                        let id = self.id();
                        self.score.staves[s].voices[v][i].id = id;
                    }
                }
            }
        }
        let score = &self.score;
        self.selection.retain(|(s, v, id)| {
            score.staves.get(*s).and_then(|st| st.voices.get(*v)).is_some_and(|voice| voice.iter().any(|e| &e.id == id))
        });
    }
}

fn blank_rest(time: Frac, length: Frac, voice: usize) -> Event {
    Event {
        grace: None,
        time,
        length,
        written: (0, 0),
        tuplet: None,
        kind: if voice == 0 { Kind::Rest } else { Kind::Space },
        post: Vec::new(),
        id: String::new(),
        span: 0..0,
        lyrics: Vec::new(),
    }
}

/// Plain rests (no marks, no tuplet) laid out as Dorico shows them: merged
/// across a bar, then cut along the beats into the largest value that
/// starts on its own multiple, a whole bar as a bar rest.
fn beat_rests(events: Vec<Event>, barlines: &[Frac], meters: &[(Frac, u32, u32)]) -> Vec<Event> {
    let plain = |e: &Event| matches!(e.kind, Kind::Rest | Kind::BarRest) && e.post.is_empty() && e.tuplet.is_none() && e.lyrics.is_empty();
    let mut merged: Vec<Event> = Vec::new();
    for event in events {
        if let Some(last) = merged.last_mut()
            && plain(last)
            && plain(&event)
        {
            last.length = last.length + event.length;
            last.kind = Kind::Rest;
            continue;
        }
        merged.push(event);
    }
    let mut out = Vec::new();
    for event in merged {
        if !plain(&event) {
            out.push(event);
            continue;
        }
        let mut t = event.time;
        let stop = event.time + event.length;
        let mut first = true;
        while t < stop {
            let bar = barlines.partition_point(|b| *b <= t).saturating_sub(1);
            let (bar_start, bar_end) = (barlines[bar], barlines.get(bar + 1).copied().unwrap_or(stop));
            let piece_end = stop.min(bar_end.max(t));
            let piece_end = if piece_end <= t { stop } else { piece_end };
            let meter = meters.iter().rev().find(|m| m.0 <= bar_start).map(|m| Frac::new(m.1 as i64, m.2 as i64)).unwrap_or(Frac::int(1));
            if t == bar_start && piece_end == bar_end && bar_end - bar_start == meter {
                let id = if first { event.id.clone() } else { String::new() };
                out.push(Event {
                    time: t,
                    length: piece_end - t,
                    written: single(piece_end - t),
                    kind: Kind::BarRest,
                    id,
                    ..event.clone()
                });
                first = false;
                t = piece_end;
                continue;
            }
            // The largest plain value that fits and starts on its multiple.
            let offset = t - bar_start;
            let value =
                (-1..=7).map(|log| Frac::of_value(log, 0)).find(|v| *v <= piece_end - t && (offset / *v).den == 1).unwrap_or(piece_end - t);
            let id = if first { event.id.clone() } else { String::new() };
            out.push(Event { time: t, length: value, written: single(value), kind: Kind::Rest, id, ..event.clone() });
            first = false;
            t = t + value;
        }
    }
    out
}

/// The popovers (Dorico's ⇧K ⇧M ⇧C ⇧D ⇧T).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popover {
    Key,
    Time,
    Clef,
    Dynamic,
    Tempo,
}

impl Popover {
    pub fn label(self) -> &'static str {
        match self {
            Popover::Key => "Key: G, F#m, Bb, d dorian",
            Popover::Time => "Time: 3/4, 6/8, c",
            Popover::Clef => "Clef: treble, bass, alto, tenor, treble8",
            Popover::Dynamic => "Dynamic: pp, mf, ff, sfz, <, >",
            Popover::Tempo => "Tempo: Andante, 96, Allegro 132",
        }
    }
}

/// What a popover's text asks for, or what it accepts.
pub fn parse_popover(kind: Popover, text: &str) -> Result<Command, String> {
    let text = text.trim();
    let lower = text.to_lowercase();
    match kind {
        Popover::Key => {
            let mut words = lower.split_whitespace();
            let tonic = words.next().ok_or_else(|| kind.label().to_owned())?;
            let mut mode = words.next().map(str::to_owned);
            let mut chars = tonic.chars();
            let letter = chars.next().filter(|c| ('a'..='g').contains(c)).ok_or_else(|| kind.label().to_owned())?;
            let mut rest: String = chars.collect();
            // "f#m": a trailing m is minor.
            if rest.ends_with('m') && !rest.ends_with("im") {
                rest.pop();
                mode.get_or_insert("minor".into());
            }
            let alter = match rest.as_str() {
                "" => 0,
                "#" | "♯" | "is" | "s" if rest != "s" || letter != 'e' => 1,
                "b" | "♭" | "es" | "s" => -1,
                _ => return Err(kind.label().into()),
            };
            let mode: &'static str = match mode.as_deref().unwrap_or("major") {
                "major" | "maj" | "ionian" => "major",
                "minor" | "min" | "aeolian" => "minor",
                "dorian" => "dorian",
                "phrygian" => "phrygian",
                "lydian" => "lydian",
                "mixolydian" => "mixolydian",
                "locrian" => "locrian",
                _ => return Err(kind.label().into()),
            };
            let tonic = Pitch { step: "cdefgab".find(letter).unwrap() as i32, alter, octave: 4, forced: false };
            Ok(Command::Key { fifths: crate::lilypond::parse::key_fifths(tonic, mode), mode })
        }
        Popover::Time => {
            let (count, unit) = match lower.as_str() {
                "c" => (4, 4),
                "c|" | "cut" => (2, 2),
                _ => {
                    let (a, b) = lower.split_once('/').ok_or_else(|| kind.label().to_owned())?;
                    (
                        a.trim().parse::<u32>().map_err(|_| kind.label().to_owned())?,
                        b.trim().parse::<u32>().map_err(|_| kind.label().to_owned())?,
                    )
                }
            };
            if count == 0 || count > 64 || !unit.is_power_of_two() || unit > 64 {
                return Err(kind.label().into());
            }
            Ok(Command::Time { count, unit })
        }
        Popover::Clef => Ok(Command::Clef(match lower.as_str() {
            "treble" | "g" | "violin" => "treble",
            "bass" | "f" => "bass",
            "alto" | "c" => "alto",
            "tenor" => "tenor",
            "treble8" | "treble_8" | "g8" => "treble_8",
            "bass8" | "bass_8" | "f8" => "bass_8",
            "soprano" => "soprano",
            "baritone" => "baritone",
            _ => return Err(kind.label().into()),
        })),
        Popover::Dynamic => match lower.as_str() {
            "<" | "cresc" => Ok(Command::Crescendo),
            ">" | "dim" | "decresc" => Ok(Command::Diminuendo),
            d if ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff", "fp", "sf", "sfz", "sfp", "fz", "rfz", "sff"].contains(&d) => {
                Ok(Command::Dynamic(d.to_owned()))
            }
            _ => Err(kind.label().into()),
        },
        Popover::Tempo => {
            // "Andante", "96", "q=96", "Allegro 132".
            let number = text
                .rsplit(|c: char| c.is_whitespace() || c == '=')
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .filter(|n| (10..=400).contains(n));
            let words: String = text
                .trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace() || c == '=')
                .trim()
                .trim_end_matches(['q', '♩'])
                .trim()
                .to_owned();
            if words.is_empty() && number.is_none() {
                return Err(kind.label().into());
            }
            Ok(Command::Tempo { text: (!words.is_empty()).then_some(words), bpm: number })
        }
    }
}

/// Spells a MIDI key: the key's natural notes as naturals, others sharp
/// going up (or in sharp keys), flat going down (or in flat keys).
fn spell(midi: i32, fifths: i32, direction: i32) -> Pitch {
    const NATURAL: [Option<i32>; 12] = [Some(0), None, Some(1), None, Some(2), Some(3), None, Some(4), None, Some(5), None, Some(6)];
    let octave = midi.div_euclid(12) - 1;
    let pc = midi.rem_euclid(12);
    // A note the key makes with an accidental (F♯ in G) is spelled so.
    for step in 0..7 {
        let alter = crate::mei::key_alter(fifths, step);
        let p = Pitch { step, alter, octave, forced: false };
        if alter != 0 && p.midi().rem_euclid(12) == pc {
            let octave = octave + (midi - p.midi()) / 12;
            return Pitch { octave, ..p };
        }
    }
    if let Some(step) = NATURAL[pc as usize] {
        return Pitch { step, alter: 0, octave, forced: false };
    }
    let sharp = fifths > 0 || (fifths == 0 && direction > 0);
    let (step, alter) = if sharp { (NATURAL[(pc - 1) as usize].unwrap(), 1) } else { (NATURAL[(pc + 1) as usize % 12].unwrap(), -1) };
    let p = Pitch { step, alter, octave, forced: false };
    Pitch { octave: octave + (midi - p.midi()) / 12, ..p }
}

/// Writes `new` (contiguous, from `start`) into a voice over what's there:
/// what it covers goes, what starts before is shortened, what ends after
/// is a rest for the rest of its length. A tuplet it touches goes whole,
/// rests in its place.
pub fn overwrite(voice: &mut Vec<Event>, start: Frac, new: Vec<Event>) {
    let end = new.iter().map(|e| e.time + e.length).max().unwrap_or(start);
    let voice_end = voice.iter().map(|e| e.time + e.length).max().unwrap_or(Frac::ZERO);
    // Tuplets touched go whole.
    let touched: Vec<u32> =
        voice.iter().filter(|e| e.time < end && e.time + e.length > start).filter_map(|e| e.tuplet.as_ref().map(|t| t.id)).collect();
    let rest = |time: Frac, length: Frac| Event {
        grace: None,
        time,
        length,
        written: single(length),
        tuplet: None,
        kind: Kind::Rest,
        post: Vec::new(),
        id: String::new(),
        span: 0..0,
        lyrics: Vec::new(),
    };
    let mut out = Vec::new();
    let mut tuplet_spans: Vec<(Frac, Frac)> = Vec::new();
    for event in voice.drain(..) {
        if let Some(t) = &event.tuplet
            && touched.contains(&t.id)
        {
            let span = (event.time, event.time + event.length);
            match tuplet_spans.last_mut() {
                Some(last) if last.1 == span.0 => last.1 = span.1,
                _ => tuplet_spans.push(span),
            }
            continue;
        }
        let e_end = event.time + event.length;
        if event.length.is_zero() || e_end <= start || event.time >= end {
            out.push(event);
            continue;
        }
        if event.time < start {
            let mut head = event.clone();
            head.length = start - event.time;
            head.written = single(head.length);
            if let Kind::Note { pitches, .. } = &mut head.kind {
                pitches.iter_mut().for_each(|(_, tie)| *tie = false);
            }
            head.post.retain(|p| !matches!(p, Post::SlurEnd | Post::HairpinEnd));
            out.push(head);
        }
        if e_end > end {
            out.push(rest(end, e_end - end));
        }
    }
    for (a, b) in tuplet_spans {
        if a < start {
            out.push(rest(a, start - a));
        }
        if b > end {
            out.push(rest(end, b - end));
        }
    }
    if start > voice_end {
        out.push(rest(voice_end, start - voice_end));
    }
    out.extend(new);
    out.sort_by(|a, b| a.time.cmp(&b.time).then((!a.length.is_zero()).cmp(&!b.length.is_zero())));
    *voice = out;
}

/// The one written value of a length, or (0, 0) when it takes several.
fn single(length: Frac) -> (i32, u32) {
    let values = note_values(length);
    if values.len() == 1 { values[0] } else { (0, 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(source: &str) -> Editor {
        Editor::new(crate::read_lilypond(source).unwrap())
    }

    fn ly(editor: &Editor) -> String {
        crate::write::write(&editor.score).split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn letter(c: char) -> Command {
        Command::Pitch { step: "cdefgab".find(c).unwrap() as i32, direction: Direction::Nearest }
    }

    #[test]
    fn note_input_overwrites() {
        let mut e = Editor::new(Editor::blank());
        e.apply(Command::StartInput);
        for c in "cdef".chars() {
            e.apply(letter(c));
        }
        assert_eq!(ly(&e), "{ \\time 4/4 c''4 d'' e'' f'' }");
        // Eighths, a sharp, a chord.
        e.apply(Command::Duration(5));
        e.apply(Command::Accidental(1));
        e.apply(letter('g'));
        e.apply(Command::ToggleChord);
        e.apply(letter('b'));
        e.apply(Command::ToggleChord);
        e.apply(Command::Advance);
        assert_eq!(ly(&e), "{ \\time 4/4 c''4 d'' e'' f'' | <gis'' b''>8 r r4 r2 }");
        // Undo the chord's second note and the sharp note.
        e.apply(Command::Undo);
        e.apply(Command::Undo);
        assert_eq!(ly(&e), "{ \\time 4/4 c''4 d'' e'' f'' }");
    }

    #[test]
    fn overwriting_cuts() {
        let mut e = editor("{ c'2 d'2 }");
        e.apply(Command::Place(Caret { staff: 0, voice: 0, time: Frac::new(1, 4) }));
        e.apply(letter('e'));
        // c' shortened, e' written, d' untouched.
        assert_eq!(ly(&e), "{ c'4 e' d'2 }");
        e.apply(Command::Duration(7));
        e.apply(Command::Place(Caret { staff: 0, voice: 0, time: Frac::new(1, 4) }));
        e.apply(letter('f'));
        // A half from beat 2 ends inside d'2: its rest is a quarter.
        assert_eq!(ly(&e), "{ c'4 f'2 r4 }");
    }

    #[test]
    fn selection_edits() {
        let mut e = editor("{ \\key g \\major c''4 e'' g'' c''' }");
        let id = e.score.staves[0].voices[0][0].id.clone();
        e.apply(Command::Select { staff: 0, voice: 0, id, extend: false });
        e.apply(Command::Transpose { how: Transpose::Step, by: 3 });
        assert_eq!(ly(&e), "{ \\key g \\major fis''4 e'' g'' c''' }");
        e.apply(Command::Transpose { how: Transpose::Chromatic, by: -1 });
        assert_eq!(ly(&e), "{ \\key g \\major f''4 e'' g'' c''' }");
        e.apply(Command::Move { by: 1, extend: true });
        e.apply(Command::Articulation("stacc"));
        assert_eq!(ly(&e), "{ \\key g \\major f''4-. e''-. g'' c''' }");
        e.apply(Command::SlurStart);
        assert_eq!(ly(&e), "{ \\key g \\major f''4-.( e''-.) g'' c''' }");
        e.apply(Command::Delete);
        assert_eq!(ly(&e), "{ \\key g \\major r2 g''4 c''' }");
    }

    #[test]
    fn ties_triplets_and_popovers() {
        let mut e = Editor::new(Editor::blank());
        e.apply(Command::StartInput);
        e.apply(Command::Duration(7));
        e.apply(letter('g'));
        e.apply(Command::Tie);
        assert_eq!(ly(&e), "{ \\time 4/4 g'2~ g' }");
        e.apply(Command::Duration(5));
        e.apply(Command::TupletStart);
        for c in "abc".chars() {
            e.apply(letter(c));
        }
        e.apply(letter('d'));
        assert!(ly(&e).contains("\\tuplet 3/2 { a'8 b' c'' } d''"), "{}", ly(&e));
        e.apply(Command::Time { count: 3, unit: 4 });
        e.apply(Command::Key { fifths: -1, mode: "major" });
        e.apply(Command::Dynamic("mf".into()));
        let text = ly(&e);
        assert!(text.contains("\\time 3/4") && text.contains("\\key f \\major") && text.contains("d''\\mf"), "{text}");
        // What it writes reads back.
        crate::read_lilypond(&crate::write::write(&e.score)).unwrap();
    }

    #[test]
    fn popovers() {
        assert_eq!(parse_popover(Popover::Key, "G"), Ok(Command::Key { fifths: 1, mode: "major" }));
        assert_eq!(parse_popover(Popover::Key, "F#m"), Ok(Command::Key { fifths: 3, mode: "minor" }));
        assert_eq!(parse_popover(Popover::Key, "Bb"), Ok(Command::Key { fifths: -2, mode: "major" }));
        assert_eq!(parse_popover(Popover::Key, "Eb"), Ok(Command::Key { fifths: -3, mode: "major" }));
        assert_eq!(parse_popover(Popover::Key, "d dorian"), Ok(Command::Key { fifths: 0, mode: "dorian" }));
        assert_eq!(parse_popover(Popover::Time, "6/8"), Ok(Command::Time { count: 6, unit: 8 }));
        assert_eq!(parse_popover(Popover::Time, "c"), Ok(Command::Time { count: 4, unit: 4 }));
        assert!(parse_popover(Popover::Time, "3/5").is_err());
        assert_eq!(parse_popover(Popover::Clef, "Bass"), Ok(Command::Clef("bass")));
        assert_eq!(parse_popover(Popover::Dynamic, "mf"), Ok(Command::Dynamic("mf".into())));
        assert_eq!(parse_popover(Popover::Dynamic, "<"), Ok(Command::Crescendo));
        assert_eq!(parse_popover(Popover::Tempo, "Allegro 132"), Ok(Command::Tempo { text: Some("Allegro".into()), bpm: Some(132) }));
        assert_eq!(parse_popover(Popover::Tempo, "q=96"), Ok(Command::Tempo { text: None, bpm: Some(96) }));
        assert!(parse_popover(Popover::Key, "h").is_err());
    }

    #[test]
    fn clicks_write_notes() {
        let mut e = Editor::new(crate::read_lilypond("{ \\key d \\major c''1 }").unwrap());
        e.apply(Command::StartInput);
        // f'' in D major is F sharp, at the bar's third beat.
        e.apply(Command::WriteAt { caret: Caret { staff: 0, voice: 0, time: Frac::new(1, 2) }, diatonic: 5 * 7 + 3 });
        assert_eq!(ly(&e), "{ \\key d \\major c''2 fis''4 r }");
        // A chord: a second click at the same beat adds to it.
        e.apply(Command::ToggleChord);
        e.apply(Command::WriteAt { caret: Caret { staff: 0, voice: 0, time: Frac::new(1, 4) }, diatonic: 5 * 7 });
        e.apply(Command::WriteAt { caret: Caret { staff: 0, voice: 0, time: Frac::new(1, 4) }, diatonic: 5 * 7 + 2 });
        assert_eq!(ly(&e), "{ \\key d \\major c''4 <cis'' e''> fis'' r }");
    }

    #[test]
    fn spelling() {
        assert_eq!(spell(66, 1, 1), Pitch { step: 3, alter: 1, octave: 4, forced: false });
        assert_eq!(spell(70, -1, 1), Pitch { step: 6, alter: -1, octave: 4, forced: false });
        assert_eq!(spell(61, 0, -1), Pitch { step: 1, alter: -1, octave: 4, forced: false });
        assert_eq!(spell(60, 0, 1), Pitch { step: 0, alter: 0, octave: 4, forced: false });
    }
}
