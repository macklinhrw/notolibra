//! The Piano applet's off-screen check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_PIANO_TEST=1`), a port of `archive/electron/scripts/test-piano.mjs`: a hidden
//! window, a scratch vault (`/tmp/notolibra-piano-test-<pid>/Vault`), and a
//! CoreMIDI virtual source standing in for the keyboard. Nothing sounds:
//! the applet sends no MIDI and plays nothing.
//!
//! It opens Piano from a new tab's launcher, plugs the virtual keyboard in
//! (the applet hears it through CoreMIDI's notification, no reload), then
//! checks: held keys lit, measured from the message to the frame that shows
//! them; the chord and the notes beneath; the pedal holding released keys
//! and its label; an empty take saving nothing; a recording saved to the
//! Piano folder in the documented format, read back, and opened; a take
//! discarded with ×; unplugging letting go of held keys; and an idle pane
//! drawing nothing. Pictures: `native-piano-<state>.png`.

use crate::checks::code::check::{Driver, stats};
use crate::piano::PianoPane;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use piano::midi::VirtualKeyboard;
use piano::model::{Played, format_note_list, notes_in_note};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const DEVICE: &str = "Notolibra Test Piano";

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-piano-test-{}", std::process::id()))
}

pub fn scratch_vault() -> PathBuf {
    let dir = scratch_dir();
    let _ = std::fs::remove_dir_all(&dir);
    let vault = dir.join("Vault");
    let _ = std::fs::create_dir_all(&vault);
    let _ = std::fs::write(vault.join("Welcome.md"), "# Welcome\n\nNotes.\n");
    vault
}

