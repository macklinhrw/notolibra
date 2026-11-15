//! Read aloud: the book from a passage on (the selection, a highlight, or
//! the page), spoken on the device by the app's one voice (`tts::Speaker`,
//! Paradee v2g), section after section. The sentence being read is drawn
//! under the text and the reader turns to it when it starts on another page
//! (`Command::Speaking`).
//!
//! The book's thread splits a section into sentences with their CFIs
//! (`epub_engine::speech`); this pane numbers them, hands them to the
//! speaker and asks for the next section while the last few are spoken.

use super::EpubPane;
use epub_engine::Command;
use epub_engine::speech::Spoken;
use futures::StreamExt as _;
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::sync::atomic::{AtomicU32, Ordering};
use tts::{Sentence, Speaker, SpeakerEvent};

/// Speeds the player steps through.
pub const SPEEDS: [f32; 6] = [0.8, 1.0, 1.2, 1.4, 1.7, 2.0];
/// The speed, for every reader this session (f32 bits).
static SPEED: AtomicU32 = AtomicU32::new(0x3f80_0000);
/// Ask for the next section when this few sentences remain.
const PREFETCH: usize = 6;

pub fn speed() -> f32 {
    f32::from_bits(SPEED.load(Ordering::Relaxed))
}

pub struct Reading {
    request: u64,
    /// Each sentence's id and CFI, in reading order.
    sentences: Vec<(u64, String)>,
    next_id: u64,
    /// The section after those given (None at the book's end).
    next_section: Option<usize>,
    /// A section asked for and not yet answered.
    fetching: Option<usize>,
    /// The speaker has the first sentences.
    playing: bool,
    /// The speaker said everything it had while the next section was on
    /// its way.
    drained: bool,
    /// The sentence being read.
    pub current: Option<String>,
    /// The voice is loading (its first use this session).
    pub loading: bool,
    pub paused: bool,
    _events: Option<Task<()>>,
}

impl EpubPane {
    pub fn reading(&self) -> Option<&Reading> {
        self.reading.as_ref()
    }

    /// Reads aloud from `from` (a CFI: the selection's or a highlight's),
    /// else from the page shown.
    pub fn read_aloud(&mut self, from: Option<String>, cx: &mut Context<Self>) {
        let Some(worker) = &self.worker else { return };
        crate::audio::register(cx, Self::audio_sources, Self::control_audio, Self::apply_audio);
        // At its pane's and the master's volume.
        crate::audio::reapply(cx.entity_id(), cx);
        self.speech_requests += 1;
        let request = self.speech_requests;
        worker.send(Command::Speech { request, from, section: None });
        if self.selection.take().is_some() {
            worker.send(Command::ClearSelection);
        }
        self.editing = None;
        self.reading = Some(Reading {
            request,
            sentences: Vec::new(),
            next_id: 1,
            next_section: None,
            fetching: Some(usize::MAX),
            playing: false,
            drained: false,
            current: None,
            loading: false,
            paused: false,
            _events: None,
        });
        cx.notify();
    }

    /// The book's thread's sentences for a section.
    pub(super) fn speech_arrived(
        &mut self,
        request: u64,
        section: usize,
        sentences: Vec<Spoken>,
        next: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(reading) = self.reading.as_mut().filter(|r| r.request == request) else { return };
        if reading.fetching.is_some_and(|asked| asked != usize::MAX && asked != section) {
            return;
        }
        reading.fetching = None;
        reading.next_section = next;
        let batch: Vec<Sentence> = sentences
            .into_iter()
            .map(|spoken| {
                let id = reading.next_id;
                reading.next_id += 1;
                reading.sentences.push((id, spoken.cfi));
                Sentence { id, text: spoken.text }
            })
            .collect();
        if batch.is_empty() {
            // A section without text (a cover, a picture): the next one.
            match next {
                Some(next) => self.fetch_speech(next),
                None if !reading.playing || reading.drained => {
                    self.end_reading(cx);
                    self.notify_notice("Nothing more to read aloud", cx);
                }
                None => {}
            }
            return;
        }
        reading.drained = false;
        if reading.playing {
            Speaker::shared().append(batch);
            return;
        }
        reading.playing = true;
        let (sender, mut receiver) = futures::channel::mpsc::unbounded::<SpeakerEvent>();
        reading._events = Some(cx.spawn(async move |this, cx| {
            while let Some(event) = receiver.next().await {
                if this.update(cx, |this, cx| this.speaker_event(request, event, cx)).is_err() {
                    break;
                }
            }
        }));
        let speaker = Speaker::shared();
        speaker.set_speed(speed());
        speaker.play(batch, move |event| {
            let _ = sender.unbounded_send(event);
        });
        cx.notify();
    }

    fn fetch_speech(&mut self, section: usize) {
        let (Some(worker), Some(reading)) = (&self.worker, self.reading.as_mut()) else { return };
        reading.fetching = Some(section);
        worker.send(Command::Speech { request: reading.request, from: None, section: Some(section) });
    }

