//! Speaking a queue of sentences: a thread synthesizes them in order (up to
//! [`AHEAD`] of audio beyond what is playing, so a speed change or a stop
//! wastes little), an output stream plays them, and the listener hears
//! [`SpeakerEvent::Started`] as each sentence's first sample sounds.
//!
//! One voice for the app: [`Speaker::shared`]. Each [`Speaker::play`]
//! brings its own listener; the one it replaces hears `Stopped`.

use crate::Voice;
use crate::native::SAMPLE_RATE;
use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Audio made ahead of the playing sentence, in seconds.
pub const AHEAD: f64 = 20.;

/// A sentence to say; `id` comes back in [`SpeakerEvent::Started`].
#[derive(Clone, Debug, PartialEq)]
pub struct Sentence {
    pub id: u64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpeakerEvent {
    /// The voice is loading (its first use).
    Loading,
    /// Sentence `id` began to sound.
    Started(u64),
    /// Every sentence given has been said.
    Finished,
    /// Another listener took the voice, or `stop` was called.
    Stopped,
    Failed(String),
}

pub type Listener = Box<dyn Fn(SpeakerEvent) + Send + Sync + 'static>;

enum Control {
    Play(Vec<Sentence>),
    /// Audio made elsewhere, played as is.
    Audio,
    Append(Vec<Sentence>),
    Speed(f32),
    Stop,
}

/// What the output stream plays, shared with it.
#[derive(Default)]
struct Queue {
    /// Pieces of audio in order, each tagged with its sentence.
    pieces: VecDeque<(u64, Vec<f32>)>,
    /// Position in the front piece, in model samples (fractional: the
    /// device's rate differs).
    cursor: f64,
    paused: bool,
    /// Plays on in silence (the app's Audio panel); a new `play` unmutes.
    muted: bool,
    /// The app's volume for it (master × pane, `set_output`), `None` for
    /// full, and its mute: kept across `play`s.
    gain: Option<f32>,
    silenced: bool,
    /// The sentence sounding now.
    playing: Option<u64>,
    /// Every sentence is synthesized: an empty queue then means done.
    complete: bool,
    finished_sent: bool,
    listener: Option<Arc<Listener>>,
}

impl Queue {
    fn level(&self) -> f32 {
        if self.muted || self.silenced { 0. } else { self.gain.unwrap_or(1.) }
    }

    fn seconds(&self) -> f64 {
        let samples: usize = self.pieces.iter().map(|(_, p)| p.len()).sum();
        (samples as f64 - self.cursor).max(0.) / SAMPLE_RATE as f64
    }

    fn notify(&self, event: SpeakerEvent) {
        if let Some(listener) = &self.listener {
            dispatch(listener.clone(), event);
        }
    }
}

/// Hands an event to its listener on one thread, in order (never from the
/// audio thread itself).
fn dispatch(listener: Arc<Listener>, event: SpeakerEvent) {
    static EVENTS: OnceLock<Mutex<Sender<(Arc<Listener>, SpeakerEvent)>>> = OnceLock::new();
    let events = EVENTS.get_or_init(|| {
        let (sender, receiver) = channel::<(Arc<Listener>, SpeakerEvent)>();
        std::thread::Builder::new()
            .name("tts-events".into())
            .spawn(move || {
                for (listener, event) in receiver {
                    listener(event);
                }
            })
            .expect("tts events thread");
        Mutex::new(sender)
    });
    let _ = events.lock().unwrap().send((listener, event));
}

pub struct Speaker {
    controls: Sender<Control>,
    queue: Arc<Mutex<Queue>>,
}

impl Speaker {
    /// The app's one voice, loaded at its first `play`.
    pub fn shared() -> &'static Speaker {
        static SPEAKER: OnceLock<Speaker> = OnceLock::new();
        SPEAKER.get_or_init(Speaker::new)
    }

    pub fn new() -> Speaker {
        let (controls, receiver) = channel();
        let queue = Arc::new(Mutex::new(Queue::default()));
        let shared = queue.clone();
        std::thread::Builder::new().name("tts".into()).spawn(move || run(receiver, shared)).expect("tts thread");
        Speaker { controls, queue }
    }

    /// Says `sentences` in place of anything being said, telling `listener`.
    pub fn play(&self, sentences: Vec<Sentence>, listener: impl Fn(SpeakerEvent) + Send + Sync + 'static) {
        {
            let mut queue = self.queue.lock().unwrap();
            if let Some(old) = queue.listener.take() {
                dispatch(old, SpeakerEvent::Stopped);
            }
            queue.pieces.clear();
            queue.cursor = 0.;
            queue.paused = false;
            queue.muted = false;
            queue.playing = None;
            queue.complete = false;
            queue.finished_sent = false;
            queue.listener = Some(Arc::new(Box::new(listener)));
        }
        let _ = self.controls.send(Control::Play(sentences));
    }