fn look<R>(view: &Entity<PianoPane>, cx: &mut AsyncApp, f: impl FnOnce(&PianoPane, &App) -> R) -> R {
    cx.update(|cx| f(view.read(cx), cx))
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(mut d) = Driver::new("piano", workspace, window, path, cx) else {
        log::error!("piano: no window");
        return;
    };
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    d.frames(500, cx).await;
    d.act(cx, |ws, window, cx| {
        ws.open_launcher_tab(None, window, cx);
    });
    d.frames(200, cx).await;
    d.type_text("piano");
    d.frames(150, cx).await;
    d.key(36, "\r", 0);
    let opened = d.until(3000, cx, |cx| d.active(cx).1 == "piano").await.is_some();
    let (id, kind, _) = d.active(cx);
    d.ok("the launcher's Piano applet opens in its tab", opened && kind == "piano", &kind);
    let Some(view) =
        d.until(3000, cx, |cx| d.read(cx, |ws, _| ws.piano_view(&id)).is_some()).await.and_then(|_| d.read(cx, |ws, _| ws.piano_view(&id)))
    else {
        d.summary();
        return;
    };
    d.frames(200, cx).await;
    let status = look(&view, cx, |p, cx| p.shown_for_test(cx).0);
    d.ok("MIDI access is ready", !status.starts_with("Looking") && !status.starts_with("MIDI"), &status);

    // Plugging a keyboard in is noticed (CoreMIDI's notification, not a reload).
    let keyboard = match VirtualKeyboard::new(DEVICE) {
        Ok(keyboard) => keyboard,
        Err(error) => {
            d.ok("a virtual MIDI keyboard", false, error);
            d.summary();
            return;
        }
    };
    let heard =
        d.until(5000, cx, |cx| cx.update(|cx| crate::piano::Piano::get(cx).read(cx).with(|s| s.devices.iter().any(|n| n == DEVICE)))).await;
    d.ok(
        "a keyboard plugged in is picked up",
        heard.is_some(),
        format!("{:?}", cx.update(|cx| crate::piano::Piano::get(cx).read(cx).with(|s| s.devices.clone()))),
    );
    d.frames(100, cx).await;
    let (status, _, small, _, _) = look(&view, cx, |p, cx| p.shown_for_test(cx));
    d.ok(
        "the bar names the device; Play something",
        status.contains(DEVICE) || status.ends_with("MIDI devices"),
        format!("{status} | {small}"),
    );

    let send = |bytes: &[u8]| {
        if let Err(error) = keyboard.send(bytes) {
            log::error!("piano: {error}");
        }
    };
    // Keys light within a frame: from the message to the frame that shows it.
    let mut latencies = Vec::new();
    for round in 0..12 {
        let note = 60 + (round % 12) as u8;
        let sent = Instant::now();
        send(&[0x90, note, 90]);
        let mut drawn = None;
        while sent.elapsed() < Duration::from_millis(500) {
            d.draw();
            let (when, lit, _) = look(&view, cx, |p, _| p.drawn.clone());
            if let Some(when) = when
                && when >= sent
                && lit.contains(&note)
            {
                drawn = Some(when - sent);
                break;
            }
            d.wait(1, cx).await;
        }
        if let Some(latency) = drawn {
            latencies.push(latency.as_secs_f64() * 1000.);
        }
        send(&[0x80, note, 0]);
        d.frames(60, cx).await;
    }
    let worst = latencies.iter().cloned().fold(0., f64::max);
    log::info!("piano: note to lit key {}", stats(&latencies));
    d.ok("every key lights within a frame (16.7 ms)", latencies.len() == 12 && worst < 16.7, stats(&latencies));
    d.frames(200, cx).await;

    // Held keys and the chord; the pedal holds released keys.
    send(&[0x90, 60, 90]);
    send(&[0x90, 64, 80]);
    send(&[0x90, 67, 70]);
    let chord = d.until(2000, cx, |cx| look(&view, cx, |p, cx| p.shown_for_test(cx).1 == "C")).await.is_some();
    let (_, big, small, _, _) = look(&view, cx, |p, cx| p.shown_for_test(cx));
    d.ok("the chord is named", chord && small == "C4  E4  G4", format!("{big} | {small}"));
    d.ok("a held key is lit", look(&view, cx, |p, cx| p.key_state_for_test(64, cx)) == Some("held"), "not held");
    send(&[0xb0, 64, 127]);
    send(&[0x80, 64, 0]);
    let sustained = d.until(2000, cx, |cx| look(&view, cx, |p, cx| p.key_state_for_test(64, cx)) == Some("sustained")).await.is_some();
    d.ok("a key the pedal holds shows as sustained", sustained, format!("{:?}", look(&view, cx, |p, cx| p.key_state_for_test(64, cx))));
    d.ok("the Pedal label lights", look(&view, cx, |p, cx| p.shown_for_test(cx).3), "pedal up");
    send(&[0x90, 69, 60]);
    let c6 = d.until(2000, cx, |cx| look(&view, cx, |p, cx| p.shown_for_test(cx).1 == "C6")).await.is_some();
    d.ok(
        "C E G A is C6, the pedal's key included",
        c6 && look(&view, cx, |p, cx| p.shown_for_test(cx).2) == "C4  E4  G4  A4",
        look(&view, cx, |p, cx| p.shown_for_test(cx).2),
    );
    d.frames(300, cx).await;
    d.shot("piano", None, cx).await;
    send(&[0xb0, 64, 0]);
    send(&[0x80, 60, 0]);
    send(&[0x90, 67, 0]);
    send(&[0x80, 69, 0]);
    let released = d
        .until(2000, cx, |cx| [60, 64, 67, 69].iter().all(|n| look(&view, cx, |p, cx| p.key_state_for_test(*n, cx)).is_none()))
        .await
        .is_some();
    d.ok("keys go dark when released", released, "still lit");

    // Stop with nothing played saves nothing.
    cx.update(|cx| view.update(cx, |p, cx| p.record(cx)));
    d.frames(100, cx).await;
    d.ok(
        "Record waits for the first note",
        look(&view, cx, |p, cx| p.shown_for_test(cx).4).as_deref() == Some("Play to start recording"),
        format!("{:?}", look(&view, cx, |p, cx| p.shown_for_test(cx).4)),
    );
    cx.update(|cx| view.update(cx, |p, cx| p.stop(cx)));
    d.frames(100, cx).await;
    d.ok(
        "an empty take saves nothing",
        look(&view, cx, |p, _| p.notice_for_test()).is_some_and(|(t, _)| t == "Nothing was played, so nothing was saved.")
            && !vault.join("Piano").exists(),
        format!("{:?}", look(&view, cx, |p, _| p.notice_for_test())),
    );

    // A recording starts at the first note and is saved as a note list.
    cx.update(|cx| view.update(cx, |p, cx| p.record(cx)));
    d.wait(300, cx).await;
    send(&[0x90, 60, 72]);
    d.wait(150, cx).await;
    send(&[0x90, 64, 68]);
    let counting =
        d.until(2000, cx, |cx| look(&view, cx, |p, cx| p.shown_for_test(cx).4).as_deref() == Some("0:00 · 2 notes")).await.is_some();
    d.ok("the bar shows the time and notes", counting, format!("{:?}", look(&view, cx, |p, cx| p.shown_for_test(cx).4)));
    d.shot("recording", None, cx).await;
    send(&[0xb0, 64, 127]);
    d.wait(250, cx).await;
    send(&[0x80, 60, 0]);
    send(&[0x80, 64, 0]);
    d.wait(200, cx).await;
    send(&[0xb0, 64, 0]);
    send(&[0x90, 67, 100]);
    d.frames(100, cx).await;
    cx.update(|cx| view.update(cx, |p, cx| p.stop(cx)));
    let pattern = regex::Regex::new(r"^Saved 0:0\d · 3 notes to Piano/\d{4}-\d\d-\d\d \d\d\.\d\d Recording\.md$").unwrap();
    let saved =
        d.until(3000, cx, |cx| look(&view, cx, |p, _| p.notice_for_test()).is_some_and(|(t, _)| pattern.is_match(&t))).await.is_some();
    d.ok("the take is saved, and the notice says where", saved, format!("{:?}", look(&view, cx, |p, _| p.notice_for_test())));
    let files: Vec<PathBuf> = std::fs::read_dir(vault.join("Piano")).map(|e| e.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    d.ok("one note in the Piano folder", files.len() == 1, format!("{files:?}"));
    let content = files.first().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    let front =
        regex::Regex::new(&format!(r#"^---\ndate: "\d{{4}}-\d\d-\d\d"\n[\s\S]*\ninstrument: "{DEVICE}"\n---\n# Piano · "#)).unwrap();
    d.ok("its properties, instrument and title", front.is_match(&content), &content);
    let block = content.split("```midi-notes\n").nth(1).and_then(|b| b.split("\n```").next()).unwrap_or_default().to_owned();
    let lines: Vec<&str> = block.split('\n').collect();
    d.ok(
        "the note list's header",
        lines.first().is_some_and(|l| l.starts_with("# seconds from the first note"))
            && lines.get(1) == Some(&"# start  length  note  velocity"),
        &block,
    );
    let rows: Vec<Vec<&str>> = lines.iter().skip(2).map(|l| l.split_whitespace().collect()).collect();
    let tail: Vec<Vec<&str>> = rows.iter().map(|r| r[2..].to_vec()).collect();
    d.ok(
        "one line per note and the pedal",
        tail == [vec!["C4", "72"], vec!["E4", "68"], vec!["pedal"], vec!["G4", "100"]],
        format!("{rows:?}"),
    );
    let number = |r: usize, c: usize| rows.get(r).and_then(|row| row.get(c)).and_then(|v| v.parse::<f64>().ok()).unwrap_or(-1.);
    d.ok("the first note starts at 0.000", rows.first().is_some_and(|r| r[0] == "0.000"), format!("{rows:?}"));
    d.ok("E4's start, the pedal's length", (0.12..0.5).contains(&number(1, 0)) && (0.4..1.5).contains(&number(2, 1)), format!("{rows:?}"));
    // The written list reads back to the same lines.
    let played = notes_in_note(&content);
    d.ok(
        "the note reads back, byte for byte",
        format_note_list(&played) == block
            && played.iter().filter(|p| p.is_note()).count() == 3
            && matches!(played[2], Played::Pedal { .. }),
        format!("{played:?}"),
    );
    // Open opens it.
    cx.update(|cx| view.update(cx, |p, cx| p.open_notice_for_test(cx)));
    let note_open = d
        .until(3000, cx, |cx| {
            let (_, kind, resource) = d.active(cx);
            kind == "note" && resource.is_some_and(|r| r.starts_with("Piano/") && r.ends_with(" Recording.md"))
        })
        .await
        .is_some();
    d.ok("Open shows the recording's note", note_open, format!("{:?}", d.active(cx)));
    send(&[0x80, 67, 0]);
    d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    d.frames(200, cx).await;

    // × discards a take.
    cx.update(|cx| view.update(cx, |p, cx| p.record(cx)));
    send(&[0x90, 62, 1]);
    d.frames(100, cx).await;
    cx.update(|cx| view.update(cx, |p, cx| p.discard(cx)));
    d.frames(100, cx).await;
    let count = std::fs::read_dir(vault.join("Piano")).map(|e| e.count()).unwrap_or(0);
    d.ok("× discards the take", look(&view, cx, |p, cx| p.shown_for_test(cx).4).is_none() && count == 1, format!("{count} notes"));

    // While the trail rises only the applet redraws, never the workspace.
    send(&[0x80, 62, 0]);
    d.frames(100, cx).await;
    send(&[0x90, 65, 90]);
    d.frames(150, cx).await;
    send(&[0x80, 65, 0]);
    crate::host::perf::RENDERS.lock().unwrap().clear();
    crate::host::perf::ENABLED.store(true, std::sync::atomic::Ordering::Relaxed);
    let before = look(&view, cx, |p, _| p.renders);
    d.frames(1000, cx).await;
    crate::host::perf::ENABLED.store(false, std::sync::atomic::Ordering::Relaxed);
    let pane_renders = look(&view, cx, |p, _| p.renders) - before;
    let workspace: Vec<f64> = crate::host::perf::RENDERS.lock().unwrap().iter().map(|(_, d)| d.as_secs_f64() * 1000.).collect();
    log::info!(
        "piano: while the trail rises, a second: {pane_renders} pane renders; the workspace's (gpui redraws a view's ancestors) {}",
        stats(&workspace)
    );
    let worst = workspace.iter().cloned().fold(0., f64::max);
    d.ok(
        "the rising trail animates every frame, cheaply",
        pane_renders > 10 && worst < 2.,
        format!("{pane_renders} pane renders, workspace {}", stats(&workspace)),
    );
    // Once every bar has risen out of view the trail lets them go and stops.
    let settled = d.until(20_000, cx, |cx| cx.update(|cx| crate::piano::Piano::get(cx).read(cx).with(|s| s.strokes.is_empty()))).await;
    let strokes = cx.update(|cx| {
        crate::piano::Piano::get(cx).read(cx).with(|s| {
            s.strokes
                .iter()
                .map(|k| (k.note, (crate::piano::now_ms() - k.start) as i64, k.end.map(|e| (crate::piano::now_ms() - e) as i64)))
                .collect::<Vec<_>>()
        })
    });
    d.ok("the trail lets risen strokes go", settled.is_some(), format!("{strokes:?}"));
    d.frames(300, cx).await;
    let before = look(&view, cx, |p, _| p.renders);
    d.frames(1000, cx).await;
    let after = look(&view, cx, |p, _| p.renders);
    d.ok("an idle Piano pane doesn't redraw", after == before, format!("{} renders in a second", after - before));

    // Unplugging lets go of held keys.
    send(&[0x90, 72, 80]);
    d.until(2000, cx, |cx| look(&view, cx, |p, cx| p.key_state_for_test(72, cx)).is_some()).await;
    drop(keyboard);
    let gone = d
        .until(5000, cx, |cx| cx.update(|cx| crate::piano::Piano::get(cx).read(cx).with(|s| !s.devices.iter().any(|n| n == DEVICE))))
        .await
        .is_some();
    d.ok("an unplugged keyboard is let go", gone, "still listed");
    let devices = cx.update(|cx| crate::piano::Piano::get(cx).read(cx).with(|s| s.devices.len()));
    if devices == 0 {
        d.ok("its keys go dark", look(&view, cx, |p, cx| p.key_state_for_test(72, cx)).is_none(), "still lit");
    }
    d.summary();
}
