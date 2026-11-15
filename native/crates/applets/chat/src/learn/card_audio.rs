//! Card audio on the review screen, the first look and the Cards tab
//! (docs/learn-language-courses.md, "Card audio"; the model is
//! `learn::audio`).
//!
//! - **Players:** each clip a side shows (its `audio` field, then audio
//!   embedded in its other fields) is a play button after the side's text,
//!   named by the clip's file.
//! - **Playback** goes through the platform's player, as notes' audio
//!   embeds do (`editor::platform::Player`: AVFoundation on macOS), which
//!   decodes off the UI thread. The clip is found (`learn::audio::resolve`,
//!   the vault index's catalog for a bare name) and read for its length
//!   (`probe_media`) on the background executor; only the player is made
//!   on the UI thread. One clip plays at a time; another card stops it.
//! - **Autoplay** (`autoplay_audio` in Learn's settings, on by default):
//!   the first look's clip when it shows, a front's (a listening review),
//!   and the back's once the answer shows (`learn::audio::autoplay`). A
//!   pack's kind that draws its own front (pitch-listen) has its front's
//!   clips neither drawn nor played.
//! - **R** plays the clip again (Anki's replay key): the back's once the
//!   answer shows, else the front's or the first look's. It is free on the
//!   review screen (Space, Return, 1–4 and a kind's digits are taken), and
//!   an answer box keeps its own keys.
//! - **The app's audio model** (`app_core::audio`): the clip is a source of
//!   the pane's, at the master's and the pane's volume, in the Audio panel.
//!   Verification runs (`NOTOLIBRA_CAPTURE`) play it muted.

use super::pane::LearnPane;
use gpui_kit::*;
use learn::audio::Shown;
use learn::deck::ReviewKind;
use std::path::Path;
use std::time::Duration;
use ui::StyledExt as _;

/// What the pane's card audio holds.
#[derive(Default)]
pub struct CardAudio {
    /// What autoplay last saw: the atom shown and what of it.
    seen: Option<(String, Shown)>,
    /// The clip playing, or the last one asked for.
    current: Option<Clip>,
    /// Bumped by each play and stop, so a clip found late doesn't play over a newer one.
    generation: u64,
    /// Every play asked for, in order (the hidden check reads it).
    pub played: Vec<Played>,
    /// Where each player button was drawn, by `<deck>#<clip>` (the check clicks them).
    pub targets: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, Bounds<Pixels>>>>,
}

struct Clip {
    /// `<deck>#<clip>`.
    key: String,
    state: State,
    player: Option<crate::editor::platform::Player>,
}

#[derive(Clone, Debug, PartialEq)]
enum State {
    Finding,
    Playing,
    Done,
    Failed(String),
}

/// One play asked for: the clip, how (`autoplay`, `button`, `key`), the
/// vault path it was found at, its length, and why it didn't play.
#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    pub clip: String,
    pub how: &'static str,
    pub file: Option<String>,
    pub seconds: Option<f64>,
    pub error: Option<String>,
}

fn key_of(deck: &str, clip: &str) -> String {
    format!("{deck}#{clip}")
}

/// Vault paths of files called `name`: the vault index's catalog, else
/// (before its first scan) a walk of the deck's lesson folder.
pub fn files_named(vault: &Path, deck: &str, name: &str) -> Vec<String> {
    let index = crate::index::of(vault);
    if index.ready() {
        return index.catalog().named(name).to_vec();
    }
    let lesson: String = deck.split('/').take(2).collect::<Vec<_>>().join("/");
    vault_index::catalog::walk(vault, &lesson).into_iter().filter(|e| !e.folder && e.name() == name).map(|e| e.path).collect()
}

/// The clip's vault path, found off the UI thread.
pub fn find_clip(vault: &Path, deck: &str, clip: &str) -> Result<String, String> {
    let is_file = |path: &str| vault.join(path).is_file();
    learn::audio::resolve(deck, clip, is_file, |name| files_named(vault, deck, name))
}

/// What the review screen shows now, for audio: the atom, its deck, what
/// of it shows, the clips of its first look, front and back, and whether
/// a pack's kind draws the front.
struct Now {
    atom: String,
    deck: String,
    shown: Shown,
    look: Vec<String>,
    front: Vec<String>,
    back: Vec<String>,
    kind_front: bool,
}