    /// Plays `samples` (24 kHz, mono) in place of anything being said, as
    /// sentence `id`: the listener hears `Started(id)`, then `Finished`
    /// (Learn's pitch-listen, whose readings are sung ahead of time).
    pub fn play_samples(&self, id: u64, samples: Vec<f32>, listener: impl Fn(SpeakerEvent) + Send + Sync + 'static) {
        {
            let mut queue = self.queue.lock().unwrap();
            if let Some(old) = queue.listener.take() {
                dispatch(old, SpeakerEvent::Stopped);
            }
            queue.pieces.clear();
            queue.cursor = 0.;
            queue.paused = false;
            queue.muted = false;
            queue.playing = None;
            queue.pieces.push_back((id, samples));
            queue.complete = true;
            queue.finished_sent = false;
            queue.listener = Some(Arc::new(Box::new(listener)));
        }
        let _ = self.controls.send(Control::Audio);
    }

    /// More sentences after those given (the next chapter).
    pub fn append(&self, sentences: Vec<Sentence>) {
        {
            let mut queue = self.queue.lock().unwrap();
            queue.complete = false;
            queue.finished_sent = false;
        }
        let _ = self.controls.send(Control::Append(sentences));
    }

    pub fn set_paused(&self, paused: bool) {
        self.queue.lock().unwrap().paused = paused;
    }

    pub fn paused(&self) -> bool {
        self.queue.lock().unwrap().paused
    }

    /// Keeps reading, silently (or aloud again).
    pub fn set_muted(&self, muted: bool) {
        self.queue.lock().unwrap().muted = muted;
    }

    pub fn muted(&self) -> bool {
        self.queue.lock().unwrap().muted
    }

    /// The app's volume (0–1) and mute for the voice, composed with its
    /// own mute: what the samples are scaled by.
    pub fn set_output(&self, gain: f32, muted: bool) {
        let mut queue = self.queue.lock().unwrap();
        queue.gain = (gain < 1.).then_some(gain.clamp(0., 1.));
        queue.silenced = muted;
    }

    /// What the voice plays at: 0 when muted, else the app's gain.
    pub fn level(&self) -> f32 {
        self.queue.lock().unwrap().level()
    }

    /// Durations scaled by 1 / `speed` from the next sentence on.
    pub fn set_speed(&self, speed: f32) {
        let _ = self.controls.send(Control::Speed(speed.clamp(0.5, 3.)));
    }

    /// Silence at once; the listener hears `Stopped`.
    pub fn stop(&self) {
        {
            let mut queue = self.queue.lock().unwrap();
            queue.pieces.clear();
            queue.cursor = 0.;
            queue.playing = None;
            queue.paused = false;
            if let Some(old) = queue.listener.take() {
                dispatch(old, SpeakerEvent::Stopped);
            }
        }
        let _ = self.controls.send(Control::Stop);
    }
}

impl Default for Speaker {
    fn default() -> Self {
        Speaker::new()
    }
}

