//! Writes a [`Score`] as MEI 5 for Verovio: bars cut by the meter (a note
//! across a barline becomes tied notes), accidentals shown as LilyPond
//! shows them (against the key and earlier notes in the bar), eighths and
//! shorter beamed by the beat unless `[ ]` says otherwise, and marks as
//! MEI control events pointing at their notes by `xml:id`.

use crate::frac::{Frac, note_values};
use crate::lilypond::ast::{Pitch, Post, Syllable};
use crate::model::{Event, Kind, Score};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

struct Measure {
    start: Frac,
    end: Frac,
    count: u32,
    unit: u32,
}

/// A piece of an event inside one bar.
#[derive(Clone)]
struct Piece<'a> {
    event: &'a Event,
    /// Index of the event in its voice.
    index: usize,
    time: Frac,
    written: (i32, u32),
    id: String,
    first: bool,
    last: bool,
    bar_rest: bool,
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn dur_attr(log: i32) -> String {
    match log {
        -2 => "long".into(),
        -1 => "breve".into(),
        log => (1i64 << log.clamp(0, 10)).to_string(),
    }
}

fn dur(written: (i32, u32)) -> String {
    let mut out = format!(" dur=\"{}\"", dur_attr(written.0));
    if written.1 > 0 {
        let _ = write!(out, " dots=\"{}\"", written.1);
    }
    out
}

const PNAMES: [&str; 7] = ["c", "d", "e", "f", "g", "a", "b"];

fn accid_value(alter: i32) -> &'static str {
    match alter {
        -2 => "ff",
        -1 => "f",
        1 => "s",
        2 => "x",
        _ => "n",
    }
}

/// The alteration the key gives a step.
pub fn key_alter(fifths: i32, step: i32) -> i32 {
    const SHARPS: [i32; 7] = [3, 0, 4, 1, 5, 2, 6];
    const FLATS: [i32; 7] = [6, 2, 5, 1, 4, 0, 3];
    if fifths > 0 && SHARPS[..fifths.min(7) as usize].contains(&step) {
        1
    } else if fifths < 0 && FLATS[..(-fifths).min(7) as usize].contains(&step) {
        -1
    } else {
        0
    }
}

fn key_sig(fifths: i32) -> String {
    match fifths {
        0 => "0".into(),
        n if n > 0 => format!("{n}s"),
        n => format!("{}f", -n),
    }
}

fn clef(name: &str) -> String {
    let (shape, line, dis) = match name {
        "bass" => ("F", 4, None),
        "alto" => ("C", 3, None),
        "tenor" => ("C", 4, None),
        "soprano" => ("C", 1, None),
        "mezzosoprano" => ("C", 2, None),
        "baritone" => ("F", 3, None),
        "french" => ("G", 1, None),
        "treble_8" => ("G", 2, Some("below")),
        "treble^8" => ("G", 2, Some("above")),
        "bass_8" => ("F", 4, Some("below")),
        "bass^8" => ("F", 4, Some("above")),
        _ => ("G", 2, None),
    };
    match dis {
        Some(place) => format!("shape=\"{shape}\" line=\"{line}\" dis=\"8\" dis.place=\"{place}\""),
        None => format!("shape=\"{shape}\" line=\"{line}\""),
    }
}

fn bar_value(bar: &str) -> Option<&'static str> {
    Some(match bar {
        "|." | ".|" => "end",
        "||" => "dbl",
        ":|." | ":|" | ":|]" => "rptend",
        ":..:" | ":|.|:" | ":|.:" | ":.|.:" => "rptboth",
        ".|:" | "[|:" | "|:" => "rptstart",
        "!" => "dashed",
        ";" => "dotted",
        "" => "invis",
        "|" => "single",
        "." => "heavy",
        _ => return None,
    })
}

/// The beam window an onset (from the bar's start) falls in.
fn beam_windows(measure: &Measure, pieces: &[Piece]) -> Vec<i64> {
    let (count, unit) = (measure.count, measure.unit);
    let bar = Frac::new(count as i64, unit as i64);
    let short_in = |from: Frac, to: Frac| {
        pieces.iter().any(|p| beamable(p) && p.written.0 >= 4 && p.time - measure.start >= from && p.time - measure.start < to)
    };
    let only_eighths = pieces.iter().all(|p| matches!(p.event.kind, Kind::Note { .. }) && p.written == (3, 0) && p.event.tuplet.is_none());
    pieces
        .iter()
        .map(|p| {
            let offset = p.time - measure.start;
            let window = if unit >= 8 && count == 3 {
                bar
            } else if unit >= 8 && count % 3 == 0 {
                Frac::new(3, unit as i64)
            } else if count == 4 && unit == 4 {
                let half = Frac::new(1, 2);
                let start = Frac::int((offset / half).floor()) * half;
                if short_in(start, start + half) { Frac::new(1, 4) } else { half }
            } else if count == 3 && unit == 4 && only_eighths {
                bar
            } else if unit <= 2 {
                Frac::new(1, 2)
            } else {
                Frac::new(1, 4)
            };
            (offset / window).floor()
        })
        .collect()
}

