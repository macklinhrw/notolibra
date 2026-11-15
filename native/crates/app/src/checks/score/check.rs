//! The Score applet's and live score embeds' off-screen check
//! (`NOTOLIBRA_CAPTURE=<dir/native.png> NOTOLIBRA_SCORE_TEST=1`;
//! docs/sheet-music.md): a hidden window, a scratch vault
//! (`/tmp/notolibra-score-test-<pid>/Vault`) with a note embedding a score.
//! Nothing sounds (hidden runs are silent).
//!
//! Through real key and mouse events it checks: the embed's editor draws
//! in the note; a click on a note selects it, ⌥↑ raises it a step and the
//! file follows; ⇧N, letters and a note value write notes (Dorico's note
//! input) and the file follows; Esc twice gives the keys back to the note;
//! ⌘Z undoes; Space plays and the playhead moves, silently; the Score applet opens the file with its toolbar and writes
//! what's typed there after the save delay; and `/music` makes a score,
//! embeds it, and starts note input in it. Pictures: `native-score-<state>.png`.

use crate::checks::code::check::{ALT, CMD, Driver, SHIFT, key_code};
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use score_editor::ScoreEditor;
use std::path::{Path, PathBuf};

/// A Piano recording: a C major scale with the pedal, then a chord.
const RECORDING: &str = "# Piano · Friday, November 6, 2026 at 12:10 PM\n\n0:04 · 9 notes\n\n```midi-notes\n# seconds from the first note; middle C is C4 (MIDI 60)\n# start  length  note  velocity\n0.000    0.400   C4    60\n0.400    0.400   D4    64\n0.800    0.400   E4    68\n1.200    0.400   F4    72\n1.600    0.400   G4    76\n2.000    0.400   A4    80\n2.400    0.400   B4    84\n2.800    1.200   C5    88\n2.000    2.000   pedal\n3.000    1.000   C3    70\n```\n\nAfter.\n";

const TUNE: &str = "\\relative c'' { \\time 4/4 c4 d e f | g1 }\n";

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-score-test-{}", std::process::id()))
}

pub fn scratch_vault() -> PathBuf {
    let dir = scratch_dir();
    let _ = std::fs::remove_dir_all(&dir);
    let vault = dir.join("Vault");
    let _ = std::fs::create_dir_all(vault.join("Scores"));
    let _ = std::fs::write(vault.join("Music.md"), "# Music\n\nA tune:\n\n![[Tune.ly]]\n\nAfter the tune.\n");
    let _ = std::fs::write(vault.join("Scores/Tune.ly"), TUNE);
    let _ = std::fs::create_dir_all(vault.join("Piano"));
    // NOTOLIBRA_SCORE_RECORDING=<file>: a real recording instead.
    let recording =
        std::env::var_os("NOTOLIBRA_SCORE_RECORDING").and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_else(|| RECORDING.into());
    let _ = std::fs::write(vault.join("Piano/Recording.md"), recording);
    vault
}

fn letters(d: &Driver, text: &str) {
    for ch in text.chars() {
        if let Some((code, shift)) = key_code(ch) {
            d.key(code, &ch.to_string(), if shift { SHIFT } else { 0 });
        }
    }
}

fn click(d: &Driver, cx: &mut AsyncApp, at: Point<Pixels>) {
    let _ = d.window.update(cx, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
            cx,
        );
    });
    d.draw();
}

fn look<R>(view: &Entity<ScoreEditor>, cx: &mut AsyncApp, f: impl FnOnce(&ScoreEditor, &App) -> R) -> R {
    cx.update(|cx| f(view.read(cx), cx))
}