/// Where the audio goes: the default output device, or nowhere at
/// `NOTOLIBRA_TTS_SILENT`'s speed-up (the hidden checks: no sound, the same
/// events, sooner).
enum Output {
    Device(#[allow(dead_code)] cpal::Stream),
    Silent(Arc<AtomicBool>),
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Output::Silent(stop) = self {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

/// The next mono sample at `rate` Hz, by linear interpolation from 24 kHz.
fn sampler(queue: Arc<Mutex<Queue>>, rate: f64) -> impl Fn() -> f32 + Send + 'static {
    let step = SAMPLE_RATE as f64 / rate;
    move || -> f32 {
        let mut q = queue.lock().unwrap();
        if q.paused {
            return 0.;
        }
        loop {
            let Some((id, len)) = q.pieces.front().map(|(id, piece)| (*id, piece.len())) else {
                if q.complete && !q.finished_sent && q.playing.is_some() {
                    q.finished_sent = true;
                    q.playing = None;
                    q.notify(SpeakerEvent::Finished);
                }
                return 0.;
            };
            if q.cursor >= len as f64 {
                q.cursor -= len as f64;
                q.pieces.pop_front();
                continue;
            }
            if q.playing != Some(id) {
                q.playing = Some(id);
                q.notify(SpeakerEvent::Started(id));
            }
            let i = q.cursor as usize;
            let frac = (q.cursor - i as f64) as f32;
            let piece = &q.pieces[0].1;
            let a = piece[i];
            let b = piece.get(i + 1).copied().or_else(|| q.pieces.get(1).and_then(|(_, p)| p.first().copied())).unwrap_or(a);
            q.cursor += step;
            return (a + (b - a) * frac) * q.level();
        }
    }
}

/// The output (kept on the speaking thread: a stream isn't `Send`
/// everywhere), opened while there is something to say.
fn open_output(queue: Arc<Mutex<Queue>>) -> Result<Output, String> {
    if let Some(speedup) = std::env::var("NOTOLIBRA_TTS_SILENT").ok().map(|v| v.parse::<f64>().unwrap_or(1.).max(1.)) {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let next = sampler(queue, SAMPLE_RATE as f64);
        std::thread::spawn(move || {
            let per_tick = (SAMPLE_RATE as f64 * 0.01 * speedup) as usize;
            while !stopped.load(Ordering::Relaxed) {
                for _ in 0..per_tick {
                    next();
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        return Ok(Output::Silent(stop));
    }
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no audio output device")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let channels = config.channels() as usize;
    let next = sampler(queue, config.sample_rate() as f64);
    let format = config.sample_format();
    let config: cpal::StreamConfig = config.into();
    let error = |e| log::warn!("tts: output stream: {e}");
    let stream = match format {
        cpal::SampleFormat::F32 => device.build_output_stream(
            config.clone(),
            move |data: &mut [f32], _| {
                for frame in data.chunks_mut(channels) {
                    let sample = next();
                    frame.fill(sample);
                }
            },
            error,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_output_stream(
            config.clone(),
            move |data: &mut [i16], _| {
                for frame in data.chunks_mut(channels) {
                    let sample = (next().clamp(-1., 1.) * i16::MAX as f32) as i16;
                    frame.fill(sample);
                }
            },
            error,
            None,
        ),
        other => return Err(format!("unsupported output format {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(Output::Device(stream))
}

fn run(controls: Receiver<Control>, queue: Arc<Mutex<Queue>>) {
    let mut voice: Option<Voice> = None;
    let mut sentences: Vec<Sentence> = Vec::new();
    let mut next = 0;
    let mut speed = 1.0f32;
    let mut output: Option<Output> = None;
    let fail = |queue: &Arc<Mutex<Queue>>, message: String| {
        let mut q = queue.lock().unwrap();
        q.notify(SpeakerEvent::Failed(message));
        q.listener = None;
    };
    loop {
        let busy = next < sentences.len();
        let ahead = queue.lock().unwrap().seconds();
        let control = if busy && ahead < AHEAD {
            controls.try_recv().ok()
        } else {
            // Idle, or far enough ahead: wait for a command (or for the
            // queue to drain a little).
            match controls.recv_timeout(Duration::from_millis(if busy { 250 } else { 2000 })) {
                Ok(control) => Some(control),
                Err(RecvTimeoutError::Timeout) => {
                    let q = queue.lock().unwrap();
                    // Nothing left to play: let the device go.
                    if !busy && q.pieces.is_empty() && (q.listener.is_none() || q.finished_sent) {
                        output = None;
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };
        match control {
            Some(Control::Play(list)) => {
                sentences = list;
                next = 0;
                if voice.is_none() {
                    queue.lock().unwrap().notify(SpeakerEvent::Loading);
                    match Voice::load() {
                        Ok(loaded) => voice = Some(loaded),
                        Err(error) => {
                            fail(&queue, format!("The voice didn't load: {error}"));
                            sentences.clear();
                            continue;
                        }
                    }
                }
                continue;
            }
            Some(Control::Append(list)) => {
                sentences.extend(list);
                continue;
            }
            Some(Control::Audio) => {
                sentences.clear();
                next = 0;
                if output.is_none() {
                    match open_output(queue.clone()) {
                        Ok(opened) => output = Some(opened),
                        Err(error) => fail(&queue, format!("No audio output: {error}")),
                    }
                }
                continue;
            }
            Some(Control::Speed(value)) => {
                if (value - speed).abs() > f32::EPSILON {
                    speed = value;
                    // Remake what follows the sentence sounding now.
                    let mut q = queue.lock().unwrap();
                    if let Some(playing) = q.playing
                        && let Some(index) = sentences.iter().position(|s| s.id == playing)
                    {
                        while q.pieces.back().is_some_and(|(id, _)| *id != playing) {
                            q.pieces.pop_back();
                        }
                        next = next.min(index + 1);
                        q.complete = false;
                    }
                }
                continue;
            }
            Some(Control::Stop) => {
                sentences.clear();
                next = 0;
                continue;
            }
            None => {}
        }
        // Synthesize the next sentence, into an open output.
        let Some(voice) = voice.as_mut() else {
            next = sentences.len();
            continue;
        };
        if output.is_none() {
            match open_output(queue.clone()) {
                Ok(opened) => output = Some(opened),
                Err(error) => {
                    fail(&queue, format!("No audio output: {error}"));
                    sentences.clear();
                    continue;
                }
            }
        }
        let sentence = sentences[next].clone();
        next += 1;
        let last = next == sentences.len();
        for ids in voice.ids(&sentence.text) {
            let result = voice.engine.stream(&ids, speed, 16, 40, |piece| {
                let mut q = queue.lock().unwrap();
                if q.listener.is_none() {
                    return false;
                }
                q.pieces.push_back((sentence.id, piece));
                true
            });
            if let Err(error) = result {
                log::warn!("tts: {error}");
            }
        }
        // A short pause between sentences, as the model's own silences are
        // short at a paragraph's end.
        let mut q = queue.lock().unwrap();
        if q.listener.is_some() {
            q.pieces.push_back((sentence.id, vec![0.; SAMPLE_RATE as usize / 8]));
            if last {
                q.complete = true;
            }
        }
    }
}
