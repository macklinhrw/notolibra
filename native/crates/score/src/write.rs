//! Writes a [`Score`] back as LilyPond, in the subset [`crate::lilypond`]
//! reads (docs/sheet-music.md), so the score editor can keep a file's
//! source as LilyPond. Its layout is the editor's own: absolute octaves
//! (`c'` is middle C), a duration only where it changes, one `\new Staff`
//! per staff, voices as `<< { } \\ { } >>`, lyrics as `\addlyrics`, chord
//! symbols as `\chords`, repeats as `\repeat volta` (with `\alternative`
//! for volta brackets). Reading what it writes gives the same score.

use crate::frac::{Frac, note_values};
use crate::lilypond::ast::{Pitch, Post};
use crate::model::{Event, Kind, Score, Staff};
use std::fmt::Write as _;

/// A note name with its octave marks: `fis''`, `bes,`.
pub fn pitch_name(pitch: &Pitch) -> String {
    let mut out = String::from(["c", "d", "e", "f", "g", "a", "b"][pitch.step.clamp(0, 6) as usize]);
    for _ in 0..pitch.alter.abs() {
        out.push_str(if pitch.alter > 0 { "is" } else { "es" });
    }
    let marks = pitch.octave - 3;
    for _ in 0..marks.abs() {
        out.push(if marks > 0 { '\'' } else { ',' });
    }
    if pitch.forced {
        out.push('!');
    }
    out
}

/// A key's tonic in `mode` with `fifths` sharps (+) or flats (−).
pub fn key_tonic(fifths: i32, mode: &str) -> String {
    let shift = match mode {
        "minor" => -3,
        "dorian" => -2,
        "phrygian" => -4,
        "lydian" => 1,
        "mixolydian" => -1,
        "locrian" => -5,
        _ => 0,
    };
    // The major key with as many fifths as the tonic's position.
    let f = fifths - shift;
    let letter = ["f", "c", "g", "d", "a", "e", "b"][(f + 1).rem_euclid(7) as usize];
    let alter = (f + 1).div_euclid(7);
    pitch_name(&Pitch { step: "cdefgab".find(letter).unwrap() as i32, alter, octave: 3, forced: false })
}

fn duration_text(log: i32, dots: u32) -> String {
    let mut out = match log {
        -2 => "\\longa".to_owned(),
        -1 => "\\breve".to_owned(),
        log => (1i64 << log.clamp(0, 7)).to_string(),
    };
    for _ in 0..dots {
        out.push('.');
    }
    out
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn post_text(post: &Post) -> Option<String> {
    Some(match post {
        Post::Dynamic(name) => format!("\\{name}"),
        Post::Crescendo => "\\<".into(),
        Post::Diminuendo => "\\>".into(),
        Post::HairpinEnd => "\\!".into(),
        Post::Articulation(artic) => match *artic {
            "stacc" => "-.".into(),
            "acc" => "->".into(),
            "ten" => "--".into(),
            "marc" => "-^".into(),
            "stacciss" => "-!".into(),
            "ten-stacc" => "-_".into(),
            "stop" => "-+".into(),
            "upbow" => "\\upbow".into(),
            "dnbow" => "\\downbow".into(),
            _ => return None,
        },
        Post::Fermata => "\\fermata".into(),
        Post::Trill => "\\trill".into(),
        Post::Fingering(f) => format!("-{f}"),
        Post::SustainOn => "\\sustainOn".into(),
        Post::SustainOff => "\\sustainOff".into(),
        Post::Text { above, text } => format!("{}{}", if *above { "^" } else { "_" }, quote(text)),
        Post::SlurStart => "(".into(),
        Post::SlurEnd => ")".into(),
        Post::BeamStart => "[".into(),
        Post::BeamEnd => "]".into(),
        Post::Tie => "~".into(),
    })
}

/// What a voice writes, with the duration last written (LilyPond carries it).
struct VoiceWriter<'a> {
    out: String,
    last: Option<String>,
    score: &'a Score,
    /// Times whose `\bar` is written.
    barred: Vec<Frac>,
    /// Times whose commands are written.
    commanded: Vec<Frac>,
    /// Barlines, for `|` checks and a new line every four bars.
    barlines: &'a [Frac],
    bars_on_line: usize,
}