fn beamable(piece: &Piece) -> bool {
    matches!(piece.event.kind, Kind::Note { .. }) && piece.written.0 >= 3 && piece.event.grace.is_none()
}

/// A grace note's MEI attributes: acciaccaturas (and `\slashedGrace`) are
/// unaccented with a slashed stem, the others accented.
fn grace_attrs(grace: Option<&str>) -> &'static str {
    match grace {
        Some("acciaccatura" | "slashedGrace") => " grace=\"unacc\" stem.mod=\"1slash\"",
        Some(_) => " grace=\"acc\"",
        None => "",
    }
}

/// Beam groups as piece index ranges: `[ ]` first, then by beat.
fn beam_groups(measure: &Measure, pieces: &[Piece]) -> Vec<std::ops::Range<usize>> {
    let mut groups = Vec::new();
    let mut explicit = vec![false; pieces.len()];
    let mut open: Option<usize> = None;
    for (i, piece) in pieces.iter().enumerate() {
        if piece.first && piece.event.post.contains(&Post::BeamStart) {
            open = Some(i);
        }
        if let Some(start) = open
            && piece.last
            && piece.event.post.contains(&Post::BeamEnd)
        {
            if i > start && pieces[start..=i].iter().all(|p| matches!(p.event.kind, Kind::Note { .. } | Kind::Rest) && p.written.0 >= 3) {
                groups.push(start..i + 1);
                explicit[start..=i].iter_mut().for_each(|e| *e = true);
            }
            open = None;
        }
    }
    // Grace notes run together are beamed together.
    let mut g = 0;
    while g < pieces.len() {
        let grace = |p: &Piece| p.event.grace.is_some() && p.written.0 >= 3 && matches!(p.event.kind, Kind::Note { .. });
        if !grace(&pieces[g]) {
            g += 1;
            continue;
        }
        let mut h = g + 1;
        while h < pieces.len() && grace(&pieces[h]) && pieces[h].time == pieces[g].time {
            h += 1;
        }
        if h - g >= 2 && !explicit[g..h].iter().any(|e| *e) {
            groups.push(g..h);
            explicit[g..h].iter_mut().for_each(|e| *e = true);
        }
        g = h;
    }
    let windows = beam_windows(measure, pieces);
    let mut i = 0;
    while i < pieces.len() {
        if explicit[i] || !beamable(&pieces[i]) {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < pieces.len()
            && !explicit[j]
            && beamable(&pieces[j])
            && windows[j] == windows[i]
            && pieces[j].event.tuplet.as_ref().map(|t| t.id) == pieces[i].event.tuplet.as_ref().map(|t| t.id)
        {
            j += 1;
        }
        if j - i >= 2 {
            groups.push(i..j);
        }
        i = j;
    }
    // A group must nest with the tuplets it touches.
    groups.retain(|g| {
        let ids: HashSet<Option<u32>> = pieces[g.clone()].iter().map(|p| p.event.tuplet.as_ref().map(|t| t.id)).collect();
        if ids.len() == 1 {
            return true;
        }
        ids.iter().flatten().all(|id| {
            pieces.iter().enumerate().filter(|(_, p)| p.event.tuplet.as_ref().map(|t| t.id) == Some(*id)).all(|(k, _)| g.contains(&k))
        })
    });
    groups.sort_by_key(|g| g.start);
    groups
}

/// Writes the score's MEI. `title` adds the header's title and composer.
pub fn write(score: &Score) -> String {
    let end = score.end();
    let meter_at = |t: Frac| score.meters.iter().rev().find(|m| m.0 <= t).map(|m| (m.1, m.2)).unwrap_or((4, 4));
    // Bars.
    let mut measures = Vec::new();
    let mut t = Frac::ZERO;
    loop {
        let (count, unit) = meter_at(t);
        let mut length = Frac::new(count as i64, unit as i64);
        if measures.is_empty()
            && let Some(partial) = score.partial
            && partial > Frac::ZERO
            && partial < length
        {
            length = partial;
        }
        measures.push(Measure { start: t, end: t + length, count, unit });
        t = t + length;
        if t >= end || measures.len() > 5000 {
            break;
        }
    }
    let measure_of = |t: Frac| measures.partition_point(|m| m.end <= t).min(measures.len() - 1);

    // Pieces: [measure][staff][voice].
    let mut layout: Vec<Vec<Vec<Vec<Piece>>>> =
        (0..measures.len()).map(|_| score.staves.iter().map(|s| vec![Vec::new(); s.voices.len()]).collect()).collect();
    // First and last piece ids, by event id.
    let mut last_piece: HashMap<&str, String> = HashMap::new();
    let mut split_ties: Vec<(usize, String)> = Vec::new();
    for (s, staff) in score.staves.iter().enumerate() {
        for (v, voice) in staff.voices.iter().enumerate() {
            // Clefs before the first note are the staff's (its staffDef).
            let leading = voice.iter().take_while(|e| e.length.is_zero()).count();
            for (index, event) in voice.iter().enumerate() {
                if index < leading && matches!(event.kind, Kind::Clef(_)) && v == 0 {
                    continue;
                }
                let mut pieces: Vec<(usize, Frac, (i32, u32), bool)> = Vec::new();
                if event.length.is_zero() || event.tuplet.is_some() {
                    pieces.push((measure_of(event.time), event.time, event.written, false));
                } else {
                    let mut t = event.time;
                    let stop = event.time + event.length;
                    while t < stop {
                        let m = measure_of(t);
                        let seg_end = stop.min(measures[m].end);
                        let whole_bar = t == measures[m].start && seg_end == measures[m].end;
                        if event.kind == Kind::BarRest && whole_bar {
                            pieces.push((m, t, (0, 0), true));
                        } else if seg_end - t == event.length
                            && event.written != (0, 0)
                            && Frac::of_value(event.written.0, event.written.1) == event.length
                        {
                            pieces.push((m, t, event.written, false));
                        } else {
                            let mut at = t;
                            for value in note_values(seg_end - t) {
                                pieces.push((m, at, value, false));
                                at = at + Frac::of_value(value.0, value.1);
                            }
                        }
                        if seg_end <= t {
                            break;
                        }
                        t = seg_end;
                    }
                }
                let count = pieces.len();
                // A note cut by barlines or into note values: its pieces are tied.
                if let Kind::Note { pitches, chord } = &event.kind {
                    for k in 1..count {
                        let piece_id = |k: usize| if k == 0 { event.id.clone() } else { format!("{}-{}", event.id, k + 1) };
                        for i in 0..pitches.len() {
                            let from = if *chord { format!("{}-p{i}", piece_id(k - 1)) } else { piece_id(k - 1) };
                            let to = if *chord { format!("{}-p{i}", piece_id(k)) } else { piece_id(k) };
                            split_ties.push((pieces[k - 1].0, format!("<tie startid=\"#{from}\" endid=\"#{to}\"/>")));
                        }
                    }
                }
                for (k, (m, time, written, bar_rest)) in pieces.into_iter().enumerate() {
                    let id = if k == 0 { event.id.clone() } else { format!("{}-{}", event.id, k + 1) };
                    if k + 1 == count {
                        last_piece.insert(&event.id, id.clone());
                    }
                    layout[m][s][v].push(Piece { event, index, time, written, id, first: k == 0, last: k + 1 == count, bar_rest });
                }
            }
        }
    }

    // Ties between events: (staff, voice, event index, pitch index) tied in.
    let mut tied_in: HashSet<(usize, usize, usize, usize)> = HashSet::new();
    let mut controls: Vec<Vec<String>> = vec![Vec::new(); measures.len()];
    for (m, tie) in split_ties {
        controls[m].push(tie);
    }
    let note_id = |piece_id: &str, chord: bool, i: usize| if chord { format!("{piece_id}-p{i}") } else { piece_id.to_owned() };
    for (s, staff) in score.staves.iter().enumerate() {
        for (v, voice) in staff.voices.iter().enumerate() {
            for (index, event) in voice.iter().enumerate() {
                let Kind::Note { pitches, chord } = &event.kind else { continue };
                if !pitches.iter().any(|(_, tie)| *tie) {
                    continue;
                }
                let Some((next_index, next)) = voice.iter().enumerate().skip(index + 1).find(|(_, e)| !matches!(e.kind, Kind::Clef(_)))
                else {
                    continue;
                };
                let Kind::Note { pitches: next_pitches, chord: next_chord } = &next.kind else { continue };
                for (i, (pitch, tie)) in pitches.iter().enumerate() {
                    if !tie {
                        continue;
                    }
                    if let Some(j) = next_pitches.iter().position(|(p, _)| p.midi() == pitch.midi()) {
                        tied_in.insert((s, v, next_index, j));
                        let from = note_id(&last_piece[event.id.as_str()], *chord, i);
                        let to = note_id(&next.id, *next_chord, j);
                        controls[measure_of(event.time + event.length - Frac::new(1, 1024))]
                            .push(format!("<tie startid=\"#{from}\" endid=\"#{to}\"/>"));
                    }
                }
            }
        }
    }

    // Marks that point at notes.
    for (s, staff) in score.staves.iter().enumerate() {
        let n = s + 1;
        for voice in &staff.voices {
            let notes: Vec<&Event> = voice.iter().filter(|e| matches!(e.kind, Kind::Note { .. } | Kind::Rest | Kind::BarRest)).collect();
            for (k, event) in notes.iter().enumerate() {
                let m = measure_of(event.time);
                let id = &event.id;
                let end_where =
                    |stop: &dyn Fn(&Event) -> bool| notes[k + 1..].iter().find(|e| stop(e)).map(|e| last_piece[e.id.as_str()].clone());
                // An acciaccatura or appoggiatura is slurred to its note.
                if matches!(event.grace, Some("acciaccatura" | "appoggiatura"))
                    && (k == 0 || notes[k - 1].grace.is_none() || notes[k - 1].time != event.time)
                    && let Some(main) = notes[k + 1..].iter().find(|e| e.grace.is_none())
                    && main.time == event.time
                {
                    controls[m].push(format!("<slur staff=\"{n}\" startid=\"#{id}\" endid=\"#{}\"/>", main.id));
                }
                for post in &event.post {
                    let control = match post {
                        Post::Dynamic(text) => format!("<dynam staff=\"{n}\" startid=\"#{id}\" place=\"below\">{text}</dynam>"),
                        Post::Crescendo | Post::Diminuendo => {
                            let form = if *post == Post::Crescendo { "cres" } else { "dim" };
                            let end = end_where(&|e: &Event| {
                                e.post.iter().any(|p| matches!(p, Post::HairpinEnd | Post::Dynamic(_) | Post::Crescendo | Post::Diminuendo))
                            })
                            .or_else(|| notes.last().map(|e| last_piece[e.id.as_str()].clone()))
                            .unwrap_or_else(|| id.clone());
                            format!("<hairpin staff=\"{n}\" form=\"{form}\" startid=\"#{id}\" endid=\"#{end}\" place=\"below\"/>")
                        }
                        Post::SlurStart => {
                            let Some(end) = end_where(&|e: &Event| e.post.contains(&Post::SlurEnd)) else { continue };
                            format!("<slur staff=\"{n}\" startid=\"#{id}\" endid=\"#{end}\"/>")
                        }
                        Post::Fermata => format!("<fermata staff=\"{n}\" startid=\"#{id}\" place=\"above\"/>"),
                        Post::Trill => format!("<trill staff=\"{n}\" startid=\"#{id}\" place=\"above\"/>"),
                        Post::Fingering(f) => format!("<fing staff=\"{n}\" startid=\"#{id}\" place=\"above\">{f}</fing>"),
                        Post::Text { above, text } => {
                            let place = if *above { "above" } else { "below" };
                            format!("<dir staff=\"{n}\" startid=\"#{id}\" place=\"{place}\">{}</dir>", escape(text))
                        }
                        _ => continue,
                    };
                    controls[m].push(control);
                }
            }
        }
    }
    let tstamp = |t: Frac| {
        let m = &measures[measure_of(t)];
        let beat = (t - m.start) * Frac::int(m.unit as i64);
        (measure_of(t), 1.0 + beat.to_f64())
    };
    // Dynamics lines: their marks by beat.
    for (s, staff) in score.staves.iter().enumerate() {
        let n = s + 1;
        for (k, (time, post)) in staff.marks.iter().enumerate() {
            let (m, ts) = tstamp(*time);
            let control = match post {
                Post::Dynamic(text) => format!("<dynam staff=\"{n}\" tstamp=\"{ts}\" place=\"below\">{text}</dynam>"),
                Post::Crescendo | Post::Diminuendo => {
                    let form = if *post == Post::Crescendo { "cres" } else { "dim" };
                    let stop = staff.marks[k + 1..]
                        .iter()
                        .find(|(t, p)| t > time && matches!(p, Post::HairpinEnd | Post::Dynamic(_) | Post::Crescendo | Post::Diminuendo))
                        .map(|m| m.0)
                        .unwrap_or(end);
                    let (m2, ts2) = tstamp(stop);
                    format!("<hairpin staff=\"{n}\" form=\"{form}\" tstamp=\"{ts}\" tstamp2=\"{}m+{ts2}\" place=\"below\"/>", m2 - m)
                }
                Post::Text { above, text } => {
                    let place = if *above { "above" } else { "below" };
                    format!("<dir staff=\"{n}\" tstamp=\"{ts}\" place=\"{place}\">{}</dir>", escape(text))
                }
                _ => continue,
            };
            controls[m].push(control);
        }
    }
    // The pedal, each time it goes down to when it comes up (or goes down
    // again), from the staff's notes and its Dynamics line. Spans with
    // their ends, not ups to pair: Verovio loses its pairs at a change.
    // One vertical group a staff keeps them on one line.
    for (s, staff) in score.staves.iter().enumerate() {
        let mut changes: Vec<(Frac, bool)> = staff
            .voices
            .iter()
            .flatten()
            .flat_map(|e| e.post.iter().map(move |p| (e.time, p)))
            .chain(staff.marks.iter().map(|(t, p)| (*t, p)))
            .filter_map(|(t, p)| match p {
                Post::SustainOn => Some((t, true)),
                Post::SustainOff => Some((t, false)),
                _ => None,
            })
            .collect();
        changes.sort();
        changes.dedup();
        let mut down: Option<Frac> = None;
        let close = |from: Frac, to: Frac, controls: &mut Vec<Vec<String>>| {
            let (m, ts) = tstamp(from);
            let (m2, ts2) = tstamp(to);
            controls[m].push(format!(
                "<pedal staff=\"{}\" tstamp=\"{ts}\" tstamp2=\"{}m+{ts2}\" dir=\"down\"{} place=\"below\" vgrp=\"{}\"/>",
                s + 1,
                m2 - m,
                pedal_form(staff),
                100 + s
            ));
        };
        for (i, &(time, pressed)) in changes.iter().enumerate() {
            if let Some(from) = down.take()
                && time > from
            {
                // A change (up and down at once): the line ends just short
                // of the next one, so both sit on one row.
                let change = pressed || changes.get(i + 1) == Some(&(time, true));
                let stop = if change { time - Frac::new(1, 64).min((time - from) / Frac::int(2)) } else { time };
                close(from, stop, &mut controls);
            }
            if pressed {
                down = Some(time);
            }
        }
        if let Some(from) = down {
            close(from, end.max(from), &mut controls);
        }
    }
    for chord in &score.chords {
        let (time, text) = (&chord.time, &chord.text);
        let (m, ts) = tstamp(*time);
        controls[m].push(format!("<harm staff=\"1\" tstamp=\"{ts}\" place=\"above\">{}</harm>", escape(text)));
    }
    let mut midi_bpm = None;
    for tempo in &score.tempos {
        let (m, ts) = tstamp(tempo.time);
        let mut content = tempo.text.as_deref().map(escape).unwrap_or_default();
        let mut attrs = String::new();
        if let (Some((log, dots)), Some(bpm)) = (tempo.unit, tempo.bpm) {
            // Unicode's note symbols: Verovio's own (SMuFL) text glyphs
            // need its web font, which the app's SVG renderer doesn't have.
            if !content.is_empty() {
                content.push(' ');
            }
            let dot = if dots > 0 { "." } else { "" };
            let _ = write!(content, "{}{dot} = {bpm}", crate::note_symbol(log));
            let quarters = Frac::of_value(log, dots) * Frac::int(4) * Frac::int(bpm as i64);
            let _ = write!(attrs, " midi.bpm=\"{}\"", quarters.to_f64().round());
            midi_bpm.get_or_insert(quarters.to_f64().round());
        }
        controls[m].push(format!("<tempo staff=\"1\" tstamp=\"{ts}\" place=\"above\"{attrs}>{content}</tempo>"));
    }

    // Accidentals and the layers, bar by bar.
    let key_at = |s: usize, t: Frac| score.staves[s].keys.iter().rev().find(|k| k.0 <= t).map(|k| k.1).unwrap_or(0);
    let mut verse_hyphen: HashMap<(usize, usize, u32), bool> = HashMap::new();
    let mut body = String::new();
    let mut open_ending: Option<usize> = None;
    let mut last_meter = (measures[0].count, measures[0].unit);
    let mut last_keys: Vec<i32> = (0..score.staves.len()).map(|s| key_at(s, Frac::ZERO)).collect();
    for (m, measure) in measures.iter().enumerate() {
        // Volta brackets.
        if let Some(e) = open_ending
            && measure.start >= score.endings[e].1
        {
            body.push_str("</ending>");
            open_ending = None;
        }
        if open_ending.is_none()
            && let Some(e) = score.endings.iter().position(|(start, end, _)| *start == measure.start && *end > measure.start)
        {
            let _ = write!(body, "<ending n=\"{}\">", escape(&score.endings[e].2));
            open_ending = Some(e);
        }
        // Meter and key changes.
        let mut changes = String::new();
        if m > 0 && (measure.count, measure.unit) != last_meter && score.meters.iter().any(|x| x.0 == measure.start) {
            let _ = write!(changes, "<meterSig count=\"{}\" unit=\"{}\"/>", measure.count, measure.unit);
            last_meter = (measure.count, measure.unit);
        }
        if m > 0 {
            let keys: Vec<i32> = (0..score.staves.len()).map(|s| key_at(s, measure.start)).collect();
            if keys != last_keys {
                let _ = write!(changes, "<keySig sig=\"{}\"/>", key_sig(keys[0]));
                last_keys = keys;
            }
        }
        if !changes.is_empty() {
            let _ = write!(body, "<scoreDef>{changes}</scoreDef>");
        }
        // `m{index}` and `m{index}s{staff}`: the editor finds bars and staves by them.
        let mut attrs = format!(" xml:id=\"m{m}\" n=\"{}\"", if score.partial.is_some() { m } else { m + 1 });
        if measure.end - measure.start != Frac::new(measure.count as i64, measure.unit as i64) {
            attrs.push_str(" metcon=\"false\"");
        }
        if score.repeat_starts.contains(&measure.start) {
            attrs.push_str(" left=\"rptstart\"");
        } else if let Some(value) =
            score.bars.iter().rev().find(|b| b.0 == measure.start && m > 0).and_then(|b| bar_value(&b.1)).filter(|v| *v == "rptstart")
        {
            let _ = write!(attrs, " left=\"{value}\"");
        }
        let right = if score.repeat_ends.contains(&measure.end) {
            Some("rptend")
        } else {
            score.bars.iter().rev().find(|b| b.0 == measure.end).and_then(|b| bar_value(&b.1)).filter(|v| *v != "rptstart")
        };
        if let Some(right) = right {
            let _ = write!(attrs, " right=\"{right}\"");
        }
        let _ = write!(body, "<measure{attrs}>");
        for (s, voices) in layout[m].iter().enumerate() {
            let _ = write!(body, "<staff xml:id=\"m{m}s{}\" n=\"{}\">", s + 1, s + 1);
            let fifths = key_at(s, measure.start);
            let mut state: HashMap<(i32, i32), i32> = HashMap::new();
            let mut wrote = false;
            for (v, pieces) in voices.iter().enumerate() {
                if pieces.is_empty() || pieces.iter().all(|p| p.event.kind == Kind::Space) && v > 0 {
                    continue;
                }
                wrote = true;
                let _ = write!(body, "<layer n=\"{}\">", v + 1);
                let groups = beam_groups(measure, pieces);
                let beam_of: Vec<Option<usize>> = (0..pieces.len()).map(|i| groups.iter().position(|g| g.contains(&i))).collect();
                let outer: Vec<bool> = groups
                    .iter()
                    .map(|g| pieces[g.clone()].iter().map(|p| p.event.tuplet.as_ref().map(|t| t.id)).collect::<HashSet<_>>().len() > 1)
                    .collect();
                let tuplet_of = |i: usize| pieces[i].event.tuplet.as_ref().map(|t| t.id);
                let (mut open_beam, mut open_tuplet): (Option<usize>, Option<u32>) = (None, None);
                for (i, piece) in pieces.iter().enumerate() {
                    // Close what this piece isn't in.
                    if let Some(b) = open_beam
                        && beam_of[i] != Some(b)
                        && !outer[b]
                    {
                        body.push_str("</beam>");
                        open_beam = None;
                    }
                    if open_tuplet.is_some() && tuplet_of(i) != open_tuplet {
                        if let Some(b) = open_beam
                            && !outer[b]
                        {
                            body.push_str("</beam>");
                            open_beam = None;
                        }
                        body.push_str("</tuplet>");
                        open_tuplet = None;
                    }
                    if let Some(b) = open_beam
                        && beam_of[i] != Some(b)
                    {
                        body.push_str("</beam>");
                        open_beam = None;
                    }
                    // Open what it starts.
                    if let Some(b) = beam_of[i]
                        && outer[b]
                        && open_beam != Some(b)
                    {
                        body.push_str("<beam>");
                        open_beam = Some(b);
                    }
                    if let Some(t) = &piece.event.tuplet
                        && open_tuplet != Some(t.id)
                    {
                        let _ = write!(
                            body,
                            "<tuplet num=\"{}\" numbase=\"{}\" bracket.visible=\"{}\">",
                            t.num,
                            t.den,
                            if beam_of[i].is_some() { "false" } else { "true" }
                        );
                        open_tuplet = Some(t.id);
                    }
                    if let Some(b) = beam_of[i]
                        && !outer[b]
                        && open_beam != Some(b)
                    {
                        body.push_str("<beam>");
                        open_beam = Some(b);
                    }
                    write_piece(&mut body, piece, s, v, fifths, &mut state, &tied_in, &mut verse_hyphen);
                }
                if let Some(b) = open_beam
                    && !outer[b]
                {
                    body.push_str("</beam>");
                    open_beam = None;
                }
                if open_tuplet.is_some() {
                    body.push_str("</tuplet>");
                }
                if open_beam.is_some() {
                    body.push_str("</beam>");
                }
                body.push_str("</layer>");
            }
            if !wrote {
                body.push_str("<layer n=\"1\"><mSpace/></layer>");
            }
            body.push_str("</staff>");
        }
        for control in &controls[m] {
            body.push_str(control);
        }
        body.push_str("</measure>");
    }
    if open_ending.is_some() {
        body.push_str("</ending>");
    }

    // The score's definition.
    let mut defs = String::new();
    let mut open_groups = 0;
    for (s, staff) in score.staves.iter().enumerate() {
        if let Some(group) = score.groups.iter().find(|g| g.first == s) {
            let symbol = if group.brace { "brace" } else { "bracket" };
            let _ = write!(defs, "<staffGrp symbol=\"{symbol}\" bar.thru=\"{}\">", group.brace);
            open_groups += 1;
        }
        let initial_clef = staff
            .voices
            .first()
            .and_then(|v| v.iter().take_while(|e| e.length.is_zero()).find_map(|e| if let Kind::Clef(c) = e.kind { Some(c) } else { None }))
            .unwrap_or_else(|| default_clef(staff));
        let (count, unit) = meter_at(Frac::ZERO);
        let _ = write!(
            defs,
            "<staffDef n=\"{}\" lines=\"5\">{}{}<clef {}/><keySig sig=\"{}\"/><meterSig count=\"{count}\" unit=\"{unit}\"/></staffDef>",
            s + 1,
            staff.name.as_deref().map(|n| format!("<label>{}</label>", escape(n))).unwrap_or_default(),
            staff.short_name.as_deref().map(|n| format!("<labelAbbr>{}</labelAbbr>", escape(n))).unwrap_or_default(),
            clef(initial_clef),
            key_sig(key_at(s, Frac::ZERO))
        );
        if open_groups > 0 && score.groups.iter().any(|g| g.last == s) {
            defs.push_str("</staffGrp>");
            open_groups -= 1;
        }
    }
    for _ in 0..open_groups {
        defs.push_str("</staffGrp>");
    }
    let mut head = String::new();
    let (title, subtitle, composer) = (score.header("title"), score.header("subtitle"), score.header("composer"));
    if title.is_some() || composer.is_some() {
        head.push_str("<pgHead func=\"first\">");
        if let Some(title) = title {
            let _ = write!(head, "<rend halign=\"center\" valign=\"top\"><rend fontsize=\"large\">{}</rend>", escape(title));
            if let Some(subtitle) = subtitle {
                let _ = write!(head, "<lb/><rend fontsize=\"small\">{}</rend>", escape(subtitle));
            }
            head.push_str("</rend>");
        }
        if let Some(composer) = composer {
            let _ = write!(head, "<rend halign=\"right\" valign=\"bottom\"><rend fontsize=\"small\">{}</rend></rend>", escape(composer));
        }
        head.push_str("</pgHead>");
    }
    let bpm = midi_bpm.map(|b| format!(" midi.bpm=\"{b}\"")).unwrap_or_default();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<mei xmlns=\"http://www.music-encoding.org/ns/mei\" meiversion=\"5.1\"><meiHead><fileDesc><titleStmt><title>{}</title></titleStmt><pubStmt/></fileDesc></meiHead><music><body><mdiv><score><scoreDef{bpm}>{head}<staffGrp>{defs}</staffGrp></scoreDef><section>{body}</section></score></mdiv></body></music></mei>",
        escape(title.unwrap_or(""))
    )
}

