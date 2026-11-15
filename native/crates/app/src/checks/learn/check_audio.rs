//! The hidden check of card audio (docs/learn-language-courses.md, "Card
//! audio"; `learn::audio`, `learn/card_audio.rs`), in the Learn check after
//! the Japanese pack's section, or alone with `NOTOLIBRA_LEARN_TEST=1
//! NOTOLIBRA_LEARN_ONLY=audio`.
//!
//! A lesson of its own (`Learning/Audio check`) with a deck whose word has
//! an `audio` field (a lesson-relative path) and a clip embedded in its
//! examples (a bare file name): TOBIRA's real 私.mp3 when Macklin's vault
//! has it, else a generated WAV; a second word with no clip. Its content
//! item marked done, then: the first look draws both players and plays
//! the field's clip by itself, R plays it again, a real click on the
//! embed's button plays that one; recognition's front plays nothing, Space
//! shows the answer and the back's clip plays; a listening review
//! (`front: [audio]`) plays on its front and isn't made for the word
//! without a clip; with `autoplay_audio` off in Learn's settings the
//! answer shows silently, and R still plays. Players are muted
//! (`NOTOLIBRA_CAPTURE`). Pictures: `audio-first-look`, `audio-back`.

use crate::checks::code::check::Driver;
use crate::learn::LearnPane;
use gpui_kit::*;
use std::path::Path;

const TITLE: &str = "Audio check";
/// `NOTOLIBRA_AUDIO_CHECK_CLIP`: a real mp3 to use as the word's clip (decoded
/// by the platform), else a generated tone.
const REAL_CLIP_VAR: &str = "NOTOLIBRA_AUDIO_CHECK_CLIP";

/// `NOTOLIBRA_LEARN_ONLY=audio`: only this check runs.
pub fn only() -> bool {
    std::env::var("NOTOLIBRA_LEARN_ONLY").is_ok_and(|v| v == "audio")
}

fn look<R>(view: &Entity<LearnPane>, cx: &mut AsyncApp, f: impl FnOnce(&LearnPane, &App) -> R) -> R {
    cx.update(|cx| f(view.read(cx), cx))
}

fn with<R>(
    d: &Driver,
    view: &Entity<LearnPane>,
    cx: &mut AsyncApp,
    f: impl FnOnce(&mut LearnPane, &mut Window, &mut Context<LearnPane>) -> R,
) -> Option<R> {
    let view = view.clone();
    d.with_window(cx, |window, cx| view.update(cx, |pane, cx| f(pane, window, cx)))
}

fn put(vault: &Path, path: &str, bytes: &[u8]) {
    let full = vault.join(path);
    if let Some(parent) = full.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(full, bytes);
}

/// A tone as a 16-bit mono WAV: `seconds` long at `hz`.
fn tone(seconds: f32, hz: f32) -> Vec<u8> {
    let rate = 24_000u32;
    let n = (seconds * rate as f32) as u32;
    let mut out = Vec::with_capacity(44 + n as usize * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + n * 2).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(n * 2).to_le_bytes());
    for i in 0..n {
        let v = (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * 0.3 * i16::MAX as f32;
        out.extend_from_slice(&(v as i16).to_le_bytes());
    }
    out
}

type Played = crate::learn::card_audio::Played;

fn played(view: &Entity<LearnPane>, cx: &mut AsyncApp) -> Vec<Played> {
    look(view, cx, |p, _| p.card_audio_for_test().0)
}

/// Waits for a play beyond the first `skip`, and returns those after it.
async fn plays_after(d: &Driver, view: &Entity<LearnPane>, skip: usize, cx: &mut AsyncApp) -> Vec<Played> {
    d.until(6000, cx, |cx| played(view, cx).len() > skip).await;
    d.frames(60, cx).await;
    played(view, cx).into_iter().skip(skip).collect()
}

fn ok_play(p: &Played, clip: &str, how: &str) -> bool {
    p.clip == clip && p.how == how && p.error.is_none() && p.file.is_some() && p.seconds.is_some_and(|s| s > 0.2)
}