impl VoiceWriter<'_> {
    fn duration(&mut self, text: String) -> String {
        if self.last.as_deref() == Some(text.as_str()) {
            String::new()
        } else {
            self.last = Some(text.clone());
            text
        }
    }

    fn word(&mut self, word: &str) {
        if self.out.ends_with('\n') {
            self.out.push_str("  ");
        }
        if !self.out.is_empty() && !self.out.ends_with(['\n', ' ', '{']) {
            self.out.push(' ');
        }
        if self.out.ends_with('{') {
            self.out.push(' ');
        }
        self.out.push_str(word);
    }

    /// One event, split into written values (tied, for notes) where its
    /// length isn't one.
    fn event(&mut self, event: &Event) {
        let values = if event.grace.is_some()
            || event.tuplet.is_some()
            || (event.written != (0, 0) && Frac::of_value(event.written.0, event.written.1) == event.length)
        {
            vec![event.written]
        } else if event.kind == Kind::BarRest && event.written != (0, 0) && !event.length.is_zero() {
            let one = Frac::of_value(event.written.0, event.written.1);
            let count = event.length / one;
            let duration = self.duration(format!(
                "{}*{}{}",
                duration_text(event.written.0, event.written.1),
                count.num,
                if count.den == 1 { String::new() } else { format!("/{}", count.den) }
            ));
            self.word(&format!("R{duration}"));
            // A multiplied duration isn't carried.
            self.last = None;
            self.marks(event, true);
            return;
        } else {
            note_values(event.length)
        };
        let count = values.len();
        for (index, (log, dots)) in values.into_iter().enumerate() {
            let duration = self.duration(duration_text(log, dots));
            let (first, last) = (index == 0, index + 1 == count);
            match &event.kind {
                Kind::Note { pitches, chord } => {
                    let all_tied = !last || (pitches.iter().all(|(_, tie)| *tie) && !pitches.is_empty());
                    let text = if *chord || pitches.len() > 1 {
                        let inner: Vec<String> = pitches
                            .iter()
                            .map(|(p, tie)| if *tie && last && !all_tied { format!("{}~", pitch_name(p)) } else { pitch_name(p) })
                            .collect();
                        format!("<{}>{duration}", inner.join(" "))
                    } else {
                        format!("{}{duration}", pitch_name(&pitches[0].0))
                    };
                    self.word(&text);
                    if all_tied {
                        self.out.push('~');
                    }
                    self.marks_part(event, first, last);
                }
                Kind::Rest | Kind::BarRest => {
                    self.word(&format!("r{duration}"));
                    self.marks_part(event, first, last);
                }
                Kind::Space => self.word(&format!("s{duration}")),
                Kind::Clef(_) => {}
            }
        }
    }

    fn marks(&mut self, event: &Event, all: bool) {
        self.marks_part(event, all, all);
    }

    /// Marks on a piece: what starts on the first, what ends on the last.
    fn marks_part(&mut self, event: &Event, first: bool, last: bool) {
        for post in &event.post {
            let ends = matches!(post, Post::SlurEnd | Post::BeamEnd | Post::HairpinEnd);
            if *post == Post::Tie || (ends && !last) || (!ends && !first) {
                continue;
            }
            if let Some(text) = post_text(post) {
                self.out.push_str(&text);
            }
        }
    }

    /// Commands at `time` that belong to this voice.
    fn commands(&mut self, staff: &Staff, first_voice: bool, first_staff: bool, time: Frac) {
        if !first_voice || self.commanded.contains(&time) {
            return;
        }
        self.commanded.push(time);
        if first_staff {
            if time.is_zero()
                && let Some(partial) = self.score.partial
                && let Some((log, dots)) = note_values(partial).first()
            {
                self.word(&format!("\\partial {}", duration_text(*log, *dots)));
            }
            for (_, count, unit) in self.score.meters.iter().filter(|m| m.0 == time) {
                self.word(&format!("\\time {count}/{unit}"));
            }
        }
        for (_, fifths, mode) in staff.keys.iter().filter(|k| k.0 == time) {
            self.word(&format!("\\key {} \\{mode}", key_tonic(*fifths, mode)));
        }
        if first_staff {
            for tempo in self.score.tempos.iter().filter(|t| t.time == time) {
                let mut text = "\\tempo".to_owned();
                if let Some(words) = &tempo.text {
                    let _ = write!(text, " {}", quote(words));
                }
                if let (Some((log, dots)), Some(bpm)) = (tempo.unit, tempo.bpm) {
                    let _ = write!(text, " {} = {bpm}", duration_text(log, dots));
                }
                self.word(&text);
            }
        }
    }

    fn bars(&mut self, first_voice: bool, first_staff: bool, time: Frac) {
        if first_voice && first_staff && !self.barred.contains(&time) {
            self.barred.push(time);
            for (_, bar) in self.score.bars.iter().filter(|b| b.0 == time) {
                self.word(&format!("\\bar {}", quote(bar)));
            }
        }
    }
}