impl LearnPane {
    fn audio_now(&self) -> Option<Now> {
        let session = self.session.as_ref()?;
        let (li, ai) = self.current()?;
        let data = &self.library.lessons[li];
        let atom = &data.atoms[ai];
        let cref = atom.card.as_ref()?;
        let looking = data.needs_first_look(ai);
        let look = if looking {
            data.decks.iter().find(|d| d.path == cref.deck).and_then(|d| d.card(&cref.id)).map(learn::audio::card_clips).unwrap_or_default()
        } else {
            Vec::new()
        };
        let shown = if looking {
            Shown::Look
        } else if session.revealed {
            Shown::Back
        } else {
            Shown::Front
        };
        // A pack's kind drawing the front (not one shown as a flip card).
        let kind_front =
            matches!(cref.kind, ReviewKind::Other(_)) && session.kind.as_ref().is_some_and(|k| k.atom == atom.path && k.view.is_some());
        Some(Now {
            atom: atom.path.clone(),
            deck: cref.deck.clone(),
            shown,
            look,
            front: learn::audio::side_clips(&cref.front),
            back: learn::audio::side_clips(&cref.back),
            kind_front,
        })
    }

    /// Called as the review screen draws: a new card stops the clip; what
    /// newly shows plays its clip when autoplay is on.
    pub(super) fn ensure_card_audio(&mut self, cx: &mut Context<Self>) {
        let Some(now) = self.audio_now() else {
            if self.card_audio.seen.take().is_some() {
                self.stop_clip();
            }
            return;
        };
        let seen = Some((now.atom.clone(), now.shown));
        if self.card_audio.seen == seen {
            return;
        }
        let same_card = self.card_audio.seen.as_ref().is_some_and(|(a, _)| *a == now.atom);
        self.card_audio.seen = seen;
        if !same_card {
            self.stop_clip();
        }
        let on = self.library.settings.autoplay_audio.value;
        if let Some(clip) = learn::audio::autoplay(on, now.shown, &now.look, &now.front, &now.back, now.kind_front) {
            self.play_clip(&now.deck, &clip, "autoplay", cx);
        }
    }

    /// R: plays again the clip of what shows. False when nothing has one.
    pub(super) fn replay_clip(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(now) = self.audio_now() else { return false };
        match learn::audio::replay(now.shown, &now.look, &now.front, &now.back, now.kind_front) {
            Some(clip) => {
                self.play_clip(&now.deck, &clip, "key", cx);
                true
            }
            None => false,
        }
    }

    /// The clip R plays now, if any (its button shows the key).
    fn replay_target(&self) -> Option<String> {
        let now = self.audio_now()?;
        learn::audio::replay(now.shown, &now.look, &now.front, &now.back, now.kind_front)
    }

    /// The review ends: its clip stops, and the next review starts afresh.
    pub(super) fn end_card_audio(&mut self) {
        self.stop_clip();
        self.card_audio.seen = None;
    }

    pub(super) fn stop_clip(&mut self) {
        self.card_audio.generation += 1;
        if let Some(clip) = self.card_audio.current.take()
            && let Some(player) = &clip.player
        {
            player.pause();
        }
    }