    fn speaker_event(&mut self, request: u64, event: SpeakerEvent, cx: &mut Context<Self>) {
        let Some(reading) = self.reading.as_mut().filter(|r| r.request == request) else { return };
        match event {
            SpeakerEvent::Loading => reading.loading = true,
            SpeakerEvent::Started(id) => {
                reading.loading = false;
                let Some(index) = reading.sentences.iter().position(|(i, _)| *i == id) else { return };
                let cfi = reading.sentences[index].1.clone();
                reading.current = Some(cfi.clone());
                let remaining = reading.sentences.len() - index - 1;
                let next = reading.next_section.filter(|_| remaining < PREFETCH && reading.fetching.is_none());
                if let Some(worker) = &self.worker {
                    worker.send(Command::Speaking(Some(cfi)));
                }
                if let Some(next) = next {
                    reading.next_section = None;
                    self.fetch_speech(next);
                }
            }
            SpeakerEvent::Finished => {
                if reading.fetching.is_some() {
                    reading.drained = true;
                } else if let Some(next) = reading.next_section.take() {
                    reading.drained = true;
                    self.fetch_speech(next);
                } else {
                    self.end_reading(cx);
                }
            }
            SpeakerEvent::Stopped => self.end_reading(cx),
            SpeakerEvent::Failed(message) => {
                self.end_reading(cx);
                self.notify_notice_for(message, std::time::Duration::from_secs(6), cx);
            }
        }
        cx.notify();
    }

    /// The book, while it is read aloud (the ribbon's Audio panel).
    fn audio_sources(&self, _: &App) -> Vec<crate::audio::Source> {
        let Some(reading) = &self.reading else { return Vec::new() };
        let mut source = crate::audio::Source::new("read-aloud", crate::audio::Kind::ReadAloud, self.title().to_string(), "Read aloud");
        source.playing = !reading.paused;
        source.muted = Speaker::shared().muted();
        vec![source]
    }

    fn control_audio(&mut self, _: &str, control: crate::audio::Control, cx: &mut Context<Self>) {
        let paused = self.reading.as_ref().map(|r| r.paused);
        match (control, paused) {
            (crate::audio::Control::Play, Some(true)) | (crate::audio::Control::Pause, Some(false)) => self.toggle_reading_pause(cx),
            (crate::audio::Control::Mute(on), Some(_)) => Speaker::shared().set_muted(on),
            _ => {}
        }
    }

    /// The volume and mutes the audio model works out (`crate::audio`),
    /// for the app's one voice while this book reads.
    fn apply_audio(&mut self, mix: &crate::audio::Mix, _: &mut Context<Self>) {
        if self.reading.is_some() {
            let out = mix.output("read-aloud");
            Speaker::shared().set_output(out.gain, out.muted);
        }
    }

    pub fn toggle_reading_pause(&mut self, cx: &mut Context<Self>) {
        let Some(reading) = self.reading.as_mut() else { return };
        reading.paused = !reading.paused;
        Speaker::shared().set_paused(reading.paused);
        cx.notify();
    }

    /// The next speed (wrapping), from the next sentence on.
    pub fn step_reading_speed(&mut self, cx: &mut Context<Self>) {
        let now = speed();
        let index = SPEEDS.iter().position(|s| (s - now).abs() < 0.01).unwrap_or(1);
        let next = SPEEDS[(index + 1) % SPEEDS.len()];
        SPEED.store(next.to_bits(), Ordering::Relaxed);
        if self.reading.is_some() {
            Speaker::shared().set_speed(next);
        }
        cx.notify();
    }

    pub fn stop_reading(&mut self, cx: &mut Context<Self>) {
        if self.reading.is_some() {
            Speaker::shared().stop();
        }
        self.end_reading(cx);
    }

    fn end_reading(&mut self, cx: &mut Context<Self>) {
        if self.reading.take().is_some()
            && let Some(worker) = &self.worker
        {
            worker.send(Command::Speaking(None));
        }
        cx.notify();
    }

    /// The player, in the footer in place of the page number while reading:
    /// pause or resume, the speed, stop. Always shown, as the page number is.
    pub(super) fn render_player(&self, paused: bool, loading: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, icon: &'static str, tip: &'static str| {
            ::ui::Button::new(id).icon(icon).quiet().xsmall().rounded_full().tooltip(tip).occlude()
        };
        div()
            .id("epub-player")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                button("epub-player-pause", if paused { "play" } else { "pause" }, if paused { "Resume reading" } else { "Pause reading" })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_reading_pause(cx))),
            )
            .child(
                ::ui::Button::new("epub-player-speed")
                    .label(format!("{}×", trim_speed(speed())))
                    .quiet()
                    .xsmall()
                    .rounded_full()
                    .tooltip("Reading speed")
                    .occlude()
                    .on_click(cx.listener(|this, _, _, cx| this.step_reading_speed(cx))),
            )
            .child(button("epub-player-stop", "square", "Stop reading aloud").on_click(cx.listener(|this, _, _, cx| this.stop_reading(cx))))
            .when(loading, |this| this.child(div().pl(px(4.)).child("Loading voice…")))
    }
}

/// 1, 1.2, 0.8: a speed as a short label.
fn trim_speed(speed: f32) -> String {
    let text = format!("{speed:.1}");
    text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
}