/// Where the voices' repeats open and close: `\repeat volta n {` at a
/// start, `}` (or `} \alternative {`) at its end, each volta bracket `{ }`.
fn repeat_marks(score: &Score) -> Vec<(Frac, String)> {
    let mut marks: Vec<(Frac, String)> = Vec::new();
    let mut endings = score.endings.clone();
    endings.sort_by_key(|e| e.0);
    let mut ends = score.repeat_ends.clone();
    ends.sort();
    let mut starts = score.repeat_starts.clone();
    starts.sort();
    // Each repeat: a start (or the end of the last repeat, or 0) and the
    // repeat end; its brackets are the endings that begin at that end.
    let mut from = Frac::ZERO;
    let mut done_until = Frac::ZERO;
    let mut handled_endings = vec![false; endings.len()];
    for end in ends {
        if end < done_until {
            continue;
        }
        let start = starts.iter().rev().find(|s| **s >= from && **s < end).copied().unwrap_or(from);
        // Brackets: the first ends at `end`; later ones follow it.
        let first = endings.iter().position(|e| e.1 == end);
        match first {
            Some(first) => {
                let body_end = endings[first].0;
                let mut group = vec![first];
                let mut at = endings[first].1;
                while let Some(next) =
                    endings.iter().position(|e| e.0 == at && !group.contains(&endings.iter().position(|x| x == e).unwrap()))
                {
                    group.push(next);
                    at = endings[next].1;
                }
                let times = group.len().max(2);
                marks.push((start, format!("\\repeat volta {times} {{")));
                marks.push((body_end, "} \\alternative { {".into()));
                for (k, index) in group.iter().enumerate() {
                    handled_endings[*index] = true;
                    let close = if k + 1 == group.len() { "} }" } else { "} {" };
                    marks.push((endings[*index].1, close.into()));
                }
                done_until = at;
                from = at;
            }
            None => {
                marks.push((start, "\\repeat volta 2 {".into()));
                marks.push((end, "}".into()));
                done_until = end;
                from = end;
            }
        }
    }
    // Opens sort before closes at the same time: a close ends the music
    // before it, and an open starts what follows.
    marks.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.starts_with('\\').cmp(&b.1.starts_with('\\'))));
    marks
}