    /// Plays `clip` of the deck at `deck` (a vault path), in place of any.
    pub fn play_clip(&mut self, deck: &str, clip: &str, how: &'static str, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else { return };
        self.stop_clip();
        let generation = self.card_audio.generation;
        let key = key_of(deck, clip);
        self.card_audio.current = Some(Clip { key: key.clone(), state: State::Finding, player: None });
        let (deck, clip) = (deck.to_owned(), clip.to_owned());
        let found = cx.background_executor().spawn(async move {
            let path = find_clip(&vault, &deck, &clip)?;
            let url = format!("file://{}", vault.join(&path).display());
            let probe = crate::editor::platform::probe_media(&url, false)?;
            Ok::<_, String>((path, url, probe.duration, clip))
        });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| this.clip_found(generation, &key, how, found, cx));
        })
        .detach();
        cx.notify();
    }

    fn clip_found(
        &mut self,
        generation: u64,
        key: &str,
        how: &'static str,
        found: Result<(String, String, f64, String), String>,
        cx: &mut Context<Self>,
    ) {
        let clip_name = key.rsplit_once('#').map_or(key, |(_, c)| c).to_owned();
        let current = self.card_audio.generation == generation && self.card_audio.current.as_ref().is_some_and(|c| c.key == key);
        let (path, url, seconds) = match found {
            Ok((path, url, seconds, _)) => (path, url, seconds),
            Err(error) => {
                ::log::warn!("learn: card audio {clip_name}: {error}");
                self.card_audio.played.push(Played { clip: clip_name, how, file: None, seconds: None, error: Some(error.clone()) });
                if current && let Some(clip) = &mut self.card_audio.current {
                    clip.state = State::Failed(error);
                }
                cx.notify();
                return;
            }
        };
        self.card_audio.played.push(Played { clip: clip_name, how, file: Some(path), seconds: Some(seconds), error: None });
        if !current {
            return;
        }
        app_core::audio::register(cx, Self::audio_sources, Self::control_audio, Self::apply_audio);
        let Some(player) = crate::editor::platform::Player::new(&url, false) else {
            if let Some(clip) = &mut self.card_audio.current {
                clip.state = State::Failed("Audio playback isn't available on this platform yet.".into());
            }
            cx.notify();
            return;
        };
        // Verification runs never make a sound.
        if std::env::var_os("NOTOLIBRA_CAPTURE").is_some() {
            player.set_muted(true);
        }
        player.play();
        if let Some(clip) = &mut self.card_audio.current {
            clip.player = Some(player);
            clip.state = State::Playing;
        }
        app_core::audio::reapply(cx.entity_id(), cx);
        // Shown as playing for its length.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs_f64(seconds.clamp(0.2, 600.) + 0.1)).await;
            let _ = this.update(cx, |this, cx| {
                if this.card_audio.generation == generation
                    && let Some(clip) = &mut this.card_audio.current
                    && clip.state == State::Playing
                {
                    clip.state = State::Done;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The card's clip players, one a clip, for the deck at `deck`.
    pub(super) fn clip_players(&self, deck: &str, clips: &[String], c: ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        if clips.is_empty() {
            return None;
        }
        let replay = self.replay_target();
        let mut row = div().flex().flex_wrap().items_center().gap_2();
        let mut errors = Vec::new();
        for clip in clips {
            let key = key_of(deck, clip);
            let state = self.card_audio.current.as_ref().filter(|c| c.key == key).map(|c| c.state.clone());
            if let Some(State::Failed(error)) = &state {
                errors.push(error.clone());
            }
            let name = clip.rsplit('/').next().unwrap_or(clip);
            let name = name.rsplit_once('.').map_or(name, |(n, _)| n).to_owned();
            let id = SharedString::from(format!("learn-card-audio:{key}"));
            let (deck_owned, clip_owned) = (deck.to_owned(), clip.clone());
            let mut button = ui::Button::new(ElementId::Name(id))
                .icon(if state == Some(State::Playing) { "volume-2" } else { "play" })
                .label(name)
                .outline()
                .small()
                .loading(state == Some(State::Finding))
                .tooltip("Play the card's audio")
                .on_click(cx.listener(move |this, _, _, cx| this.play_clip(&deck_owned, &clip_owned, "button", cx)));
            if replay.as_deref() == Some(clip.as_str()) {
                button = button.shortcut("R");
            }
            row = row.child(div().relative().child(button).child(super::cards_view::probe(&self.card_audio.targets, key)));
        }
        let mut column = div().flex().flex_col().gap_1().child(row);
        for error in errors {
            column = column.child(div().text_style(ui::Type::Small).text_color(c.danger).child(error));
        }
        Some(column.into_any_element())
    }

    /// The card's clip, as the Audio panel lists it.
    fn audio_sources(&self, _: &App) -> Vec<app_core::audio::Source> {
        let Some(clip) = &self.card_audio.current else { return Vec::new() };
        let Some(player) = &clip.player else { return Vec::new() };
        if !player.playing() && player.time() <= 0. {
            return Vec::new();
        }
        let name = clip.key.rsplit_once('#').map_or(clip.key.as_str(), |(_, c)| c);
        let name = name.rsplit('/').next().unwrap_or(name);
        let mut source = app_core::audio::Source::new(clip.key.clone(), app_core::audio::Kind::Embed, name, "A card in Learn");
        source.playing = player.playing();
        source.muted = player.muted();
        vec![source]
    }

    fn control_audio(&mut self, key: &str, control: app_core::audio::Control, cx: &mut Context<Self>) {
        let Some(player) = self.card_audio.current.as_ref().filter(|c| c.key == key).and_then(|c| c.player.as_ref()) else { return };
        match control {
            app_core::audio::Control::Play => player.play(),
            app_core::audio::Control::Pause => player.pause(),
            app_core::audio::Control::Mute(on) => player.set_muted(on),
        }
        cx.notify();
    }

    fn apply_audio(&mut self, mix: &app_core::audio::Mix, cx: &mut Context<Self>) {
        if let Some(clip) = &self.card_audio.current
            && let Some(player) = &clip.player
        {
            player.set_output(mix.output(&clip.key));
        }
        cx.notify();
    }

    /// For the hidden check: every play asked for, and the clip now (its
    /// key, state, and whether its player plays).
    pub fn card_audio_for_test(&self) -> (Vec<Played>, Option<(String, String, bool)>) {
        let now = self
            .card_audio
            .current
            .as_ref()
            .map(|c| (c.key.clone(), format!("{:?}", c.state), c.player.as_ref().is_some_and(|p| p.playing() || p.time() > 0.)));
        (self.card_audio.played.clone(), now)
    }

    /// For the hidden check: where a clip's button was drawn.
    pub fn clip_button_for_test(&self, deck: &str, clip: &str) -> Option<Bounds<Pixels>> {
        self.card_audio.targets.borrow().get(&key_of(deck, clip)).copied()
    }
}
