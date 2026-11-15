//! Puts variables in place and makes every pitch absolute (`octave` 4 is
//! middle C's), in the order the text is written, as LilyPond does before
//! anything is unfolded.

use super::ast::*;
use super::parse::{DOCS, Error};

pub fn resolve(file: &File) -> Result<Vec<Music>, Error> {
    let mut music = Vec::new();
    for item in &file.music {
        let mut item = substitute(item, &file.variables, 0)?;
        absolute(&mut item, &mut None, Mode::Absolute);
        music.push(item);
    }
    Ok(music)
}

fn substitute(music: &Music, variables: &[(String, Music)], depth: usize) -> Result<Music, Error> {
    if depth > 16 {
        return Err(Error { message: "variables nest too deeply".into(), span: 0..0 });
    }
    let sub = |m: &Music| substitute(m, variables, depth);
    Ok(match music {
        Music::Variable(name, span) => {
            let Some((_, value)) = variables.iter().rev().find(|(n, _)| n == name) else {
                return Err(Error { message: format!("\\{name} isn't defined — see {DOCS}"), span: span.clone() });
            };
            substitute(value, variables, depth + 1)?
        }
        Music::Sequential(items) => Music::Sequential(items.iter().map(sub).collect::<Result<_, _>>()?),
        Music::Simultaneous { parts, voices } => {
            Music::Simultaneous { parts: parts.iter().map(sub).collect::<Result<_, _>>()?, voices: *voices }
        }
        Music::Relative { start, body } => Music::Relative { start: *start, body: Box::new(sub(body)?) },
        Music::Fixed { start, body } => Music::Fixed { start: *start, body: Box::new(sub(body)?) },
        Music::Context { kind, name, with, body } => {
            Music::Context { kind: *kind, name: name.clone(), with: with.clone(), body: Box::new(sub(body)?) }
        }
        Music::LyricsTo { voice, lyrics } => Music::LyricsTo { voice: voice.clone(), lyrics: Box::new(sub(lyrics)?) },
        Music::Repeat { volta, times, body, alternatives } => Music::Repeat {
            volta: *volta,
            times: *times,
            body: Box::new(sub(body)?),
            alternatives: alternatives.iter().map(sub).collect::<Result<_, _>>()?,
        },
        Music::Tuplet { num, den, body } => Music::Tuplet { num: *num, den: *den, body: Box::new(sub(body)?) },
        Music::Grace { kind, body } => Music::Grace { kind, body: Box::new(sub(body)?) },
        Music::Lyrics { music, verses } => Music::Lyrics { music: Box::new(sub(music)?), verses: verses.clone() },
        other => other.clone(),
    })
}

#[derive(Clone, Copy)]
enum Mode {
    Absolute,
    /// Octave marks count from this octave.
    Fixed(i32),
    Relative,
}

/// LilyPond's absolute octaves: `c` is C3, `c'` middle C.
const BASE_OCTAVE: i32 = 3;

/// The pitch nearest `last` (within a fourth by letter), then moved by its
/// octave marks.
fn relative_to(pitch: &mut Pitch, last: &Pitch) {
    let marks = pitch.octave;
    let mut diff = (pitch.step - last.step).rem_euclid(7);
    if diff > 3 {
        diff -= 7;
    }
    let diatonic = last.diatonic() + diff;
    pitch.octave = diatonic.div_euclid(7) + marks;
}