fn write_voice(score: &Score, staff: &Staff, voice: &[Event], first_voice: bool, first_staff: bool, repeats: &[(Frac, String)]) -> String {
    let barlines = score.barlines();
    let mut writer = VoiceWriter {
        out: String::new(),
        last: None,
        score,
        barred: Vec::new(),
        commanded: Vec::new(),
        barlines: &barlines,
        bars_on_line: 0,
    };
    // Repeats are the score's: the top voice carries them.
    let repeats: &[(Frac, String)] = if first_voice && first_staff { repeats } else { &[] };
    // A rest or space across a repeat's mark is cut there.
    let cut: Vec<Event>;
    let voice = if repeats
        .iter()
        .any(|(t, _)| voice.iter().any(|e| e.time < *t && *t < e.time + e.length && matches!(e.kind, Kind::Rest | Kind::Space)))
    {
        cut = voice
            .iter()
            .flat_map(|e| {
                let marks: Vec<Frac> = repeats.iter().map(|(t, _)| *t).filter(|t| e.time < *t && *t < e.time + e.length).collect();
                if marks.is_empty() || !matches!(e.kind, Kind::Rest | Kind::Space) || e.tuplet.is_some() {
                    return vec![e.clone()];
                }
                let mut pieces = Vec::new();
                let mut start = e.time;
                for stop in marks.into_iter().chain([e.time + e.length]) {
                    if stop > start {
                        pieces.push(Event {
                            time: start,
                            length: stop - start,
                            written: (0, 0),
                            post: if start == e.time { e.post.clone() } else { Vec::new() },
                            ..e.clone()
                        });
                    }
                    start = stop;
                }
                pieces
            })
            .collect();
        &cut[..]
    } else {
        voice
    };
    let end = voice.last().map(|e| e.time + e.length).unwrap_or(Frac::ZERO);
    // Times something is written at: each event's start, and the marks.
    let mut index = 0;
    let mut time = Frac::ZERO;
    let mut repeat = 0;
    let mut open_tuplet: Option<u32> = None;
    loop {
        // Repeat brackets and commands at `time`, before what starts there.
        let at_event = voice.get(index).map(|e| e.time);
        if open_tuplet.is_none() {
            while repeat < repeats.len() && repeats[repeat].0 <= time && (repeats[repeat].0 < end || repeats[repeat].1.starts_with('}')) {
                if repeats[repeat].1.starts_with('}') {
                    writer.bars(first_voice, first_staff, time);
                }
                writer.word(&repeats[repeat].1.clone());
                writer.last = writer.last.take();
                repeat += 1;
            }
        }
        if at_event.is_none() {
            writer.bars(first_voice, first_staff, time);
            break;
        }
        let event = &voice[index];
        if open_tuplet.is_none() {
            writer.commands(staff, first_voice, first_staff, event.time);
        }
        match (&event.tuplet, open_tuplet) {
            (Some(t), Some(open)) if t.id == open => {}
            (Some(t), _) => {
                if open_tuplet.is_some() {
                    writer.word("}");
                }
                writer.word(&format!("\\tuplet {}/{} {{", t.num, t.den));
                open_tuplet = Some(t.id);
            }
            (None, Some(_)) => {
                writer.word("}");
                open_tuplet = None;
            }
            (None, None) => {}
        }
        // Grace notes: `\acciaccatura c8`, or `\grace { c16 d }` for several.
        let in_run = |e: Option<&Event>| e.is_some_and(|e| e.grace == event.grace && e.time == event.time);
        let opens = event.grace.is_some() && !in_run(index.checked_sub(1).map(|i| &voice[i]));
        let closes = event.grace.is_some() && !in_run(voice.get(index + 1));
        if let Some(kind) = event.grace
            && opens
        {
            writer.word(&format!("\\{kind}"));
            if !closes {
                writer.word("{");
            }
        }
        if let Kind::Clef(name) = event.kind {
            let text = if name.contains(['_', '^']) { format!("\\clef {}", quote(name)) } else { format!("\\clef {name}") };
            writer.word(&text);
        } else {
            writer.event(event);
        }
        if event.grace.is_some() {
            if closes && !opens {
                writer.word("}");
            }
            index += 1;
            continue;
        }
        time = event.time + event.length;
        index += 1;
        if index < voice.len() && voice[index].tuplet.is_none() && open_tuplet.is_some() {
            writer.word("}");
            open_tuplet = None;
        }
        if open_tuplet.is_none() {
            writer.bars(first_voice, first_staff, time);
            if writer.barlines.contains(&time) && !time.is_zero() && index < voice.len() {
                writer.word("|");
                writer.bars_on_line += 1;
                if writer.bars_on_line == 4 {
                    writer.bars_on_line = 0;
                    writer.out.push('\n');
                }
            }
        }
    }
    if open_tuplet.is_some() {
        writer.word("}");
    }
    // Close what's still open (a repeat ending past this voice's end).
    while repeat < repeats.len() {
        if repeats[repeat].1.starts_with('}') {
            writer.word(&repeats[repeat].1.clone());
        }
        repeat += 1;
    }
    writer.out
}