pub async fn run(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, cx: &mut AsyncApp) {
    let folder = format!("Learning/{TITLE}");
    let lesson_path = format!("{folder}/{TITLE}.md");
    let today = chrono::Local::now().date_naive();
    put(
        vault,
        &lesson_path,
        learn::lesson::new_note(TITLE, "Hear and say a few words", learn::lesson::Pace { minutes: Some(20), finish_by: None }, None, today)
            .as_bytes(),
    );
    let skill_path = format!("{folder}/Atoms/Skills/Read the audio check book.md");
    put(vault, &skill_path, format!("---\ntype: skill-atom\nlesson: \"[[{TITLE}]]\"\nbloom: remember\ncontent:\n  - kind: reading\n    source: \"[[Audio check book.pdf]]\"\n    range: \"pp. 1–20\"\n---\n# Read the audio check book\n\nIts first words.\n").as_bytes());
    // The word's clip: a real mp3 when one is given, else a tone; the example's, a tone found by its name.
    let real = std::env::var_os(REAL_CLIP_VAR).and_then(|path| std::fs::read(path).ok());
    let clip_name = if real.is_some() { "私.mp3" } else { "私.wav" };
    put(vault, &format!("{folder}/Audio/Words/{clip_name}"), &real.clone().unwrap_or_else(|| tone(0.8, 440.)));
    put(vault, &format!("{folder}/Audio/Examples/audio check example.wav"), &tone(0.6, 660.));
    let field_clip = format!("Audio/Words/{clip_name}");
    let deck_path = format!("{folder}/Atoms/Decks/Audio words.md");
    let deck = format!(
        "---\ntype: memory-deck\nlesson: \"[[{TITLE}]]\"\ntaught_in: \"[[Audio check book.pdf#page=3]]\"\nfields: [reading, meaning]\nreviews:\n  - name: recognition\n    front: [word]\n    back: [reading, meaning, audio]\n  - name: listening\n    front: [audio]\n    back: [word, meaning]\n---\n\n## 私\nid: watashi\nreading: わたし\nmeaning: I; me\naudio: \"[[{field_clip}]]\"\n\n### Examples\n\n- **私**は学生です。\n\n![[audio check example.wav]]\n\n## 本\nid: hon\nreading: ほん\nmeaning: book\n"
    );
    put(vault, &deck_path, deck.as_bytes());
    let scans = look(view, cx, |p, _| p.scans);
    crate::index::of(vault).touched([
        lesson_path.clone(),
        skill_path.clone(),
        deck_path.clone(),
        format!("{folder}/Audio/Words/{clip_name}"),
        format!("{folder}/Audio/Examples/audio check example.wav"),
    ]);
    d.until(8000, cx, |cx| look(view, cx, |p, _| p.scans > scans)).await;
    d.frames(120, cx).await;
    let atoms: Vec<String> = look(view, cx, |p, _| {
        p.library_for_test()
            .lessons
            .iter()
            .find(|l| l.lesson.title == TITLE)
            .map(|l| l.atoms.iter().map(|a| a.title.clone()).collect())
            .unwrap_or_default()
    });
    d.ok(
        "a deck lists `audio` on a review's side: recognition and listening for the word with a clip, no listening review for the word without one",
        atoms.iter().any(|a| a == "私 · listening") && atoms.iter().any(|a| a == "本") && !atoms.iter().any(|a| a == "本 · listening"),
        format!("{atoms:?}"),
    );

    // Taught (Mark done reaches page 3), then its first look: both players, the field's clip playing by itself.
    with(d, view, cx, |p, window, cx| p.open_skill(&skill_path, window, cx));
    d.frames(150, cx).await;
    with(d, view, cx, |p, _, cx| p.mark_content_done(0, cx));
    d.frames(60, cx).await;
    let atom = |name: &str| format!("{deck_path}#{name}");
    let skip = played(view, cx).len();
    with(d, view, cx, |p, window, cx| p.practise(&atom("私"), window, cx));
    let first = plays_after(d, view, skip, cx).await;
    let looking = look(view, cx, |p, _| p.first_look_for_test());
    let buttons = look(view, cx, |p, _| {
        (p.clip_button_for_test(&deck_path, &field_clip), p.clip_button_for_test(&deck_path, "audio check example.wav"))
    });
    let now = look(view, cx, |p, _| p.card_audio_for_test().1);
    d.ok(
        "a card's first look draws a player for its `audio` field and one for the clip embedded in its examples, and plays the field's clip by itself (found from the lesson's folder, decoded off the UI thread)",
        looking && buttons.0.is_some() && buttons.1.is_some() && first.first().is_some_and(|p| ok_play(p, &field_clip, "autoplay") && p.file.as_deref() == Some(&format!("{folder}/{field_clip}"))) && now.as_ref().is_some_and(|(_, state, playing)| state == "Playing" && *playing),
        format!("first look {looking}, buttons {buttons:?}, played {first:?}, now {now:?}, real mp3 {}", real.is_some()),
    );
    d.shot("audio-first-look", None, cx).await;
    // R plays it again.
    let skip = played(view, cx).len();
    d.key(15, "r", 0);
    let again = plays_after(d, view, skip, cx).await;
    d.ok("R plays the first look's clip again", again.first().is_some_and(|p| ok_play(p, &field_clip, "key")), format!("{again:?}"));
    // A real click on the embed's player: found by its name anywhere in the vault.
    let skip = played(view, cx).len();
    if let Some(b) = buttons.1 {
        crate::checks::learn::explainer::checks::click_at(
            d,
            point(b.origin.x + b.size.width / 2., b.origin.y + b.size.height / 2.),
            1,
            false,
            cx,
        )
        .await;
    }
    let clicked = plays_after(d, view, skip, cx).await;
    d.ok(
        "a click on the embedded clip's player plays it (a bare file name, found in the lesson's Audio folder)",
        clicked.first().is_some_and(|p| {
            ok_play(p, "audio check example.wav", "button")
                && p.file.as_deref() == Some(&format!("{folder}/Audio/Examples/audio check example.wav"))
        }),
        format!("{clicked:?}"),
    );
    d.key(49, " ", 0);
    d.frames(120, cx).await;
    with(d, view, cx, |p, _, cx| p.end_session(cx));
    d.frames(40, cx).await;

    // Recognition: nothing on the front; Space shows the answer and the back's clip plays.
    let skip = played(view, cx).len();
    with(d, view, cx, |p, window, cx| p.practise(&atom("私"), window, cx));
    d.frames(400, cx).await;
    let front = played(view, cx).into_iter().skip(skip).collect::<Vec<_>>();
    let front_button = look(view, cx, |p, _| p.first_look_for_test());
    d.ok(
        "recognition's front, with no audio on it, plays nothing",
        front.is_empty() && !front_button,
        format!("{front:?}, first look {front_button}"),
    );
    d.key(49, " ", 0);
    let back = plays_after(d, view, skip, cx).await;
    d.ok(
        "Space shows the answer and the back's clip plays by itself",
        back.first().is_some_and(|p| ok_play(p, &field_clip, "autoplay")),
        format!("{back:?}"),
    );
    d.shot("audio-back", None, cx).await;
    d.key(20, "3", 0);
    d.frames(120, cx).await;
    with(d, view, cx, |p, _, cx| p.end_session(cx));
    d.frames(40, cx).await;

    // A listening review: the clip is its front, and plays when it shows.
    let skip = played(view, cx).len();
    with(d, view, cx, |p, window, cx| p.practise(&atom("私 · listening"), window, cx));
    let listening = plays_after(d, view, skip, cx).await;
    d.ok(
        "a listening review (`front: [audio]`) plays its clip when its front shows",
        listening.first().is_some_and(|p| ok_play(p, &field_clip, "autoplay")),
        format!("{listening:?}"),
    );
    let skip = played(view, cx).len();
    d.key(49, " ", 0);
    d.frames(400, cx).await;
    let after = played(view, cx).into_iter().skip(skip).collect::<Vec<_>>();
    d.ok("showing its answer doesn't play the same clip again", after.is_empty(), format!("{after:?}"));
    with(d, view, cx, |p, _, cx| p.end_session(cx));
    d.frames(40, cx).await;

    // Autoplay off (Learn's settings): the answer shows silently; R still plays.
    with(d, view, cx, |p, _, cx| {
        p.apply_settings(crate::learn::settings_view::Scope::Learn, vec![learn::settings::Change::AutoplayAudio(Some(false))], cx)
    });
    d.frames(120, cx).await;
    let setting = look(view, cx, |p, _| p.library_for_test().settings.autoplay_audio);
    let written = std::fs::read_to_string(vault.join(learn::settings::path())).unwrap_or_default();
    let skip = played(view, cx).len();
    with(d, view, cx, |p, window, cx| p.practise(&atom("私"), window, cx));
    d.frames(200, cx).await;
    d.key(49, " ", 0);
    d.frames(400, cx).await;
    let silent = played(view, cx).into_iter().skip(skip).collect::<Vec<_>>();
    d.key(15, "r", 0);
    let replayed = plays_after(d, view, skip, cx).await;
    d.ok(
        "with autoplay_audio off (set by you in Learning/Settings.md), the answer shows without its clip, and R plays it",
        !setting.value
            && setting.set_by == learn::settings::SetBy::You
            && written.contains("autoplay_audio: false")
            && silent.is_empty()
            && replayed.first().is_some_and(|p| ok_play(p, &field_clip, "key")),
        format!("{setting:?}, silent {silent:?}, replayed {replayed:?}"),
    );
    with(d, view, cx, |p, _, cx| p.end_session(cx));
    with(d, view, cx, |p, _, cx| {
        p.apply_settings(crate::learn::settings_view::Scope::Learn, vec![learn::settings::Change::AutoplayAudio(None)], cx)
    });
    d.frames(120, cx).await;
    let reset = look(view, cx, |p, _| p.library_for_test().settings.autoplay_audio);
    d.ok("Reset puts autoplay back on, the default", reset.value && reset.set_by == learn::settings::SetBy::Default, format!("{reset:?}"));
    // Leaving the review stops the clip.
    let now = look(view, cx, |p, _| p.card_audio_for_test().1);
    d.ok("leaving the review stops its clip", now.is_none(), format!("{now:?}"));
}