/// Treble, or bass when the staff's notes sit mostly below middle C.
/// The staff's `pedalSustainStyle` as MEI's pedal form: `Ped.`/✱ (text),
/// a bracket line, or `Ped.` then a line (mixed).
fn pedal_form(staff: &crate::model::Staff) -> &'static str {
    match staff.pedal_style.as_deref() {
        Some("bracket") => " form=\"line\"",
        Some("mixed") => " form=\"pedline\"",
        _ => "",
    }
}

pub fn default_clef(staff: &crate::model::Staff) -> &'static str {
    let pitches: Vec<i32> = staff
        .voices
        .iter()
        .flatten()
        .filter_map(|e| if let Kind::Note { pitches, .. } = &e.kind { Some(pitches.iter().map(|(p, _)| p.diatonic())) } else { None })
        .flatten()
        .collect();
    if pitches.is_empty() {
        return "treble";
    }
    let middle_c = 4 * 7;
    let below = pitches.iter().filter(|d| **d < middle_c).count();
    if below * 2 > pitches.len() { "bass" } else { "treble" }
}

#[allow(clippy::too_many_arguments)]
fn write_piece(
    out: &mut String,
    piece: &Piece,
    s: usize,
    v: usize,
    fifths: i32,
    state: &mut HashMap<(i32, i32), i32>,
    tied_in: &HashSet<(usize, usize, usize, usize)>,
    verse_hyphen: &mut HashMap<(usize, usize, u32), bool>,
) {
    let event = piece.event;
    let id = &piece.id;
    match &event.kind {
        Kind::Clef(name) => {
            let _ = write!(out, "<clef xml:id=\"{id}\" {}/>", clef(name));
        }
        Kind::Space => {
            let _ = write!(out, "<space{}/>", dur(piece.written));
        }
        Kind::Rest | Kind::BarRest if piece.bar_rest => {
            let _ = write!(out, "<mRest xml:id=\"{id}\"/>");
        }
        Kind::Rest | Kind::BarRest => {
            let _ = write!(out, "<rest xml:id=\"{id}\"{}/>", dur(piece.written));
        }
        Kind::Note { pitches, chord } => {
            let mut children = String::new();
            if piece.first {
                for post in &event.post {
                    if let Post::Articulation(artic) = post {
                        let _ = write!(children, "<artic artic=\"{artic}\"/>");
                    }
                }
                for (verse, syllable) in &event.lyrics {
                    let key = (s, v, *verse);
                    let before = verse_hyphen.get(&key).copied().unwrap_or(false);
                    verse_hyphen.insert(key, syllable.hyphen);
                    children.push_str(&syl(*verse, syllable, before));
                }
            }
            let note = |out: &mut String, i: usize, pitch: &Pitch, state: &mut HashMap<(i32, i32), i32>, with_dur: bool, inner: &str| {
                let continued = !piece.first || tied_in.contains(&(s, v, piece.index, i));
                let key = (pitch.step, pitch.octave);
                let expected = state.get(&key).copied().unwrap_or_else(|| key_alter(fifths, pitch.step));
                let mut accid = String::new();
                if !continued && (pitch.alter != expected || pitch.forced) {
                    let _ = write!(accid, " accid=\"{}\"", accid_value(pitch.alter));
                } else if pitch.alter != 0 {
                    let _ = write!(accid, " accid.ges=\"{}\"", accid_value(pitch.alter));
                }
                state.insert(key, pitch.alter);
                let note_id = if *chord { format!("{id}-p{i}") } else { id.clone() };
                let duration = if with_dur { format!("{}{}", dur(piece.written), grace_attrs(event.grace)) } else { String::new() };
                let _ = write!(
                    out,
                    "<note xml:id=\"{note_id}\" pname=\"{}\" oct=\"{}\"{duration}{accid}>{inner}</note>",
                    PNAMES[pitch.step as usize], pitch.octave
                );
            };
            if *chord {
                let _ = write!(out, "<chord xml:id=\"{id}\"{}{}>", dur(piece.written), grace_attrs(event.grace));
                for (i, (pitch, _)) in pitches.iter().enumerate() {
                    note(out, i, pitch, state, false, "");
                }
                out.push_str(&children);
                out.push_str("</chord>");
            } else if let Some((pitch, _)) = pitches.first() {
                note(out, 0, pitch, state, true, &children);
            }
        }
    }
}

fn syl(verse: u32, syllable: &Syllable, after_hyphen: bool) -> String {
    let wordpos = match (after_hyphen, syllable.hyphen) {
        (false, true) => " wordpos=\"i\"",
        (true, true) => " wordpos=\"m\"",
        (true, false) => " wordpos=\"t\"",
        (false, false) => "",
    };
    let con = if syllable.hyphen {
        " con=\"d\""
    } else if syllable.extender {
        " con=\"u\""
    } else {
        ""
    };
    format!("<verse n=\"{verse}\"><syl{wordpos}{con}>{}</syl></verse>", escape(&syllable.text))
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys() {
        assert_eq!(super::key_alter(2, 3), 1);
        assert_eq!(super::key_alter(2, 0), 1);
        assert_eq!(super::key_alter(2, 4), 0);
        assert_eq!(super::key_alter(-1, 6), -1);
        assert_eq!(super::key_sig(-3), "3f");
    }
}
