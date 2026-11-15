//! A score laid out in time: staves of voices of events, each at its start
//! (in whole notes from the beginning), with the marks that span the score
//! (meters, tempos, repeats, chord symbols). Built from resolved LilyPond
//! music by [`build`].

use crate::frac::Frac;
use crate::lilypond::ast::*;
use crate::lilypond::parse::{DOCS, Error};
use std::collections::HashSet;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Note {
        pitches: Vec<(Pitch, bool)>,
        chord: bool,
    },
    Rest,
    Space,
    /// `R`: whole bars of rest.
    BarRest,
    Clef(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tuplet {
    pub id: u32,
    pub num: i64,
    pub den: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub time: Frac,
    pub length: Frac,
    /// The written value (`log`, dots); inside a tuplet, before scaling.
    pub written: (i32, u32),
    pub tuplet: Option<Tuplet>,
    /// A grace note (no length, just before the note it graces): the
    /// LilyPond command it was written with (`acciaccatura`…).
    pub grace: Option<&'static str>,
    pub kind: Kind,
    pub post: Vec<Post>,
    /// Its MEI `xml:id`, from where it's written.
    pub id: String,
    pub span: Range<usize>,
    /// Syllables by verse (1-based).
    pub lyrics: Vec<(u32, Syllable)>,
}

#[derive(Clone, Debug, Default)]
pub struct Staff {
    pub voices: Vec<Vec<Event>>,
    /// Key changes: when, sharps (+) or flats (−), mode.
    pub keys: Vec<(Frac, i32, &'static str)>,
    /// `instrumentName` and `shortInstrumentName`, printed left of it.
    pub name: Option<String>,
    pub short_name: Option<String>,
    /// `midiInstrument`: the General MIDI name of what plays it
    /// ([`crate::instruments`]).
    pub midi_instrument: Option<String>,
    /// A `\new Dynamics` line under it: its marks (dynamics, hairpins,
    /// pedal) at their times, in time order.
    pub marks: Vec<(Frac, Post)>,
    /// The line's `pedalSustainStyle`: `text`, `bracket` or `mixed`.
    pub pedal_style: Option<String>,
}

impl Staff {
    pub fn end(&self) -> Frac {
        self.voices.iter().filter_map(|v| v.last()).map(|e| e.time + e.length).max().unwrap_or(Frac::ZERO)
    }
}

#[derive(Clone, Debug)]
pub struct Group {
    pub first: usize,
    pub last: usize,
    pub brace: bool,
    /// A `ChoirStaff`: its staves are voices.
    pub choir: bool,
}

#[derive(Clone, Debug)]
pub struct Tempo {
    pub time: Frac,
    pub text: Option<String>,
    pub unit: Option<(i32, u32)>,
    pub bpm: Option<u32>,
}

/// A chord symbol above the top staff.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordMark {
    pub time: Frac,
    pub length: Frac,
    /// As shown (`G7`).
    pub text: String,
    /// As written in `\chordmode` (`g:7`).
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub struct Score {
    pub header: Vec<(String, String)>,
    pub staves: Vec<Staff>,
    pub groups: Vec<Group>,
    pub meters: Vec<(Frac, u32, u32)>,
    pub partial: Option<Frac>,
    pub tempos: Vec<Tempo>,
    pub chords: Vec<ChordMark>,
    /// `\bar "…"` at a time.
    pub bars: Vec<(Frac, String)>,
    pub repeat_starts: Vec<Frac>,
    pub repeat_ends: Vec<Frac>,
    /// Volta brackets: start, end, label.
    pub endings: Vec<(Frac, Frac, String)>,
}

impl Score {
    /// The staves an instrument plays: a brace group's (a piano's hands),
    /// else the staff alone.
    pub fn instrument_staves(&self, staff: usize) -> std::ops::RangeInclusive<usize> {
        match self.groups.iter().find(|g| g.brace && g.first <= staff && staff <= g.last) {
            Some(group) => group.first..=group.last,
            None => staff..=staff,
        }
    }

    /// Dynamics-line marks that apply to `staff`: its instrument's lines
    /// (a piano's dynamics, written between its staves, are both hands').
    pub fn line_marks(&self, staff: usize) -> Vec<(Frac, &Post)> {
        let mut out: Vec<(Frac, &Post)> =
            self.instrument_staves(staff).filter_map(|s| self.staves.get(s)).flat_map(|s| s.marks.iter().map(|(t, p)| (*t, p))).collect();
        out.sort_by_key(|m| m.0);
        out
    }

    /// The sustain pedal of `staff`'s instrument: (time, down), from its
    /// notes' marks and its Dynamics lines, in time order with ups before
    /// downs at one time.
    pub fn pedal(&self, staff: usize) -> Vec<(Frac, bool)> {
        let mut out: Vec<(Frac, bool)> = Vec::new();
        let mut add = |time: Frac, post: &Post| match post {
            Post::SustainOn => out.push((time, true)),
            Post::SustainOff => out.push((time, false)),
            _ => {}
        };
        for s in self.instrument_staves(staff) {
            let Some(found) = self.staves.get(s) else { continue };
            for event in found.voices.iter().flatten() {
                for post in &event.post {
                    add(event.time, post);
                }
            }
            for (time, post) in &found.marks {
                add(*time, post);
            }
        }
        out.sort();
        out.dedup();
        out
    }

    pub fn header(&self, key: &str) -> Option<&str> {
        self.header.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// The meter at `time`: (count, unit), 4/4 before any.
    pub fn meter_at(&self, time: Frac) -> (u32, u32) {
        self.meters.iter().rev().find(|m| m.0 <= time).map(|m| (m.1, m.2)).unwrap_or((4, 4))
    }

    /// Where each bar starts, the pickup's short bar first, up to the end
    /// of the music (at least one bar); the last entry is the final barline.
    pub fn barlines(&self) -> Vec<Frac> {
        let end = self.end();
        let mut lines = vec![Frac::ZERO];
        let mut t = Frac::ZERO;
        loop {
            let (count, unit) = self.meter_at(t);
            let mut length = Frac::new(count as i64, unit as i64);
            if lines.len() == 1
                && let Some(partial) = self.partial
                && partial > Frac::ZERO
                && partial < length
            {
                length = partial;
            }
            t = t + length;
            lines.push(t);
            if t >= end || lines.len() > 5000 {
                return lines;
            }
        }
    }

    pub fn end(&self) -> Frac {
        let chords = self.chords.last().map(|c| c.time + c.length).unwrap_or(Frac::ZERO);
        self.staves.iter().map(Staff::end).max().unwrap_or(Frac::ZERO).max(chords)
    }
}

/// The most events a snippet may hold.
pub const MAX_EVENTS: usize = 20_000;

#[derive(Clone, Copy)]
struct Place {
    staff: Option<usize>,
    voice: usize,
}

struct Builder {
    score: Score,
    implicit: Option<usize>,
    tuplet: Option<(Tuplet, Frac)>,
    next_tuplet: u32,
    ids: HashSet<String>,
    events: usize,
    /// Events in creation order: (staff, voice, index).
    order: Vec<(usize, usize, usize)>,
    chord_end: Frac,
    /// Named contexts (`\new Voice = "s"`): the events they made, as a
    /// range of `order`.
    named: std::collections::HashMap<String, std::ops::Range<usize>>,
    /// `\lyricsto "s"` lyrics, attached once all the music is laid out.
    lyrics_to: Vec<(String, Vec<Syllable>)>,
    /// Inside a `\new Dynamics`: the staff its marks go under (`None`
    /// before any staff, kept in `orphan_marks` for the first).
    line: Option<Option<usize>>,
    /// Inside a `\grace` (or its kin): the command.
    grace: Option<&'static str>,
    orphan_marks: Vec<(Frac, Post)>,
}

pub fn build(header: Vec<(String, String)>, music: &[Music]) -> Result<Score, Error> {
    let mut builder = Builder {
        score: Score { header, ..Default::default() },
        implicit: None,
        tuplet: None,
        next_tuplet: 0,
        ids: HashSet::new(),
        events: 0,
        order: Vec::new(),
        chord_end: Frac::ZERO,
        named: Default::default(),
        lyrics_to: Vec::new(),
        line: None,
        grace: None,
        orphan_marks: Vec::new(),
    };
    // Several top-level expressions sound together (chord names beside a
    // melody, say).
    let place = Place { staff: None, voice: 0 };
    let mut voice_parts = 0;
    for item in music {
        let voice = if creates_context(item) { 0 } else { voice_parts };
        if !creates_context(item) {
            voice_parts += 1;
        }
        builder.run(item, Place { voice, ..place }, Frac::ZERO)?;
    }
    // Lyrics for named voices, a verse each, in the order written.
    let mut verses: std::collections::HashMap<String, u32> = Default::default();
    for (voice, syllables) in std::mem::take(&mut builder.lyrics_to) {
        if let Some(range) = builder.named.get(&voice).cloned() {
            let verse = verses.entry(voice).or_insert(0);
            *verse += 1;
            builder.attach_lyrics(range, std::slice::from_ref(&syllables), *verse);
        }
    }
    if builder.score.staves.is_empty() || builder.score.staves.iter().all(|s| s.voices.iter().all(|v| v.is_empty())) {
        if builder.score.chords.is_empty() {
            return Err(Error { message: "there are no notes".into(), span: 0..0 });
        }
        // Chord names alone get an empty staff to sit on.
        let end = builder.chord_end;
        let staff = builder.staff(None);
        builder.push(
            staff,
            0,
            Frac::ZERO,
            Event {
                grace: None,
                time: Frac::ZERO,
                length: end,
                written: (0, 0),
                tuplet: None,
                kind: Kind::Space,
                post: Vec::new(),
                id: "s0".into(),
                span: 0..0,
                lyrics: Vec::new(),
            },
        )?;
    }
    let orphans = std::mem::take(&mut builder.orphan_marks);
    let mut score = builder.score;
    if let Some(first) = score.staves.first_mut() {
        first.marks.extend(orphans);
    }
    // A `\tempo` written in each staff's part is one tempo.
    score.tempos.sort_by_key(|t| t.time);
    score.tempos.dedup_by(|a, b| a.time == b.time && a.text == b.text && a.bpm == b.bpm && a.unit == b.unit);
    score.meters.sort_by_key(|m| m.0);
    score.meters.dedup_by_key(|m| m.0);
    score.chords.retain(|c| !c.text.is_empty());
    for staff in &mut score.staves {
        staff.marks.sort_by_key(|m| m.0);
        staff.keys.sort_by_key(|k| k.0);
        staff.keys.dedup_by_key(|k| k.0);
        // A voice nothing was written in.
        if staff.voices.is_empty() {
            staff.voices.push(Vec::new());
        }
    }
    Ok(score)
}

fn creates_context(music: &Music) -> bool {
    match music {
        Music::Context { kind, .. } => *kind != ContextKind::Voice,
        Music::LyricsTo { .. } | Music::LyricsBlock(_) => true,
        Music::Chords(_) => true,
        Music::Lyrics { music, .. } => creates_context(music),
        _ => false,
    }
}

impl Builder {
    fn staff(&mut self, staff: Option<usize>) -> usize {
        if let Some(staff) = staff {
            return staff;
        }
        *self.implicit.get_or_insert_with(|| {
            self.score.staves.push(Staff::default());
            self.score.staves.len() - 1
        })
    }

    fn unique_id(&mut self, base: String) -> String {
        if self.ids.insert(base.clone()) {
            return base;
        }
        (2..).map(|n| format!("{base}-u{n}")).find(|id| self.ids.insert(id.clone())).unwrap()
    }

    fn push(&mut self, staff: usize, voice: usize, time: Frac, event: Event) -> Result<(), Error> {
        self.events += 1;
        if self.events > MAX_EVENTS {
            return Err(Error { message: format!("the music has more than {MAX_EVENTS} notes"), span: event.span });
        }
        let voices = &mut self.score.staves[staff].voices;
        while voices.len() <= voice {
            voices.push(Vec::new());
        }
        let list = &mut voices[voice];
        let end = list.last().map(|e| e.time + e.length).unwrap_or(Frac::ZERO);
        if end < time {
            list.push(Event {
                grace: None,
                time: end,
                length: time - end,
                written: (0, 0),
                tuplet: None,
                kind: Kind::Space,
                post: Vec::new(),
                id: String::new(),
                span: 0..0,
                lyrics: Vec::new(),
            });
        }
        list.push(event);
        self.order.push((staff, voice, list.len() - 1));
        Ok(())
    }

    fn timed(&mut self, duration: &Duration) -> (Frac, Option<Tuplet>) {
        match &self.tuplet {
            Some((tuplet, factor)) => (duration.length() * *factor, Some(tuplet.clone())),
            None => (duration.length(), None),
        }
    }

    fn run(&mut self, music: &Music, place: Place, time: Frac) -> Result<Frac, Error> {
        Ok(match music {
            Music::Sequential(items) => {
                let mut t = time;
                for item in items {
                    t = self.run(item, place, t)?;
                }
                t
            }
            Music::Simultaneous { parts, voices: _ } => {
                let mut end = time;
                let mut voice_parts = 0;
                for part in parts {
                    let voice = if creates_context(part) {
                        place.voice
                    } else {
                        voice_parts += 1;
                        place.voice + voice_parts - 1
                    };
                    end = end.max(self.run(part, Place { voice, ..place }, time)?);
                }
                end
            }
            Music::Note(note) => {
                if self.line.is_some() {
                    return Err(Error {
                        message: format!("a Dynamics line holds spacer rests with marks (s1\\f), not notes — see {DOCS}"),
                        span: note.span.clone(),
                    });
                }
                let staff = self.staff(place.staff);
                let (length, tuplet) = if self.grace.is_some() { (Frac::ZERO, None) } else { self.timed(&note.duration) };
                let prefix = if note.chord { "c" } else { "n" };
                let id = self.unique_id(format!("{prefix}{}", note.span.start));
                let event = Event {
                    time,
                    length,
                    written: (note.duration.log, note.duration.dots),
                    tuplet,
                    grace: self.grace,
                    kind: Kind::Note { pitches: note.pitches.clone(), chord: note.chord },
                    post: note.post.clone(),
                    id,
                    span: note.span.clone(),
                    lyrics: Vec::new(),
                };
                self.push(staff, place.voice, time, event)?;
                time + length
            }
            Music::Rest { kind, duration, post, span } => {
                if let Some(line) = self.line {
                    let (length, _) = self.timed(duration);
                    let marks = post
                        .iter()
                        .filter(|p| !matches!(p, Post::Tie | Post::BeamStart | Post::BeamEnd | Post::SlurStart | Post::SlurEnd))
                        .map(|p| (time, p.clone()));
                    match line {
                        Some(staff) => self.score.staves[staff].marks.extend(marks),
                        None => self.orphan_marks.extend(marks),
                    }
                    return Ok(time + length);
                }
                // A rest among grace notes takes no time and isn't drawn.
                if self.grace.is_some() {
                    return Ok(time);
                }
                let staff = self.staff(place.staff);
                let (length, tuplet) = self.timed(duration);
                let kind = match kind {
                    RestKind::Rest => Kind::Rest,
                    RestKind::Space => Kind::Space,
                    RestKind::Bars => Kind::BarRest,
                };
                let id = self.unique_id(format!("r{}", span.start));
                let event = Event {
                    grace: None,
                    time,
                    length,
                    written: (duration.log, duration.dots),
                    tuplet,
                    kind,
                    post: post.clone(),
                    id,
                    span: span.clone(),
                    lyrics: Vec::new(),
                };
                self.push(staff, place.voice, time, event)?;
                time + length
            }
            Music::BarCheck => time,
            Music::Relative { body, .. } | Music::Fixed { body, .. } => self.run(body, place, time)?,
            Music::Context { kind, name, with, body } => {
                let before = self.order.len();
                let end = self.run_context(*kind, with, body, place, time)?;
                if let Some(name) = name {
                    self.named.insert(name.clone(), before..self.order.len());
                }
                end
            }
            Music::LyricsBlock(_) => time,
            Music::LyricsTo { voice, lyrics } => {
                if let Music::LyricsBlock(syllables) = lyrics.as_ref() {
                    self.lyrics_to.push((voice.clone(), syllables.clone()));
                }
                time
            }

            Music::Chords(symbols) => {
                let mut t = time;
                for symbol in symbols {
                    self.score.chords.push(ChordMark {
                        time: t,
                        length: symbol.duration.length(),
                        text: symbol.text.clone(),
                        name: symbol.name.clone(),
                    });
                    t = t + symbol.duration.length();
                }
                self.chord_end = self.chord_end.max(t);
                t
            }
            Music::Repeat { volta, times, body, alternatives } => {
                if *volta {
                    if time > Frac::ZERO {
                        self.score.repeat_starts.push(time);
                    }
                    let mut end = self.run(body, place, time)?;
                    if alternatives.is_empty() {
                        if *times > 1 {
                            self.score.repeat_ends.push(end);
                        }
                    } else {
                        let count = alternatives.len();
                        for (index, alternative) in alternatives.iter().enumerate() {
                            let start = end;
                            end = self.run(alternative, place, start)?;
                            // The first alternative serves every pass but the
                            // ones the later alternatives take.
                            let label = if index == 0 && (*times as usize) > count {
                                (1..=(*times as usize - count + 1)).map(|n| n.to_string()).collect::<Vec<_>>().join(", ")
                            } else {
                                (index + 1 + (*times as usize).saturating_sub(count)).to_string()
                            };
                            self.score.endings.push((start, end, label));
                            if index + 1 < count {
                                self.score.repeat_ends.push(end);
                            }
                        }
                    }
                    end
                } else {
                    let mut t = time;
                    let count = alternatives.len();
                    for pass in 0..*times as usize {
                        t = self.run(body, place, t)?;
                        if count > 0 {
                            let index = (pass + count).saturating_sub(*times as usize);
                            t = self.run(&alternatives[index.min(count - 1)], place, t)?;
                        }
                    }
                    t
                }
            }
            Music::Tuplet { num, den, body } => {
                if self.tuplet.is_some() {
                    return Err(Error { message: format!("tuplets inside tuplets aren't read — see {DOCS}"), span: 0..0 });
                }
                self.next_tuplet += 1;
                self.tuplet = Some((Tuplet { id: self.next_tuplet, num: *num, den: *den }, Frac::new(*den, *num)));
                let end = self.run(body, place, time);
                self.tuplet = None;
                end?
            }
            Music::Grace { kind, body } => {
                if self.line.is_some() {
                    return Ok(time);
                }
                let outer = self.grace.replace(kind);
                let end = self.run(body, place, time);
                self.grace = outer;
                end?;
                time
            }
            Music::Lyrics { music, verses } => {
                let before = self.order.len();
                let end = self.run(music, place, time)?;
                self.attach_lyrics(before..self.order.len(), verses, 1);
                end
            }
            Music::Key { .. } | Music::Clef(_) if self.line.is_some() => time,
            Music::Key { fifths, mode } => {
                let staff = self.staff(place.staff);
                self.score.staves[staff].keys.push((time, *fifths, mode));
                time
            }
            Music::Time { count, unit } => {
                self.score.meters.push((time, *count, *unit));
                time
            }
            Music::Clef(clef) => {
                let staff = self.staff(place.staff);
                let id = self.unique_id(format!("k{}", self.events));
                let event = Event {
                    grace: None,
                    time,
                    length: Frac::ZERO,
                    written: (0, 0),
                    tuplet: None,
                    kind: Kind::Clef(clef),
                    post: Vec::new(),
                    id,
                    span: 0..0,
                    lyrics: Vec::new(),
                };
                self.push(staff, place.voice, time, event)?;
                time
            }
            Music::Tempo { text, unit, bpm } => {
                self.score.tempos.push(Tempo { time, text: text.clone(), unit: unit.map(|d| (d.log, d.dots)), bpm: *bpm });
                time
            }
            Music::Partial(duration) => {
                if time == Frac::ZERO {
                    self.score.partial = Some(duration.length());
                }
                time
            }
            Music::Bar(bar) => {
                self.score.bars.push((time, bar.clone()));
                time
            }
            Music::Variable(name, span) => return Err(Error { message: format!("\\{name} isn't defined"), span: span.clone() }),
        })
    }

    fn run_context(&mut self, kind: ContextKind, with: &[(String, String)], body: &Music, place: Place, time: Frac) -> Result<Frac, Error> {
        Ok(match kind {
            ContextKind::Staff => {
                let setting = |key: &str| with.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).filter(|v| !v.is_empty());
                self.score.staves.push(Staff {
                    name: setting("instrumentName"),
                    short_name: setting("shortInstrumentName"),
                    midi_instrument: setting("midiInstrument"),
                    ..Staff::default()
                });
                let staff = self.score.staves.len() - 1;
                self.run(body, Place { staff: Some(staff), voice: 0 }, time)?
            }
            ContextKind::PianoStaff | ContextKind::GrandStaff | ContextKind::StaffGroup | ContextKind::ChoirStaff => {
                let first = self.score.staves.len();
                let end = self.run(body, Place { staff: None, voice: 0 }, time)?;
                if self.score.staves.len() > first {
                    let brace = matches!(kind, ContextKind::PianoStaff | ContextKind::GrandStaff);
                    let choir = kind == ContextKind::ChoirStaff;
                    self.score.groups.push(Group { first, last: self.score.staves.len() - 1, brace, choir });
                }
                end
            }
            ContextKind::Voice => {
                // `<< \new Voice { } \new Voice { } >>`: each part has its own voice.
                let staff = self.staff(place.staff);
                self.run(body, Place { staff: Some(staff), voice: place.voice }, time)?
            }
            ContextKind::ChordNames => self.run(body, place, time)?,
            ContextKind::Dynamics => {
                let staff = self.score.staves.len().checked_sub(1);
                if let Some(staff) = staff
                    && let Some((_, style)) = with.iter().find(|(k, _)| k == "pedalSustainStyle")
                {
                    self.score.staves[staff].pedal_style = Some(style.clone());
                }
                let outer = self.line.replace(staff);
                let end = self.run(body, place, time);
                self.line = outer;
                end?
            }
        })
    }

    /// Gives each note the music made since `before` a syllable, in its
    /// first voice: tied-to notes and notes inside a slur hold the last one.
    fn attach_lyrics(&mut self, made: std::ops::Range<usize>, verses: &[Vec<Syllable>], first_verse: u32) {
        let made: Vec<(usize, usize, usize)> = self.order[made].to_vec();
        let Some(&(staff, voice, _)) = made.iter().find(|(s, v, i)| matches!(self.score.staves[*s].voices[*v][*i].kind, Kind::Note { .. }))
        else {
            return;
        };
        let indices: Vec<usize> = made.iter().filter(|(s, v, _)| *s == staff && *v == voice).map(|(_, _, i)| *i).collect();
        let events = &mut self.score.staves[staff].voices[voice];
        // Which notes start a syllable.
        let mut singable = Vec::new();
        let (mut in_slur, mut tied) = (false, false);
        for &index in &indices {
            let event = &events[index];
            let Kind::Note { pitches, .. } = &event.kind else { continue };
            let starts = !tied && !in_slur;
            if starts {
                singable.push(index);
            }
            tied = pitches.iter().all(|(_, tie)| *tie);
            if event.post.contains(&Post::SlurStart) {
                in_slur = true;
            }
            if event.post.contains(&Post::SlurEnd) {
                in_slur = false;
            }
        }
        for (verse, syllables) in verses.iter().enumerate() {
            for (syllable, &index) in syllables.iter().zip(&singable) {
                if !syllable.skip {
                    events[index].lyrics.push((verse as u32 + first_verse, syllable.clone()));
                }
            }
        }
    }
}
