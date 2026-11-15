//! The LilyPond subset to MEI, and engraving through Verovio
//! (docs/sheet-music.md). `cargo test -p score`.

fn mei(source: &str) -> String {
    score::lilypond_to_mei(source).unwrap_or_else(|e| panic!("{e}"))
}

fn count(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

#[test]
fn bars_ties_and_accidentals() {
    // A half note across the barline of 3/4 becomes two tied notes.
    let out = mei("\\relative c'' { \\time 3/4 c2 d2 e2 }");
    assert_eq!(count(&out, "<measure "), 2);
    assert_eq!(count(&out, "<tie "), 1);
    // F♯ shows its sharp once a bar; in G major, never.
    let out = mei("{ \\time 2/4 fis'8 fis' f' fis' | fis'2 }");
    assert_eq!(count(&out, "accid=\"s\""), 3, "{out}");
    assert_eq!(count(&out, "accid=\"n\""), 1);
    let out = mei("{ \\key g \\major fis'4 f' }");
    assert_eq!(count(&out, "accid=\"s\""), 0);
    assert_eq!(count(&out, "accid=\"n\""), 1);
    // A tied-to note doesn't repeat its accidental.
    let out = mei("{ \\time 2/4 bes'2~ | bes'2 }");
    assert_eq!(count(&out, "accid=\"f\""), 1);
}

#[test]
fn beams_follow_the_meter() {
    // 4/4: eighths in half bars; 6/8: in dotted quarters.
    assert_eq!(count(&mei("{ c'8 d' e' f' g' a' b' c'' }"), "<beam>"), 2);
    assert_eq!(count(&mei("{ \\time 6/8 c'8 d' e' f' g' a' }"), "<beam>"), 2);
    // Rests break beams; [ ] overrides.
    assert_eq!(count(&mei("{ \\time 2/4 c'8 r d' r }"), "<beam>"), 0);
    assert_eq!(count(&mei("{ \\time 2/4 c'8[ d' e' f'] }"), "<beam>"), 1);
    // A triplet's notes are beamed inside it.
    let out = mei("{ \\tuplet 3/2 { c'8 d' e' } f'4 g'2 }");
    assert!(out.contains("<tuplet num=\"3\" numbase=\"2\" bracket.visible=\"false\"><beam>"), "{out}");
}

#[test]
fn staves_voices_lyrics_chords_repeats() {
    let out = mei("\\new PianoStaff << \\new Staff { c''1 } \\new Staff { \\clef bass c1 } >>");
    assert!(out.contains("<staffGrp symbol=\"brace\""));
    assert!(out.contains("<clef shape=\"F\" line=\"4\"/>"));
    let out = mei("{ << { e''2 f'' } \\\\ { c''2 a' } >> }");
    assert!(out.contains("<layer n=\"2\">"));
    let out = mei("{ c'4( d') e' f' } \\addlyrics { Hel -- lo there }");
    assert!(out.contains("<syl wordpos=\"i\" con=\"d\">Hel</syl>"));
    assert!(out.contains("<syl wordpos=\"t\">lo</syl>"));
    // The slurred d' is a melisma: "there" goes on e'.
    assert_eq!(count(&out, "<verse "), 3);
    let out = mei("<< \\chords { c2 g:7 } { c'2 b } >>");
    assert!(out.contains("<harm staff=\"1\" tstamp=\"3\" place=\"above\">G7</harm>"), "{out}");
    let out = mei("{ c''1 \\repeat volta 2 { d''1 } \\alternative { { e''1 } { f''1 } } }");
    assert!(out.contains("left=\"rptstart\""));
    assert!(out.contains("<ending n=\"1\">") && out.contains("<ending n=\"2\">"));
    let out = mei("\\relative c'' { \\partial 4 g4 | c1 }");
    assert!(out.contains("<measure xml:id=\"m0\" n=\"0\" metcon=\"false\">"));
}

#[test]
fn errors_name_what_is_supported() {
    for (source, says) in [
        ("{ c4 \\override Stem.color = #red }", "\\override"),
        ("{ c4 h4 }", "\"h\""),
        ("{ \\afterGrace d2 { c16 } }", "\\afterGrace"),
        ("{ c4 d4", "no closing"),
        ("\\new Lyrics { a }", "\\addlyrics"),
    ] {
        let error = score::read_lilypond(source).unwrap_err();
        assert!(error.contains(says), "{source}: {error}");
        assert!(error.starts_with("line 1:"), "{error}");
    }
}

#[test]
fn engraves() {
    if !score::verovio::available() {
        eprintln!("skipped: libverovio.dylib isn't built (native/scripts/build-verovio.sh)");
        return;
    }
    let palette = score::Palette { text: "#123456".into() };
    let engraving =
        score::engrave_lilypond("\\relative c'' { \\tempo 4 = 90 \\key d \\major d4 fis8 a d4 cis | d1 \\bar \"|.\" }", &palette, 500.)
            .unwrap();
    assert_eq!(engraving.width, 500.);
    assert!(engraving.height > 40. && engraving.height < 200., "{}", engraving.height);
    assert!(engraving.svg.contains("color=\"#123456\" fill=\"#123456\""));
    assert_eq!(count(&engraving.svg, "class=\"note\""), 6);
    assert!(
        engraving.svg.contains("<tspan font-family=\"Apple Symbols\">\u{2669}</tspan>"),
        "metronome mark as Unicode, in a font that has it"
    );
    assert!(!engraving.svg.contains("font-family=\"Leipzig\""));
    // Long music breaks into systems, not wider pages.
    let long = format!("{{ {} }}", "c'8 d' e' f' g' a' b' c'' ".repeat(24));
    let engraving = score::engrave_lilypond(&long, &palette, 400.).unwrap();
    assert_eq!(engraving.width, 400.);
    assert!(count(&engraving.svg, "class=\"system\"") > 3);
    // MusicXML, plain and compressed.
    let xml = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/minuet.musicxml")).unwrap();
    let engraving = score::engrave_musicxml(&xml, &palette, 500.).unwrap();
    assert_eq!(count(&engraving.svg, "class=\"note\""), 8);
    assert!(engraving.svg.contains("Test Minuet"));
    assert!(score::engrave_musicxml(b"<score-partwise>broken", &palette, 500.).is_err());
}

#[test]
fn geometry_matches_the_engraving() {
    if !score::verovio::available() {
        return;
    }
    let palette = score::Palette { text: "#000000".into() };
    let score = score::read_lilypond("\\relative c'' { \\time 2/4 c4 e | <c e g>2 | r4 g, }").unwrap();
    let (engraving, geometry) = score::engrave_score(&score, &palette, 500.).unwrap();
    // Three bars, one staff each, inside the picture.
    assert_eq!(geometry.staves.len(), 3, "{:?}", geometry.staves);
    for staff in &geometry.staves {
        assert!(
            staff.left >= 0. && staff.right <= engraving.width + 0.5 && staff.top > 0. && staff.space > 4. && staff.space < 12.,
            "{staff:?}"
        );
    }
    // Every note, chord note and rest is found, left to right in time.
    let voice = &score.staves[0].voices[0];
    let x = |i: usize| {
        let e = &voice[i];
        let id = if matches!(e.kind, score::model::Kind::Note { chord: true, .. }) { format!("{}-p0", e.id) } else { e.id.clone() };
        geometry.items[&id].x
    };
    assert!(x(0) < x(1) && x(1) < x(2) && x(2) < x(3) && x(3) < x(4));
    // Higher notes sit higher: e'' above c''.
    assert!(geometry.items[&voice[1].id].y < geometry.items[&voice[0].id].y);
    // The caret at the second beat of bar 1 is at e''.
    let (caret, _) = geometry.x_at(&score, 0, score::frac::Frac::new(1, 4)).unwrap();
    assert!((caret - x(1)).abs() < 1.);
    // A click on c'' finds it.
    let c = geometry.items[&voice[0].id];
    assert_eq!(geometry.hit(c.x + 3., c.y, 8.), Some(voice[0].id.as_str()));
}

#[test]
fn the_playhead_moves_smoothly() {
    if !score::verovio::available() {
        return;
    }
    use score::frac::Frac;
    let palette = score::Palette { text: "#000000".into() };
    // A bar rest between notes, and notes across barlines.
    let score = score::read_lilypond("{ \\time 2/4 c''4 d'' | R2 | e''8 f'' g''4 | a''2 }").unwrap();
    let (_, geometry) = score::engrave_score(&score, &palette, 600.).unwrap();
    let mut last = f32::MIN;
    let mut biggest = 0f32;
    let mut t = Frac::ZERO;
    while t < Frac::int(2) {
        let (x, _) = geometry.x_at(&score, 0, t).unwrap();
        assert!(x >= last - 0.01, "the playhead went back at {t:?}: {last} -> {x}");
        if last > f32::MIN {
            biggest = biggest.max(x - last);
        }
        last = x;
        t = t + Frac::new(1, 64);
    }
    // In 64ths, no step is more than a few pixels: no jump to a bar rest's
    // middle, no hop at a barline.
    assert!(biggest < 12., "a jump of {biggest}px");
    // The last bar spreads its beats too (none piled on its first note).
    let (a, _) = geometry.x_at(&score, 0, Frac::new(3, 2)).unwrap();
    let (b, _) = geometry.x_at(&score, 0, Frac::new(7, 4)).unwrap();
    assert!(b - a > 10., "the last bar's beats: {a} {b}");
}

#[test]
fn reads_a_full_score_written_by_hand() {
    // The shapes the Lacrimosa file uses: variables, \lyricmode words sung
    // by named voices, \with names, \markup text, a \tempo in each part.
    let source = r#"\version "2.24.0"
\header { title = "Lacrimosa" composer = "W. A. Mozart" tagline = ##f }
global = { \key d \minor \time 12/8 \tempo "Larghetto" }
soprano = { a'4.\p ~ a'8( f'') d'' d''4.^\markup { \italic cresc. } cis''8 r8 r8 }
bass = { d4. ~ d4 d8 e4. a,8 r8 r8 }
words = \lyricmode { La -- cri -- mo -- sa }
\score {
  <<
    \new ChoirStaff <<
      \new Staff \with { instrumentName = "Soprano" shortInstrumentName = "S." }
        \new Voice = "s" { \global \soprano }
      \new Lyrics \lyricsto "s" \words
      \new Staff \with { instrumentName = \markup \center-column { "Basso" "ed Organo" } }
        \new Voice = "b" { \clef bass \global \bass }
      \new Lyrics \lyricsto "b" \words
    >>
  >>
  \layout { }
  \midi { \tempo 4. = 50 }
}"#;
    let score = score::read_lilypond(source).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(score.staves.len(), 2);
    assert_eq!(score.staves[0].name.as_deref(), Some("Soprano"));
    assert_eq!(score.staves[0].short_name.as_deref(), Some("S."));
    assert_eq!(score.staves[1].name.as_deref(), Some("Basso ed Organo"));
    assert_eq!(score.tempos.len(), 1, "one Larghetto, not one per part");
    let sung: Vec<String> = score.staves[0].voices[0].iter().flat_map(|e| e.lyrics.iter().map(|(_, s)| s.text.clone())).collect();
    assert_eq!(sung, ["La", "cri", "mo", "sa"], "the tie and slur hold syllables");
    assert!(
        score.staves[0].voices[0].iter().any(|e| e.post.contains(&score::lilypond::ast::Post::Text { above: true, text: "cresc.".into() }))
    );
    // What the editor writes keeps the names and lyrics.
    let written = score::write::write(&score);
    let again = score::read_lilypond(&written).unwrap_or_else(|e| panic!("{e}\n{written}"));
    assert_eq!(again.staves[0].name.as_deref(), Some("Soprano"));
    assert_eq!(again.staves[1].voices[0].iter().filter(|e| !e.lyrics.is_empty()).count(), 4, "{written}");
    let mei = score::mei::write(&score);
    assert!(mei.contains("<label>Soprano</label><labelAbbr>S.</labelAbbr>"));
}

#[test]
fn the_playhead_skips_staves_hidden_on_a_system() {
    if !score::verovio::available() {
        return;
    }
    use score::frac::Frac;
    let palette = score::Palette { text: "#000000".into() };
    // Four staves; the first plays only in bar 1, so once it rests a whole
    // system Verovio leaves it out there (as the Lacrimosa's strings).
    let busy = "c''4 d'' e'' f'' | ".repeat(12);
    let source = format!(
        "<< \\new StaffGroup << \\new Staff {{ c''1 | {} }} \\new Staff {{ {busy} }} >> \\new ChoirStaff << \\new Staff {{ {busy} }} \\new Staff {{ {busy} }} >> >>",
        "R1 | ".repeat(11)
    );
    let score = score::read_lilypond(&source).unwrap();
    let (_, geometry) = score::engrave_score(&score, &palette, 500.).unwrap();
    let bars = score.barlines();
    let hidden = (0..12).filter(|m| geometry.staff_box(*m, 0).is_none()).count();
    assert!(hidden > 0, "no bar hides the resting staff; the test needs one");
    let mut t = Frac::ZERO;
    while t < Frac::int(12) {
        let measure = bars.partition_point(|b| *b <= t) - 1;
        for staff in 0..4 {
            if let Some((_, staff_box)) = geometry.x_at(&score, staff, t) {
                assert_eq!(staff_box.measure, measure, "staff {staff} at {t:?} drawn in bar {} not {measure}", staff_box.measure);
            } else {
                assert!(geometry.staff_box(measure, staff).is_none(), "staff {staff} lost its playhead in bar {measure}");
            }
        }
        t = t + Frac::new(1, 8);
    }
}

#[test]
fn dynamics_lines_and_the_pedal() {
    // A piano with a dynamics line between its hands and a pedal line
    // under them, as LilyPond writes piano music.
    let source = r#"
right = { \time 4/4 c''4 d'' e'' f'' | g''1 }
left = { \clef bass c4 g, c g, | c1 }
dyn = { s2\p\< s2 | s1\f }
ped = { s4\sustainOn s2. | s1\sustainOff\sustainOn }
\score {
  \new PianoStaff <<
    \new Staff = "up" \right
    \new Dynamics \dyn
    \new Staff = "down" \left
    \new Dynamics \with { pedalSustainStyle = #'mixed } { \ped c4\sustainOff }
  >>
}"#;
    // Notes in a Dynamics line are an error, named.
    let error = score::read_lilypond(source).unwrap_err();
    assert!(error.contains("Dynamics line"), "{error}");
    let source = source.replace(" c4\\sustainOff", " s4\\sustainOff");
    let read = score::read_lilypond(&source).unwrap();
    assert_eq!(read.staves.len(), 2);
    assert_eq!(read.staves[0].marks.len(), 3);
    assert_eq!(read.staves[1].pedal_style.as_deref(), Some("mixed"));
    // Both hands share the pedal; a change is an up and a down at once.
    let quarter = score::frac::Frac::new(1, 4);
    let pedal = read.pedal(0);
    assert_eq!(pedal, read.pedal(1));
    assert_eq!(
        pedal,
        [
            (score::frac::Frac::ZERO, true),
            (quarter * score::frac::Frac::int(4), false),
            (quarter * score::frac::Frac::int(4), true),
            (quarter * score::frac::Frac::int(8), false)
        ]
    );
    // The line's dynamics set both hands' loudness.
    let notes = score::midi::notes(&read);
    assert!(notes.iter().filter(|n| n.0 < score::frac::Frac::int(1)).all(|n| n.3 == 50), "{notes:?}");
    assert!(notes.iter().filter(|n| n.0 >= score::frac::Frac::int(1)).all(|n| n.3 == 96), "{notes:?}");

    let out = mei(&source);
    // A span a press, ending where it lifts (a change just short of it),
    // all on one line.
    assert_eq!(count(&out, "<pedal "), 2, "{out}");
    assert_eq!(count(&out, "form=\"pedline\""), 2);
    assert!(out.contains("tstamp=\"1\" tstamp2=\"0m+4.9375\""), "{out}");
    assert!(out.contains("tstamp=\"1\" tstamp2=\"1m+1\""), "{out}");
    assert_eq!(count(&out, "vgrp=\"101\""), 2);
    assert_eq!(count(&out, "<dynam "), 2);
    assert_eq!(count(&out, "<hairpin "), 1);
    assert!(out.contains("tstamp2=\"0m+5\"") || out.contains("tstamp2=\"1m+1\""), "{out}");
    // Engraving needs Verovio (native/scripts/build-verovio.sh); the MEI above doesn't.
    if score::verovio::available() {
        score::engrave_lilypond(&source, &score::Palette { text: "#000000".into() }, 1000.).unwrap_or_else(|e| panic!("{e}"));
    }

    // Written back and read again: the same marks.
    let written = score::write::write(&read);
    assert!(written.contains("\\new Dynamics \\with { pedalSustainStyle = #'mixed }"), "{written}");
    let again = score::read_lilypond(&written).unwrap_or_else(|e| panic!("{e}\n{written}"));
    assert_eq!(again.staves[0].marks, read.staves[0].marks, "{written}");
    assert_eq!(again.staves[1].marks, read.staves[1].marks, "{written}");
    assert_eq!(again.pedal(1), pedal);

    // Pedal on notes works too.
    let out = mei("{ c'4\\sustainOn d' e'\\sustainOff\\sustainOn f' | g'1\\sustainOff }");
    assert_eq!(count(&out, "<pedal "), 2, "{out}");
}

#[test]
fn grace_notes() {
    let source = "\\relative c'' { \\time 2/4 c4 \\acciaccatura c8 d4 | \\grace { e16 f } g4 \\appoggiatura a8 g4 }";
    let read = score::read_lilypond(source).unwrap();
    let voice = &read.staves[0].voices[0];
    // Grace notes take no time, just before their note.
    let graces: Vec<(Option<&str>, score::frac::Frac)> = voice.iter().filter(|e| e.grace.is_some()).map(|e| (e.grace, e.time)).collect();
    let half = score::frac::Frac::new(1, 2);
    let quarter = score::frac::Frac::new(1, 4);
    assert_eq!(
        graces,
        [(Some("acciaccatura"), quarter), (Some("grace"), half), (Some("grace"), half), (Some("appoggiatura"), half + quarter)]
    );
    assert_eq!(read.end(), score::frac::Frac::int(1));
    // \relative counts them.
    assert!(voice.iter().any(|e| matches!(&e.kind, score::model::Kind::Note { pitches, .. } if pitches[0].0.octave == 5 && pitches[0].0.step == 2 && e.grace.is_some())));

    let out = mei(source);
    assert_eq!(count(&out, "grace=\"unacc\" stem.mod=\"1slash\""), 1, "{out}");
    assert_eq!(count(&out, "grace=\"acc\""), 3);
    // The two-note \grace is beamed; acciaccatura and appoggiatura slurred.
    assert_eq!(count(&out, "<beam"), 1, "{out}");
    assert_eq!(count(&out, "<slur "), 2);
    // Engraving needs Verovio (native/scripts/build-verovio.sh); the MEI above doesn't.
    if score::verovio::available() {
        score::engrave_lilypond(source, &score::Palette { text: "#000000".into() }, 800.).unwrap();
    }

    // They sound a 32nd each before the beat, the beat's note on it.
    let notes = score::midi::notes(&read);
    let at = |key: u8| notes.iter().find(|n| n.2 == key).map(|n| (n.0, n.1)).unwrap();
    let step = score::frac::Frac::new(1, 32);
    assert_eq!(at(72 + 2), (quarter, half)); // d'' on its beat
    assert_eq!(at(76), (half - step - step, half - step)); // e'' grace
    assert_eq!(at(77), (half - step, half)); // f'' grace
    // The c'' before the acciaccatura on c'' lets go for it.
    assert_eq!(notes[0].1, quarter - step);

    // Written back the same.
    let written = score::write::write(&read);
    assert!(
        written.contains("\\acciaccatura c''8") && written.contains("\\grace { e''16 f'' }") && written.contains("\\appoggiatura a''8"),
        "{written}"
    );
    let again = score::read_lilypond(&written).unwrap();
    let kinds = |s: &score::model::Score| s.staves[0].voices[0].iter().map(|e| (e.time, e.length, e.grace)).collect::<Vec<_>>();
    assert_eq!(kinds(&again), kinds(&read), "{written}");
}