/// The syllables of a voice as `\addlyrics` blocks, one per verse.
fn write_lyrics(voice: &[Event]) -> Vec<String> {
    let verses = voice.iter().flat_map(|e| e.lyrics.iter().map(|(v, _)| *v)).max().unwrap_or(0);
    let mut out = Vec::new();
    for verse in 1..=verses {
        let mut words: Vec<String> = Vec::new();
        let (mut in_slur, mut tied) = (false, false);
        for event in voice {
            let Kind::Note { pitches, .. } = &event.kind else { continue };
            if !tied && !in_slur {
                match event.lyrics.iter().find(|(v, _)| *v == verse) {
                    Some((_, syllable)) => {
                        let plain = !syllable.text.is_empty()
                            && syllable.text.chars().all(|c| !c.is_whitespace() && !"{}\"\\_".contains(c))
                            && !syllable.text.starts_with(|c: char| c.is_ascii_digit());
                        let mut word = if plain { syllable.text.clone() } else { quote(&syllable.text) };
                        if syllable.hyphen {
                            word.push_str(" --");
                        } else if syllable.extender {
                            word.push_str(" __");
                        }
                        words.push(word);
                    }
                    None => words.push("_".into()),
                }
            }
            tied = pitches.iter().all(|(_, tie)| *tie);
            if event.post.contains(&Post::SlurStart) {
                in_slur = true;
            }
            if event.post.contains(&Post::SlurEnd) {
                in_slur = false;
            }
        }
        while words.last().is_some_and(|w| w == "_") {
            words.pop();
        }
        out.push(format!("\\addlyrics {{ {} }}", words.join(" ")));
    }
    out
}

fn write_chords(score: &Score) -> Option<String> {
    if score.chords.is_empty() {
        return None;
    }
    let mut out = String::from("\\chords {");
    let mut time = Frac::ZERO;
    let mut last = None;
    for chord in &score.chords {
        if chord.time > time {
            for (log, dots) in note_values(chord.time - time) {
                let _ = write!(out, " s{}", duration_text(log, dots));
                last = None;
            }
        }
        let values = note_values(chord.length);
        let (log, dots) = values.first().copied().unwrap_or((2, 0));
        let duration = duration_text(log, dots);
        let shown = if last.as_deref() == Some(duration.as_str()) { String::new() } else { duration.clone() };
        // `g:7` takes its duration after the root: `g4:7`.
        let (root, rest) = chord.name.split_at(chord.name.find([':', '/']).unwrap_or(chord.name.len()));
        let _ = write!(out, " {root}{shown}{rest}");
        last = Some(duration);
        for (log, dots) in values.into_iter().skip(1) {
            let _ = write!(out, " s{}", duration_text(log, dots));
            last = None;
        }
        time = chord.time + chord.length;
    }
    out.push_str(" }");
    Some(out)
}

/// ` \with { instrumentName = "…" }` for a named staff.
fn with_names(staff: &Staff) -> String {
    let mut settings = Vec::new();
    if let Some(name) = &staff.name {
        settings.push(format!("instrumentName = {}", quote(name)));
    }
    if let Some(name) = &staff.short_name {
        settings.push(format!("shortInstrumentName = {}", quote(name)));
    }
    if let Some(name) = &staff.midi_instrument {
        settings.push(format!("midiInstrument = {}", quote(name)));
    }
    if settings.is_empty() { String::new() } else { format!(" \\with {{ {} }}", settings.join(" ")) }
}