fn absolute(music: &mut Music, last: &mut Option<Pitch>, mode: Mode) {
    match music {
        Music::Note(note) => {
            let mut chord_last = None;
            for (index, (pitch, _)) in note.pitches.iter_mut().enumerate() {
                match mode {
                    Mode::Absolute => pitch.octave += BASE_OCTAVE,
                    Mode::Fixed(octave) => pitch.octave += octave,
                    Mode::Relative => {
                        // A chord's notes follow one another; the next note
                        // follows the chord's first.
                        let reference = if index == 0 { last.unwrap_or(F3) } else { chord_last.unwrap_or(F3) };
                        relative_to(pitch, &reference);
                        if index == 0 {
                            *last = Some(*pitch);
                        }
                        chord_last = Some(*pitch);
                    }
                }
            }
        }
        Music::Relative { start, body } => {
            let mut reference = match start {
                Some(pitch) => Pitch { octave: pitch.octave + BASE_OCTAVE, ..*pitch },
                // `\relative { … }`: the first note reads as absolute.
                None => F3,
            };
            reference.forced = false;
            let mut inner = Some(reference);
            absolute(body, &mut inner, Mode::Relative);
            let body = std::mem::replace(body.as_mut(), Music::Sequential(Vec::new()));
            *music = body;
        }
        Music::Fixed { start, body } => {
            let octave = start.octave + BASE_OCTAVE;
            absolute(body, &mut None, Mode::Fixed(octave));
            let body = std::mem::replace(body.as_mut(), Music::Sequential(Vec::new()));
            *music = body;
        }
        Music::Sequential(items) => items.iter_mut().for_each(|m| absolute(m, last, mode)),
        Music::Simultaneous { parts, .. } => parts.iter_mut().for_each(|m| absolute(m, last, mode)),
        Music::Context { body, .. } | Music::Tuplet { body, .. } | Music::Grace { body, .. } => absolute(body, last, mode),
        Music::Repeat { body, alternatives, .. } => {
            absolute(body, last, mode);
            alternatives.iter_mut().for_each(|m| absolute(m, last, mode));
        }
        Music::Lyrics { music, .. } => absolute(music, last, mode),
        // A key's tonic doesn't move the relative pitch.
        _ => {}
    }
}

/// `f` in absolute octaves: relative to it, unmarked notes land where
/// absolute mode puts them.
const F3: Pitch = Pitch { step: 3, alter: 0, octave: BASE_OCTAVE, forced: false };

#[cfg(test)]
mod tests {
    use super::super::parse::parse;
    use super::*;

    fn pitches(source: &str) -> Vec<(i32, i32)> {
        let music = resolve(&parse(source).unwrap()).unwrap();
        let mut out = Vec::new();
        fn walk(m: &Music, out: &mut Vec<(i32, i32)>) {
            match m {
                Music::Note(n) => out.extend(n.pitches.iter().map(|(p, _)| (p.step, p.octave))),
                Music::Sequential(items) => items.iter().for_each(|i| walk(i, out)),
                Music::Simultaneous { parts, .. } => parts.iter().for_each(|i| walk(i, out)),
                Music::Context { body, .. } | Music::Tuplet { body, .. } | Music::Grace { body, .. } => walk(body, out),
                Music::Repeat { body, alternatives, .. } => {
                    walk(body, out);
                    alternatives.iter().for_each(|i| walk(i, out));
                }
                Music::Lyrics { music, .. } => walk(music, out),
                _ => {}
            }
        }
        music.iter().for_each(|m| walk(m, &mut out));
        out
    }

    #[test]
    fn octaves() {
        assert_eq!(pitches("{ c c' c'' b, }"), vec![(0, 3), (0, 4), (0, 5), (6, 2)]);
        assert_eq!(pitches("\\relative c'' { c b d g, c' }"), vec![(0, 5), (6, 4), (1, 5), (4, 4), (0, 6)]);
        assert_eq!(pitches("\\relative { c'' d }"), vec![(0, 5), (1, 5)]);
        assert_eq!(pitches("\\relative c' { <c e g> <f a c> }"), vec![(0, 4), (2, 4), (4, 4), (3, 4), (5, 4), (0, 5)]);
        assert_eq!(pitches("\\fixed c' { c d' b, }"), vec![(0, 4), (1, 5), (6, 3)]);
        assert_eq!(pitches("m = { c d }\n\\relative c' { \\m e }"), vec![(0, 4), (1, 4), (2, 4)]);
    }
}