/// The first `count` pitches of a score's top voice, as written.
fn pitches(view: &Entity<ScoreEditor>, cx: &mut AsyncApp) -> Vec<String> {
    look(view, cx, |v, _| {
        v.score().staves[0].voices[0]
            .iter()
            .filter_map(|e| match &e.kind {
                score::model::Kind::Note { pitches, .. } => Some(score::write::pitch_name(&pitches[0].0)),
                _ => None,
            })
            .collect()
    })
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(mut d) = Driver::new("score", workspace, window, path, cx) else {
        log::error!("score: no window");
        return;
    };
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    if !score::verovio::available() {
        d.ok("Verovio is built (scripts/build-verovio.sh)", false, "libverovio.dylib wasn't found");
        d.summary();
        return;
    }
    d.frames(400, cx).await;

    // The note with the embed.
    let note_id = d
        .act(cx, |ws, window, cx| {
            ws.open_note(
                &vault.join("Music.md"),
                None,
                crate::workspace::LinkOptions { keep: true, ..Default::default() },
                None,
                false,
                window,
                cx,
            )
        })
        .flatten();
    let Some(note_id) = note_id else {
        d.ok("the note opens", false, "no pane");
        d.summary();
        return;
    };
    let editor = d
        .until(4000, cx, |cx| d.read(cx, |ws, _| ws.note_view(&note_id)).is_some())
        .await
        .and_then(|_| d.read(cx, |ws, cx| ws.note_view(&note_id).map(|n| n.read(cx).editor())));
    let Some(editor) = editor else {
        d.ok("the note opens", false, "no editor");
        d.summary();
        return;
    };
    let tune = "Scores/Tune.ly";
    let live = d.until(5000, cx, |cx| cx.update(|cx| editor.read(cx).live_score_for_test(tune).is_some_and(|v| v.read(cx).drawn()))).await;
    d.ok("the embed shows the score editor, engraved", live.is_some(), "");
    let Some(view) = cx.update(|cx| editor.read(cx).live_score_for_test(tune)) else {
        d.summary();
        return;
    };
    d.frames(300, cx).await;
    d.shot("embed", None, cx).await;
    d.ok("it reads the file's notes", pitches(&view, cx) == ["c''", "d''", "e''", "f''", "g''"], format!("{:?}", pitches(&view, cx)));

    // A click on the first note selects it.
    let first = look(&view, cx, |v, _| v.score().staves[0].voices[0][0].id.clone());
    let at = look(&view, cx, |v, _| v.item_position(&first));
    if let Some(at) = at {
        click(&d, cx, at);
    }
    d.frames(150, cx).await;
    let selected = look(&view, cx, |v, _| v.editing().selection.clone());
    d.ok("a click on a note selects it", selected.iter().any(|(_, _, id)| *id == first), format!("{selected:?} at {at:?}"));
    let focused = d.with_window(cx, |window, cx| view.read(cx).focus_handle(cx).is_focused(window)).unwrap_or(false);
    d.ok("the click focuses the score, not the note", focused, "");
    let note_text = cx.update(|cx| editor.read(cx).text().to_owned());
    d.ok("the note's text is untouched by the click", note_text.contains("![[Tune.ly]]"), "");

    // ⌥↑ raises it a step; the file follows.
    d.key(126, "\u{f700}", ALT);
    d.frames(200, cx).await;
    let file = std::fs::read_to_string(vault.join(tune)).unwrap_or_default();
    d.ok(
        "⌥↑ raises the selected note a step",
        pitches(&view, cx).first().map(String::as_str) == Some("d''"),
        format!("{:?}", pitches(&view, cx)),
    );
    d.ok("the file is written after the change", file.contains("d''4 d''") || file.starts_with("{ \\time 4/4 d''"), file.trim());

    // ⌘Z undoes it.
    d.key(6, "z", CMD);
    d.frames(150, cx).await;
    d.ok("⌘Z undoes", pitches(&view, cx).first().map(String::as_str) == Some("c''"), format!("{:?}", pitches(&view, cx)));

    // Space plays from the selection (on the silent engine hidden runs
    // use), the playhead moves on, and Space again stops.
    d.key(49, " ", 0);
    let moved =
        d.until(3000, cx, |cx| look(&view, cx, |v, _| v.playhead_for_test().is_some_and(|p| p > score::frac::Frac::new(1, 4)))).await;
    d.ok("Space plays, and the playhead moves", moved.is_some(), format!("{:?}", look(&view, cx, |v, _| v.playhead_for_test())));
    d.key(49, " ", 0);
    d.frames(80, cx).await;
    d.ok("Space again stops", !look(&view, cx, |v, _| v.playing()), "");

    // The Instruments panel: Return on the staff, "violin", Return chooses
    // the first match; the file keeps it as the staff's midiInstrument; ⌘Z
    // gives it back to the defaults; Esc closes the panel.
    let _ = cx.update(|cx| view.update(cx, |v, cx| v.open_instruments(cx)));
    d.frames(80, cx).await;
    let rows = look(&view, cx, |v, _| v.instruments_for_test());
    d.ok(
        "the Instruments panel lists the staff, on the default",
        rows.as_ref().is_some_and(|r| r.len() == 1 && r[0].1.starts_with("Default") && !r[0].2),
        format!("{rows:?}"),
    );
    d.key(36, "\r", 0);
    letters(&d, "violin");
    d.frames(120, cx).await;
    d.shot("instruments", None, cx).await;
    d.key(36, "\r", 0);
    d.frames(200, cx).await;
    let rows = look(&view, cx, |v, _| v.instruments_for_test());
    let file = std::fs::read_to_string(vault.join(tune)).unwrap_or_default();
    d.ok(
        "choosing a sound saves it in the score",
        rows.as_ref().is_some_and(|r| r[0].2 && r[0].1.to_lowercase().contains("violin")) && file.contains("midiInstrument = \""),
        format!("{rows:?}; {}", file.trim()),
    );
    d.key(6, "z", CMD);
    d.frames(150, cx).await;
    let file = std::fs::read_to_string(vault.join(tune)).unwrap_or_default();
    d.ok("⌘Z gives the staff back to the defaults", !file.contains("midiInstrument"), file.trim());
    d.key(53, "\u{1b}", 0);
    d.frames(60, cx).await;
    d.ok("Esc closes the panel", look(&view, cx, |v, _| v.instruments_for_test()).is_none(), "");

    // With NOTOLIBRA_SCORE_PLUGINS=1 (it needs Ivory installed): the piano
    // staff plays on Ivory, after waiting for it to load.
    if std::env::var_os("NOTOLIBRA_SCORE_PLUGINS").is_some() {
        score::perform::set_library(score::perform::Library { ivory: true, bbc: true, pigments: true });
        d.key(49, " ", 0);
        d.frames(30, cx).await;
        let waiting = look(&view, cx, |v, _| v.loading_for_test());
        let played =
            d.until(90_000, cx, |cx| look(&view, cx, |v, _| v.playhead_for_test().is_some_and(|p| p > score::frac::Frac::new(1, 4)))).await;
        d.ok("with Ivory on, Play waits for it to load, then plays", played.is_some(), format!("waited for {waiting:?}, then {played:?}"));
        d.key(49, " ", 0);
        d.frames(80, cx).await;
        score::perform::set_library(score::perform::Library::default());
    }

    // Note input: ⇧N at the selection, eighths, then a quarter.
    d.key(45, "N", SHIFT);
    d.frames(80, cx).await;
    let input = look(&view, cx, |v, _| v.editing().caret.is_some());
    d.ok("⇧N starts note input", input, "");
    letters(&d, "5ab6g");
    d.frames(400, cx).await;
    d.shot("input", None, cx).await;
    let now = pitches(&view, cx);
    // From c'' the nearest a is a' (Dorico's nearest octave); then b', g'.
    d.ok(
        "A–G write notes at the caret, nearest the last, over what was there",
        now == ["a'", "b'", "g'", "e''", "f''", "g''"],
        format!("{now:?}"),
    );
    let file = std::fs::read_to_string(vault.join(tune)).unwrap_or_default();
    d.ok("the file has the written notes", file.contains("a'8 b' g'4 e'' f''"), file.trim());
    let caret_shown = look(&view, cx, |v, _| v.drawn());
    d.ok("the engraving follows each note", caret_shown, "");

    // A click in note input writes a note where it lands: e'' (two lines
    // above the treble staff's middle) on the second bar's third beat.
    let target = look(&view, cx, |v, _| v.point_for_test(0, score::frac::Frac::new(3, 2), 5 * 7 + 2));
    if let Some(at) = target {
        click(&d, cx, at);
    }
    d.frames(400, cx).await;
    let written = look(&view, cx, |v, _| {
        v.score().staves[0].voices[0].iter().find(|e| e.time == score::frac::Frac::new(3, 2)).and_then(|e| match &e.kind {
            score::model::Kind::Note { pitches, .. } => Some(score::write::pitch_name(&pitches[0].0)),
            _ => None,
        })
    });
    d.ok("a click in note input writes a note where it lands", written.as_deref() == Some("e''"), format!("{written:?} at {target:?}"));
    d.shot("click-input", None, cx).await;

    // Esc twice: input stops, then the note has the keys back.
    d.key(53, "\u{1b}", 0);
    d.key(53, "\u{1b}", 0);
    d.key(53, "\u{1b}", 0);
    d.frames(150, cx).await;
    let note_focused = d.with_window(cx, |window, cx| editor.read(cx).focus_handle(cx).is_focused(window)).unwrap_or(false);
    d.ok("Esc gives the keys back to the note", note_focused, "");

    // The LilyPond itself: the Source view (the toolbar's </>), typed in.
    let _ = d.window.update(cx, |_, window, cx| view.update(cx, |v, cx| v.toggle_source(window, cx)));
    d.frames(150, cx).await;
    let open = look(&view, cx, |v, _| v.source_for_test().is_some());
    d.ok("the Source view opens", open, "");
    d.key(0, "a", CMD);
    d.type_text("{ c''2 g'' }");
    d.frames(400, cx).await;
    d.shot("source", None, cx).await;
    let typed = pitches(&view, cx);
    d.ok("typed LilyPond becomes the music", typed == ["c''", "g''"], format!("{typed:?}"));
    let file = std::fs::read_to_string(vault.join(tune)).unwrap_or_default();
    d.ok("and is saved as typed", file == "{ c''2 g'' }", file.trim());
    let note_text = cx.update(|cx| editor.read(cx).text().to_owned());
    d.ok("typing there leaves the note alone", note_text.contains("![[Tune.ly]]") && note_text.contains("After the tune."), "");
    // ⌥↑ in the text doesn't move the note's lines.
    d.key(126, "\u{f700}", ALT);
    d.frames(100, cx).await;
    let after = cx.update(|cx| editor.read(cx).text().to_owned());
    d.ok("the note's own keys stay out while the score has them", after == note_text, "");
    d.type_text(" h4");
    d.frames(300, cx).await;
    let problem = look(&view, cx, |v, _| v.source_for_test().flatten());
    d.ok(
        "LilyPond that doesn't read says why, and the music waits",
        problem.as_deref().is_some_and(|p| p.contains("\"h\"")) && pitches(&view, cx) == ["c''", "g''"],
        format!("{problem:?}"),
    );
    let file = std::fs::read_to_string(vault.join(tune)).unwrap_or_default();
    // (The space typed first still read, and was saved as typed.)
    d.ok("and nothing unreadable is saved", file.trim_end() == "{ c''2 g'' }", format!("{file:?}"));
    // Back to the tune for the applet's steps.
    d.key(0, "a", CMD);
    d.type_text("{ \\time 4/4 a'8 b' g'4 e'' f'' | g''2 e''4 }");
    d.frames(300, cx).await;
    let _ = d.window.update(cx, |_, window, cx| view.update(cx, |v, cx| v.toggle_source(window, cx)));
    d.frames(100, cx).await;

    // The Score applet: the same file, with its toolbar.
    let pane = d
        .act(cx, |ws, window, cx| {
            ws.open_score(tune, None, crate::workspace::LinkOptions { keep: true, ..Default::default() }, false, window, cx)
        })
        .flatten();
    let applet = match &pane {
        Some(id) => d
            .until(4000, cx, |cx| d.read(cx, |ws, cx| ws.score(id).and_then(|p| p.read(cx).editor()).is_some_and(|e| e.read(cx).drawn())))
            .await
            .and_then(|_| d.read(cx, |ws, cx| ws.score(id).and_then(|p| p.read(cx).editor()))),
        None => None,
    };
    d.ok("a .ly file opens in the Score applet, engraved", applet.is_some(), format!("{pane:?}"));
    if let (Some(applet), Some(id)) = (applet, pane.clone()) {
        d.frames(300, cx).await;
        d.shot("applet", None, cx).await;
        d.ok(
            "it shows the music as saved",
            pitches(&applet, cx).starts_with(&["a'".into(), "b'".into(), "g'".into()]),
            format!("{:?}", pitches(&applet, cx)),
        );
        d.with_window(cx, |window, cx| {
            let handle = applet.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        });
        d.key(45, "N", SHIFT);
        letters(&d, "8c");
        d.frames(150, cx).await;
        let dirty = d.read(cx, |ws, cx| ws.score(&id).is_some_and(|p| p.read(cx).dirty()));
        d.ok("an edit marks the tab unsaved until the save", dirty, "");
        d.frames(900, cx).await;
        let saved = d.read(cx, |ws, cx| ws.score(&id).is_some_and(|p| !p.read(cx).dirty()));
        let file = std::fs::read_to_string(vault.join(tune)).unwrap_or_default();
        // ⇧N with nothing selected starts after the last note (the clicked
        // e''); 8 is a whole note, c the nearest c to e''.
        d.ok("the applet saves after half a second", saved && file.contains("e''4 c''1"), file.trim());
        d.key(53, "\u{1b}", 0);
    }

    // `/music` in the note: a new score, embedded, in note input.
    let _ = d.act(cx, |ws, window, cx| {
        ws.open_note(
            &vault.join("Music.md"),
            None,
            crate::workspace::LinkOptions { keep: true, ..Default::default() },
            None,
            false,
            window,
            cx,
        )
    });
    d.frames(200, cx).await;
    let end = cx.update(|cx| editor.read(cx).text().len());
    let _ = d.window.update(cx, |_, window, cx| {
        editor.update(cx, |e, cx| {
            e.select_for_test(end as u32, end as u32, cx);
            window.focus(&e.focus_handle(cx), cx);
        })
    });
    d.frames(100, cx).await;
    d.type_text("\n/music");
    d.frames(200, cx).await;
    d.key(36, "\r", 0);
    let made = d.until(4000, cx, |cx| cx.update(|cx| editor.read(cx).text().contains("![[Scores/Score "))).await;
    let text = cx.update(|cx| editor.read(cx).text().to_owned());
    d.ok("/music embeds a new score", made.is_some(), text.lines().last().unwrap_or(""));
    let new_path = std::fs::read_dir(vault.join("Scores"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| format!("Scores/{}", e.file_name().to_string_lossy()))
        .find(|p| p.contains("Score "));
    d.ok("it makes the file in the Scores folder", new_path.is_some(), format!("{new_path:?}"));
    if let Some(new_path) = new_path {
        let ready = d
            .until(4000, cx, |cx| cx.update(|cx| editor.read(cx).live_score_for_test(&new_path).is_some_and(|v| v.read(cx).drawn())))
            .await;
        d.ok("the new score shows in the note", ready.is_some(), "");
        if let Some(fresh) = cx.update(|cx| editor.read(cx).live_score_for_test(&new_path)) {
            let input = look(&fresh, cx, |v, _| v.editing().caret.is_some());
            let focused = d.with_window(cx, |window, cx| fresh.read(cx).focus_handle(cx).is_focused(window)).unwrap_or(false);
            d.ok("it starts in note input, with the keys", input && focused, format!("input {input}, focused {focused}"));
            letters(&d, "cdef");
            d.frames(500, cx).await;
            d.shot("music-command", None, cx).await;
            let file = std::fs::read_to_string(vault.join(&new_path)).unwrap_or_default();
            d.ok("notes typed there are saved", file.contains("c''4 d'' e'' f''"), file.trim());
        }
    }
    // A Piano recording's note: its notes as a roll that plays.
    let recording_id = d
        .act(cx, |ws, window, cx| {
            ws.open_note(
                &vault.join("Piano/Recording.md"),
                None,
                crate::workspace::LinkOptions { keep: true, ..Default::default() },
                None,
                false,
                window,
                cx,
            )
        })
        .flatten();
    let recording_editor = match recording_id {
        Some(id) => d
            .until(4000, cx, |cx| d.read(cx, |ws, _| ws.note_view(&id)).is_some())
            .await
            .and_then(|_| d.read(cx, |ws, cx| ws.note_view(&id).map(|n| n.read(cx).editor()))),
        None => None,
    };
    let roll = match &recording_editor {
        Some(editor) => d
            .until(4000, cx, |cx| cx.update(|cx| editor.read(cx).roll_for_test().is_some()))
            .await
            .and_then(|_| cx.update(|cx| editor.read(cx).roll_for_test())),
        None => None,
    };
    d.ok(
        "a recording's notes show as a piano roll",
        roll.as_ref().is_some_and(|r| {
            cx.update(|cx| r.read(cx).notes())
                == piano::model::notes_in_note(&std::fs::read_to_string(vault.join("Piano/Recording.md")).unwrap_or_default())
                    .iter()
                    .filter(|p| p.is_note())
                    .count()
        }),
        "",
    );
    if let (Some(roll), Some(editor)) = (roll, recording_editor) {
        d.frames(200, cx).await;
        d.shot("roll", None, cx).await;
        let _ = d.with_window(cx, |window, cx| {
            let handle = roll.read(cx).focus_handle().clone();
            handle.focus(window, cx);
        });
        d.key(49, " ", 0);
        let moved = d.until(3000, cx, |cx| cx.update(|cx| roll.read(cx).position() > 0.5)).await;
        d.ok("Space plays it, and the playhead moves", moved.is_some(), format!("{}", cx.update(|cx| roll.read(cx).position())));
        d.key(49, " ", 0);
        d.frames(80, cx).await;
        d.ok("Space again stops", !cx.update(|cx| roll.read(cx).playing()), "");
        let _ = cx.update(|cx| roll.update(cx, |r, cx| r.edit_source(cx)));
        d.frames(150, cx).await;
        let shown = cx.update(|cx| editor.read(cx).rolls_shown_for_test());
        d.ok("</> shows the note list as text", shown == 0, format!("{shown} rolls still drawn"));
    }

    d.summary();
}