/// A staff's Dynamics line: spacer rests carrying its marks, cut at its
/// marks and the barlines, a bar a `|`.
fn write_line(score: &Score, staff: &Staff) -> Option<String> {
    let last = staff.marks.last()?.0;
    let barlines = score.barlines();
    // To the music's end, or the bar after the last mark.
    let end = barlines.iter().copied().find(|b| *b > last).unwrap_or(last + Frac::new(1, 4)).max(score.end());
    let mut stops: Vec<Frac> =
        barlines.iter().copied().filter(|b| *b > Frac::ZERO && *b < end).chain(staff.marks.iter().map(|m| m.0)).chain([end]).collect();
    stops.sort();
    stops.dedup();
    let mut words: Vec<String> = Vec::new();
    let mut t = Frac::ZERO;
    for stop in stops {
        if stop <= t {
            continue;
        }
        let mut at = t;
        for (log, dots) in note_values(stop - t) {
            let mut word = format!("s{}", duration_text(log, dots));
            for (_, post) in staff.marks.iter().filter(|m| m.0 == at) {
                word.extend(post_text(post));
            }
            words.push(word);
            at = at + Frac::of_value(log, dots);
        }
        if barlines.contains(&stop) && stop < end {
            words.push("|".into());
        }
        t = stop;
    }
    let style = staff.pedal_style.as_ref().map(|s| format!(" \\with {{ pedalSustainStyle = #'{s} }}")).unwrap_or_default();
    // Four bars a line.
    let mut lines = vec![String::new()];
    let mut bars = 0;
    for word in words {
        let line = lines.last_mut().unwrap();
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
        if word == "|" {
            bars += 1;
            if bars % 4 == 0 {
                lines.push(String::new());
            }
        }
    }
    lines.retain(|l| !l.is_empty());
    Some(if lines.len() == 1 {
        format!("\\new Dynamics{style} {{ {} }}", lines[0])
    } else {
        format!("\\new Dynamics{style} {{\n  {}\n}}", lines.join("\n  "))
    })
}

fn indent(text: &str, by: usize) -> String {
    let pad = " ".repeat(by);
    text.lines().map(|line| if line.is_empty() { String::new() } else { format!("{pad}{line}") }).collect::<Vec<_>>().join("\n")
}

/// The whole score as LilyPond.
pub fn write(score: &Score) -> String {
    let mut out = String::new();
    let header: Vec<&(String, String)> = score.header.iter().filter(|(_, v)| !v.is_empty()).collect();
    if !header.is_empty() {
        out.push_str("\\header {\n");
        for (key, value) in header {
            let _ = writeln!(out, "  {key} = {}", quote(value));
        }
        out.push_str("}\n\n");
    }
    let repeats = repeat_marks(score);
    let mut staves = Vec::new();
    for (s, staff) in score.staves.iter().enumerate() {
        let voices: Vec<&Vec<Event>> = staff.voices.iter().filter(|v| !v.is_empty() || staff.voices.len() == 1).collect();
        let bodies: Vec<String> =
            voices.iter().enumerate().map(|(v, events)| write_voice(score, staff, events, v == 0, s == 0, &repeats)).collect();
        // A staff's clef before anything else, if its first voice opens with one.
        let block = |body: &str| if body.contains('\n') { format!("{{\n  {}\n}}", body.trim_end()) } else { format!("{{ {body} }}") };
        let music = if bodies.len() <= 1 {
            block(bodies.first().map(String::as_str).unwrap_or(""))
        } else {
            let parts: Vec<String> = bodies.iter().map(|b| block(b)).collect();
            format!("<< {} >>", parts.join(" \\\\ "))
        };
        let mut text = music;
        if let Some(first) = voices.first() {
            for lyrics in write_lyrics(first) {
                text.push('\n');
                text.push_str(&lyrics);
            }
        }
        staves.push(text);
    }
    let chords = write_chords(score);
    let named = score.staves.iter().any(|s| s.name.is_some() || s.short_name.is_some() || s.midi_instrument.is_some());
    let lines: Vec<Option<String>> = score.staves.iter().map(|staff| write_line(score, staff)).collect();
    let single = staves.len() == 1 && chords.is_none() && score.groups.is_empty() && !named && lines.iter().all(Option::is_none);
    if single {
        out.push_str(&staves[0]);
        out.push('\n');
        return out;
    }
    out.push_str("<<\n");
    if let Some(chords) = chords {
        let _ = writeln!(out, "  {chords}");
    }
    let mut s = 0;
    while s < staves.len() {
        if let Some(group) = score.groups.iter().find(|g| g.first == s) {
            let kind = if group.brace {
                "PianoStaff"
            } else if group.choir {
                "ChoirStaff"
            } else {
                "StaffGroup"
            };
            let _ = writeln!(out, "  \\new {kind} <<");
            for (index, staff) in staves.iter().enumerate().take(group.last.min(staves.len() - 1) + 1).skip(group.first) {
                let _ = writeln!(out, "{}", indent(&format!("\\new Staff{} {staff}", with_names(&score.staves[index])), 4));
                if let Some(line) = &lines[index] {
                    let _ = writeln!(out, "{}", indent(line, 4));
                }
            }
            out.push_str("  >>\n");
            s = group.last + 1;
        } else {
            let _ = writeln!(out, "{}", indent(&format!("\\new Staff{} {}", with_names(&score.staves[s]), staves[s]), 2));
            if let Some(line) = &lines[s] {
                let _ = writeln!(out, "{}", indent(line, 2));
            }
            s += 1;
        }
    }
    out.push_str(">>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(source: &str) -> (String, String) {
        let first = crate::read_lilypond(source).unwrap_or_else(|e| panic!("{e}"));
        let written = write(&first);
        let second = crate::read_lilypond(&written).unwrap_or_else(|e| panic!("{e}\n{written}"));
        // The engraving of both must match, ids aside.
        let strip = |mei: String| {
            let mut out = String::new();
            let mut rest = mei.as_str();
            while let Some(i) = rest.find("id=\"") {
                out.push_str(&rest[..i]);
                let after = &rest[i + 4..];
                rest = &after[after.find('"').map_or(after.len(), |e| e + 1)..];
            }
            out.push_str(rest);
            out
        };
        let (a, b) = (strip(crate::mei::write(&first)), strip(crate::mei::write(&second)));
        assert_eq!(a, b, "\n--- source\n{source}\n--- written\n{written}");
        (written, b)
    }

    #[test]
    fn names() {
        assert_eq!(pitch_name(&Pitch { step: 3, alter: 1, octave: 5, forced: false }), "fis''");
        assert_eq!(pitch_name(&Pitch { step: 6, alter: -1, octave: 2, forced: false }), "bes,");
        assert_eq!(key_tonic(1, "major"), "g");
        assert_eq!(key_tonic(-2, "major"), "bes");
        assert_eq!(key_tonic(3, "minor"), "fis");
        assert_eq!(key_tonic(0, "dorian"), "d");
        assert_eq!(key_tonic(-3, "minor"), "c");
    }

    #[test]
    fn round_trips() {
        round_trip("\\relative c'' { \\key g \\major \\time 3/4 d4\\p g,8 a b c | d4 g, g | e'4( c8 d e fis) | g4 g,\\< g\\! | }");
        round_trip(
            "\\header { title = \"Little Piece\" composer = \"M. R.\" }\n\\new PianoStaff << \\new Staff \\relative c'' { \\tempo \"Andante\" 4 = 72 \\key f \\major a4-. bes8 c d4~ d | c2.\\fermata r4 | \\tuplet 3/2 { f8 e d } c4 bes2 | a1 \\bar \"|.\" } \\new Staff \\relative c { \\clef bass \\key f \\major <f a c>2 <f bes d> | <f a c>1 | bes2 c | f,1 } >>",
        );
        round_trip(
            "<< \\chords { c2 g:7 a:m f } \\relative c' { c4 e g8( a) g4 | e4. d8 c2 } \\addlyrics { Twin -- kle lit -- tle star how I } >>",
        );
        round_trip(
            "\\relative c'' { \\time 6/8 \\partial 8 g8 | \\repeat volta 2 { c8 d e f e d | << { c4. e } \\\\ { g,4. c } >> | } \\alternative { { b8 a g g4 g8 } { c4. r4 \\bar \"|.\" } } }",
        );
        round_trip("{ \\time 3/4 c'2 d'2 e'2 R2.*2 | <c' e'~ g'>2 <c' e'>4 }");
        round_trip("{ c''1 \\repeat volta 2 { d''1 } e''1 }");
    }
}
