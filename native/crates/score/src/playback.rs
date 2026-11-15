//! Playback on macOS (docs/sheet-music.md, Playback): Audio Units into a
//! mixer into the default output, scheduled sample-accurately from the
//! mixer's render notification.
//!
//! - The sounds ([`Sound`]): Apple's built-in General MIDI synth (DLS), and,
//!   when Settings → Music turns them on, Synthogy Ivory 3 and Spitfire's
//!   BBC Symphony Orchestra, hosted as the Audio Units they install. Each
//!   loads on its own thread, the first time a score needs it, and stays
//!   loaded while the app runs.
//! - Ivory starts with no piano: its "Piano Microphone 1 Selection" is set
//!   to the American Concert D's MidAmb microphones. BBC SO starts with its
//!   own default patch: its state (JUCE's `jucePluginState`, Spitfire's
//!   XML) is replaced by one naming the patch, `<META family="Strings"
//!   name="Core - Violins 1"/>` and no articulations, which makes it load
//!   that patch from the library with all of them.
//! - A sound is ready when it plays: before joining the mixer it renders on
//!   its own, at real-time pace (samples stream in after a patch opens), a
//!   test note at a time until two in a row sound. Nobody hears these.
//! - The mixer's pre-render notification sends each MIDI event due in the
//!   coming buffer to its instrument, at its sample offset. Everything that
//!   reaches an instrument goes this way, so instruments are only touched
//!   from the audio thread once they play.
//! - The output stops after 30 s without playing (a running output keeps
//!   the audio hardware awake) and starts again when needed.
//! - Hidden verification runs (`NOTOLIBRA_CAPTURE`) render the mixer from a
//!   thread at real-time pace instead of the output: the playhead moves and
//!   nothing is heard.

#![allow(non_upper_case_globals)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use crate::perform::{Keyswitches, Library, Performance, Sound};

type OSStatus = i32;
type AudioUnit = *mut c_void;
type AudioComponent = *mut c_void;
type CFTypeRef = *const c_void;

#[repr(C)]
struct AudioComponentDescription {
    component_type: u32,
    component_sub_type: u32,
    component_manufacturer: u32,
    component_flags: u32,
    component_flags_mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct StreamFormat {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
struct AudioBuffer {
    channels: u32,
    size: u32,
    data: *mut c_void,
}

/// `AudioBufferList` with two buffers (non-interleaved stereo).
#[repr(C)]
struct BufferList {
    count: u32,
    buffers: [AudioBuffer; 2],
}

#[repr(C)]
#[derive(Default)]
struct SmpteTime {
    subframes: i16,
    subframe_divisor: i16,
    counter: u32,
    kind: u32,
    flags: u32,
    hours: i16,
    minutes: i16,
    seconds: i16,
    frames: i16,
}

#[repr(C)]
#[derive(Default)]
struct TimeStamp {
    sample_time: f64,
    host_time: u64,
    rate_scalar: f64,
    word_clock_time: u64,
    smpte: SmpteTime,
    flags: u32,
    reserved: u32,
}

type RenderProc = unsafe extern "C" fn(*mut c_void, *mut u32, *const TimeStamp, u32, u32, *mut BufferList) -> OSStatus;

#[repr(C)]
struct RenderCallback {
    proc_: RenderProc,
    refcon: *mut c_void,
}

#[repr(C)]
struct Connection {
    source: AudioUnit,
    source_output: u32,
    dest_input: u32,
}

#[repr(C)]
struct ParameterInfo {
    name: [u8; 52],
    unit_name: CFTypeRef,
    clump: u32,
    cf_name: CFTypeRef,
    unit: u32,
    min: f32,
    max: f32,
    default: f32,
    flags: u32,
}

#[repr(C)]
struct ValueFromString {
    param: u32,
    string: CFTypeRef,
    value: f32,
}

const fn fourcc(code: &[u8; 4]) -> u32 {
    ((code[0] as u32) << 24) | ((code[1] as u32) << 16) | ((code[2] as u32) << 8) | code[3] as u32
}

const GLOBAL: u32 = 0;
const INPUT: u32 = 1;
const OUTPUT: u32 = 2;
const CLASS_INFO: u32 = 0;
const MAKE_CONNECTION: u32 = 1;
const PARAMETER_LIST: u32 = 3;
const PARAMETER_INFO: u32 = 4;
const STREAM_FORMAT: u32 = 8;
const ELEMENT_COUNT: u32 = 11;
const MAX_FRAMES: u32 = 14;
const SET_RENDER_CALLBACK: u32 = 23;
const VALUE_FROM_STRING: u32 = 38;
const PRE_RENDER: u32 = 1 << 2;
const OUTPUT_IS_SILENCE: u32 = 1 << 4;
const SAMPLE_TIME_VALID: u32 = 1;
const UTF8: u32 = 0x0800_0100;

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioComponentFindNext(after: AudioComponent, description: *const AudioComponentDescription) -> AudioComponent;
    fn AudioComponentInstanceNew(component: AudioComponent, out: *mut AudioUnit) -> OSStatus;
    fn AudioComponentInstanceDispose(unit: AudioUnit) -> OSStatus;
    fn AudioUnitInitialize(unit: AudioUnit) -> OSStatus;
    fn AudioUnitSetProperty(unit: AudioUnit, id: u32, scope: u32, element: u32, data: *const c_void, size: u32) -> OSStatus;
    fn AudioUnitGetProperty(unit: AudioUnit, id: u32, scope: u32, element: u32, data: *mut c_void, size: *mut u32) -> OSStatus;
    fn AudioUnitGetPropertyInfo(unit: AudioUnit, id: u32, scope: u32, element: u32, size: *mut u32, writable: *mut u8) -> OSStatus;
    fn AudioUnitSetParameter(unit: AudioUnit, id: u32, scope: u32, element: u32, value: f32, offset: u32) -> OSStatus;
    fn AudioUnitRender(unit: AudioUnit, flags: *mut u32, time: *const TimeStamp, bus: u32, frames: u32, data: *mut BufferList) -> OSStatus;
    fn AudioUnitAddRenderNotify(unit: AudioUnit, proc_: RenderProc, refcon: *mut c_void) -> OSStatus;
    fn AudioOutputUnitStart(unit: AudioUnit) -> OSStatus;
    fn AudioOutputUnitStop(unit: AudioUnit) -> OSStatus;
    fn MusicDeviceMIDIEvent(unit: AudioUnit, status: u32, data1: u32, data2: u32, offset: u32) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: CFTypeRef);
    fn CFStringCreateWithCString(allocator: CFTypeRef, text: *const u8, encoding: u32) -> CFTypeRef;
    fn CFDataCreate(allocator: CFTypeRef, bytes: *const u8, length: isize) -> CFTypeRef;
    fn CFDataGetLength(data: CFTypeRef) -> isize;
    fn CFDataGetBytePtr(data: CFTypeRef) -> *const u8;
    fn CFDictionaryCreateMutableCopy(allocator: CFTypeRef, capacity: isize, dictionary: CFTypeRef) -> CFTypeRef;
    fn CFDictionarySetValue(dictionary: CFTypeRef, key: CFTypeRef, value: CFTypeRef);
    fn CFDictionaryGetValue(dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
}

fn check(status: OSStatus, what: &str) -> Result<(), String> {
    if status == 0 { Ok(()) } else { Err(format!("{what} failed ({status})")) }
}

fn description(sound: Sound) -> AudioComponentDescription {
    let (component_type, sub, manufacturer) = match sound {
        Sound::BuiltIn => (b"aumu", b"dls ", b"appl"),
        Sound::Ivory => (b"aumu", b"Ivry", b"Synt"),
        Sound::Bbc(..) => (b"aumu", b"Sant", b"SpFi"),
        Sound::Pigments(_) => (b"aumu", b"Kat1", b"Artu"),
    };
    AudioComponentDescription {
        component_type: fourcc(component_type),
        component_sub_type: fourcc(sub),
        component_manufacturer: fourcc(manufacturer),
        component_flags: 0,
        component_flags_mask: 0,
    }
}

/// Which of the libraries are installed (as Audio Units), looked up once.
pub fn installed() -> Library {
    static INSTALLED: OnceLock<Library> = OnceLock::new();
    *INSTALLED.get_or_init(|| {
        // SAFETY: a lookup with a description made here.
        let found = |sound| unsafe { !AudioComponentFindNext(std::ptr::null_mut(), &description(sound)).is_null() };
        Library { ivory: found(Sound::Ivory), bbc: found(Sound::Bbc("", "")), pigments: found(Sound::Pigments("")) }
    })
}

fn format(rate: f64) -> StreamFormat {
    StreamFormat {
        sample_rate: rate,
        format_id: fourcc(b"lpcm"),
        // Float, packed, non-interleaved.
        format_flags: 1 | 8 | 32,
        bytes_per_packet: 4,
        frames_per_packet: 1,
        bytes_per_frame: 4,
        channels_per_frame: 2,
        bits_per_channel: 32,
        reserved: 0,
    }
}

fn set<T>(unit: AudioUnit, id: u32, scope: u32, element: u32, value: &T, what: &str) -> Result<(), String> {
    // SAFETY: `value` is the property's documented type.
    check(
        unsafe { AudioUnitSetProperty(unit, id, scope, element, value as *const T as *const c_void, std::mem::size_of::<T>() as u32) },
        what,
    )
}

fn new_unit(sound: Sound) -> Result<AudioUnit, String> {
    // SAFETY: AudioToolbox's documented calls.
    unsafe {
        let component = AudioComponentFindNext(std::ptr::null_mut(), &description(sound));
        if component.is_null() {
            return Err("isn't installed".into());
        }
        let mut unit: AudioUnit = std::ptr::null_mut();
        check(AudioComponentInstanceNew(component, &mut unit), "opening it")?;
        Ok(unit)
    }
}

fn cf_string(text: &str) -> CFTypeRef {
    let text = std::ffi::CString::new(text).unwrap_or_default();
    // SAFETY: a NUL-terminated string.
    unsafe { CFStringCreateWithCString(std::ptr::null(), text.as_ptr() as *const u8, UTF8) }
}

// ---------------------------------------------------------------------------
// The engine.

/// Mixer inputs: one per loaded sound.
const BUSES: usize = 48;
/// Frames a render asks for at most.
const SLICE: u32 = 4096;

/// A MIDI message for an instrument, at an engine frame.
#[derive(Clone, Copy)]
struct Due {
    frame: u64,
    unit: AudioUnit,
    bytes: [u8; 3],
}

#[derive(Default)]
struct Schedule {
    generation: u64,
    playing: bool,
    events: Vec<Due>,
    next: usize,
    start_frame: u64,
    from_seconds: f64,
    /// Sent at the start of the next buffer (previews, all notes off).
    now: Vec<Due>,
}

/// What the audio thread reads.
struct Shared {
    slots: [AtomicPtr<c_void>; BUSES],
    schedule: Mutex<Schedule>,
    /// Frames rendered since the engine started.
    frame: AtomicU64,
    /// The loudest sample since [`Engine::take_peak`] (as f32 bits).
    peak: AtomicU32,
}

enum Status {
    Loading,
    Ready(Loaded),
    Failed(String),
}

struct Loaded {
    unit: AudioUnit,
    keyswitches: Keyswitches,
}

struct State {
    sounds: HashMap<Sound, Status>,
    buses: usize,
    running: bool,
    last_used: Instant,
}

pub struct Engine {
    shared: &'static Shared,
    mixer: AudioUnit,
    output: Option<AudioUnit>,
    rate: f64,
    state: Mutex<State>,
    pump: AtomicBool,
}

// SAFETY: the units are used under the state lock, or by the audio thread
// through `shared`; AudioToolbox allows that.
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

/// Whether the sound is ready to play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    /// Still loading: their names.
    Loading(Vec<String>),
}

pub fn name(sound: Sound) -> String {
    match sound {
        Sound::BuiltIn => "Built-in".into(),
        Sound::Ivory => "Ivory".into(),
        Sound::Bbc(_, patch) => patch.into(),
        Sound::Pigments(preset) => preset.into(),
    }
}

/// Each mixer input pulls the instrument in its slot, or gives silence.
unsafe extern "C" fn pull(
    refcon: *mut c_void,
    flags: *mut u32,
    time: *const TimeStamp,
    _bus: u32,
    frames: u32,
    data: *mut BufferList,
) -> OSStatus {
    // SAFETY: refcon is a slot of the leaked `Shared`; the rest is the
    // render call's own arguments.
    unsafe {
        let slot = &*(refcon as *const AtomicPtr<c_void>);
        let unit = slot.load(Ordering::Acquire);
        if !unit.is_null() && !ENDING.load(Ordering::Relaxed) {
            return AudioUnitRender(unit, flags, time, 0, frames, data);
        }
        let list = &mut *data;
        for buffer in list.buffers.iter_mut().take(list.count as usize) {
            if !buffer.data.is_null() {
                std::ptr::write_bytes(buffer.data as *mut u8, 0, buffer.size as usize);
            }
        }
        *flags |= OUTPUT_IS_SILENCE;
        0
    }
}

/// Before the mixer renders a buffer: the MIDI due in it.
unsafe extern "C" fn notify(
    refcon: *mut c_void,
    flags: *mut u32,
    _time: *const TimeStamp,
    _bus: u32,
    frames: u32,
    data: *mut BufferList,
) -> OSStatus {
    // SAFETY: refcon is the leaked `Shared`.
    let shared = unsafe { &*(refcon as *const Shared) };
    // SAFETY: the render call's own flags.
    if unsafe { *flags } & PRE_RENDER == 0 {
        // After: the peak, for verification.
        // SAFETY: the mixer's filled output buffers.
        unsafe {
            let list = &*data;
            let mut peak = f32::from_bits(shared.peak.load(Ordering::Relaxed));
            for buffer in list.buffers.iter().take(list.count as usize) {
                if !buffer.data.is_null() {
                    let samples = std::slice::from_raw_parts(buffer.data as *const f32, buffer.size as usize / 4);
                    for s in samples {
                        peak = peak.max(s.abs());
                    }
                }
            }
            shared.peak.store(peak.to_bits(), Ordering::Relaxed);
        }
        return 0;
    }
    let now = shared.frame.load(Ordering::Relaxed);
    let end = now + frames as u64;
    // Never wait on the main thread here: a busy schedule waits a buffer.
    if let Ok(mut schedule) = shared.schedule.try_lock() {
        for due in schedule.now.drain(..) {
            // SAFETY: a loaded instrument.
            unsafe { MusicDeviceMIDIEvent(due.unit, due.bytes[0] as u32, due.bytes[1] as u32, due.bytes[2] as u32, 0) };
        }
        if schedule.playing {
            while let Some(due) = schedule.events.get(schedule.next).copied() {
                if due.frame >= end {
                    break;
                }
                let offset = due.frame.saturating_sub(now) as u32;
                // SAFETY: a loaded instrument.
                unsafe { MusicDeviceMIDIEvent(due.unit, due.bytes[0] as u32, due.bytes[1] as u32, due.bytes[2] as u32, offset) };
                schedule.next += 1;
            }
        }
    }
    shared.frame.store(end, Ordering::Relaxed);
    0
}

/// The process is exiting: nothing renders a plugin any more.
static ENDING: AtomicBool = AtomicBool::new(false);

/// Plugins don't survive the process exiting around them: Ivory crashed
/// rendering while its library was torn down (twice in 6 runs, November 7),
/// and Pigments' own clean-up always crashes (`mutex lock failed`, even
/// once disposed). So once a plugin has loaded, an exit handler registered
/// after it (exit handlers run newest first) silences every plugin, stops
/// the output, and ends the process before any plugin's clean-up runs.
fn guard_exit() {
    static GUARD: std::sync::Once = std::sync::Once::new();
    GUARD.call_once(|| {
        unsafe extern "C" {
            fn atexit(handler: extern "C" fn()) -> i32;
            fn fflush(stream: *mut c_void) -> i32;
            fn _exit(status: i32) -> !;
        }
        extern "C" fn end() {
            ENDING.store(true, Ordering::SeqCst);
            if let Some(Ok(engine)) = ENGINE.get()
                && let Some(output) = engine.output
            {
                // SAFETY: stopping a started output waits for its render.
                unsafe { AudioOutputUnitStop(output) };
            }
            // A render under way (the silent pump's) finishes.
            std::thread::sleep(Duration::from_millis(30));
            // SAFETY: flushes C's buffered output and ends the process.
            unsafe {
                fflush(std::ptr::null_mut());
                _exit(0);
            }
        }
        // SAFETY: registers a plain function.
        unsafe { atexit(end) };
    });
}

/// Pigments loads on one thread that never ends: a second Pigments set up
/// after the thread that set up the first had ended stayed silent
/// (November 7), as if Pigments keeps something of that thread.
fn pigments_thread(job: Box<dyn FnOnce() + Send>) {
    static JOBS: OnceLock<Mutex<std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>>> = OnceLock::new();
    let sender = JOBS.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
        std::thread::Builder::new()
            .name("score-load-pigments".into())
            .spawn(move || {
                for job in receiver {
                    job();
                }
            })
            .ok();
        Mutex::new(sender)
    });
    let _ = sender.lock().unwrap().send(job);
}

static ENGINE: OnceLock<Result<&'static Engine, String>> = OnceLock::new();

/// The app's engine, made on first use.
pub fn engine() -> Result<&'static Engine, String> {
    ENGINE
        .get_or_init(|| {
            let silent = std::env::var_os("NOTOLIBRA_CAPTURE").is_some();
            Engine::new(!silent).map(|engine| &*Box::leak(Box::new(engine)))
        })
        .clone()
}

impl Engine {
    /// An engine into the default output, or (`output` false) one a thread
    /// renders at real-time pace, which nobody hears.
    pub fn new(output: bool) -> Result<Engine, String> {
        let shared: &'static Shared = Box::leak(Box::new(Shared {
            slots: std::array::from_fn(|_| AtomicPtr::new(std::ptr::null_mut())),
            schedule: Mutex::new(Schedule::default()),
            frame: AtomicU64::new(0),
            peak: AtomicU32::new(0),
        }));
        // SAFETY: AudioToolbox's documented setup, on units made here.
        unsafe {
            let mut rate = 48_000.;
            let output_unit = if output {
                let description = AudioComponentDescription {
                    component_type: fourcc(b"auou"),
                    component_sub_type: fourcc(b"def "),
                    component_manufacturer: fourcc(b"appl"),
                    component_flags: 0,
                    component_flags_mask: 0,
                };
                let component = AudioComponentFindNext(std::ptr::null_mut(), &description);
                if component.is_null() {
                    return Err("no audio output".into());
                }
                let mut unit: AudioUnit = std::ptr::null_mut();
                check(AudioComponentInstanceNew(component, &mut unit), "opening the output")?;
                let mut device = StreamFormat::default();
                let mut size = std::mem::size_of::<StreamFormat>() as u32;
                if AudioUnitGetProperty(unit, STREAM_FORMAT, OUTPUT, 0, &mut device as *mut _ as *mut c_void, &mut size) == 0
                    && device.sample_rate > 8000.
                {
                    rate = device.sample_rate;
                }
                Some(unit)
            } else {
                None
            };
            let mixer_description = AudioComponentDescription {
                component_type: fourcc(b"aumx"),
                component_sub_type: fourcc(b"mcmx"),
                component_manufacturer: fourcc(b"appl"),
                component_flags: 0,
                component_flags_mask: 0,
            };
            let component = AudioComponentFindNext(std::ptr::null_mut(), &mixer_description);
            let mut mixer: AudioUnit = std::ptr::null_mut();
            check(AudioComponentInstanceNew(component, &mut mixer), "opening the mixer")?;
            set(mixer, ELEMENT_COUNT, INPUT, 0, &(BUSES as u32), "mixer inputs")?;
            set(mixer, MAX_FRAMES, GLOBAL, 0, &SLICE, "mixer slice")?;
            let stereo = format(rate);
            for bus in 0..BUSES {
                set(mixer, STREAM_FORMAT, INPUT, bus as u32, &stereo, "mixer input format")?;
                let callback = RenderCallback { proc_: pull, refcon: &shared.slots[bus] as *const _ as *mut c_void };
                set(mixer, SET_RENDER_CALLBACK, INPUT, bus as u32, &callback, "mixer input")?;
            }
            set(mixer, STREAM_FORMAT, OUTPUT, 0, &stereo, "mixer output format")?;
            check(AudioUnitAddRenderNotify(mixer, notify, shared as *const Shared as *mut c_void), "the mixer's notification")?;
            check(AudioUnitInitialize(mixer), "starting the mixer")?;
            // The mixer's own volume starts at 0.
            AudioUnitSetParameter(mixer, 0, OUTPUT, 0, 1., 0);
            if let Some(unit) = output_unit {
                set(unit, STREAM_FORMAT, INPUT, 0, &stereo, "output format")?;
                set(
                    unit,
                    MAKE_CONNECTION,
                    INPUT,
                    0,
                    &Connection { source: mixer, source_output: 0, dest_input: 0 },
                    "connecting the output",
                )?;
                check(AudioUnitInitialize(unit), "starting the output")?;
            }
            let engine = Engine {
                shared,
                mixer,
                output: output_unit,
                rate,
                state: Mutex::new(State { sounds: HashMap::new(), buses: 0, running: false, last_used: Instant::now() }),
                pump: AtomicBool::new(false),
            };
            Ok(engine)
        }
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }

    /// Starts the output (or the silent pump) if it isn't running.
    fn wake(&'static self) {
        let mut state = self.state.lock().unwrap();
        state.last_used = Instant::now();
        if state.running {
            return;
        }
        state.running = true;
        match self.output {
            // SAFETY: an initialized output unit.
            Some(unit) => unsafe {
                AudioOutputUnitStart(unit);
            },
            None => {
                if !self.pump.swap(true, Ordering::SeqCst) {
                    std::thread::Builder::new().name("score-audio".into()).spawn(move || self.pump()).ok();
                }
            }
        }
        if self.output.is_some() {
            std::thread::Builder::new().name("score-audio-idle".into()).spawn(move || self.sleep_when_idle()).ok();
        }
    }

    /// Stops the output after 30 s without playing.
    fn sleep_when_idle(&'static self) {
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let playing = self.shared.schedule.lock().map(|s| s.playing).unwrap_or(false);
            let mut state = self.state.lock().unwrap();
            if playing {
                state.last_used = Instant::now();
            } else if state.last_used.elapsed() > Duration::from_secs(30) {
                if let Some(unit) = self.output {
                    // SAFETY: a started output unit.
                    unsafe { AudioOutputUnitStop(unit) };
                }
                state.running = false;
                return;
            }
        }
    }

    /// Renders the mixer at real-time pace, for nobody.
    fn pump(&'static self) {
        let frames = 512u32;
        let mut left = vec![0f32; frames as usize];
        let mut right = vec![0f32; frames as usize];
        let start = Instant::now();
        let mut done = 0u64;
        while !ENDING.load(Ordering::Relaxed) {
            render_into(self.mixer, &mut left, &mut right, done as f64);
            done += frames as u64;
            let due = start + Duration::from_secs_f64(done as f64 / self.rate);
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
        }
    }

    /// The loudest sample since the last call (silent engines only measure
    /// what they render; the output's too).
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.shared.peak.swap(0, Ordering::Relaxed))
    }

    /// Starts loading each sound not loaded yet. Ready when all are loaded
    /// or have failed (and play built-in, [`Engine::usable`]).
    pub fn prepare(&'static self, sounds: &[Sound]) -> Readiness {
        // The built-in synth opens at once: no wait, no first note lost.
        if sounds.contains(&Sound::BuiltIn) && !self.state.lock().unwrap().sounds.contains_key(&Sound::BuiltIn) {
            let status = match self.load(Sound::BuiltIn) {
                Ok(loaded) => Status::Ready(loaded),
                Err(error) => Status::Failed(error),
            };
            self.state.lock().unwrap().sounds.entry(Sound::BuiltIn).or_insert(status);
        }
        let mut loading = Vec::new();
        let mut state = self.state.lock().unwrap();
        for &sound in sounds {
            match state.sounds.get(&sound) {
                Some(Status::Ready(_)) | Some(Status::Failed(_)) => {}
                Some(Status::Loading) => loading.push(name(sound)),
                None => {
                    state.sounds.insert(sound, Status::Loading);
                    loading.push(name(sound));
                    let job = move || {
                        let started = Instant::now();
                        let result = self.load(sound);
                        let mut state = self.state.lock().unwrap();
                        match result {
                            Ok(loaded) => {
                                log::info!("score: {} ready after {:.1} s", name(sound), started.elapsed().as_secs_f64());
                                state.sounds.insert(sound, Status::Ready(loaded));
                            }
                            Err(error) => {
                                log::warn!("score: {} {error}; its staves play the built-in sound", name(sound));
                                state.sounds.insert(sound, Status::Failed(error));
                            }
                        }
                    };
                    if let Sound::Pigments(_) = sound {
                        pigments_thread(Box::new(job));
                    } else {
                        std::thread::Builder::new().name(format!("score-load-{}", name(sound))).spawn(job).ok();
                    }
                }
            }
        }
        loading.dedup();
        if loading.is_empty() { Readiness::Ready } else { Readiness::Loading(loading) }
    }

    /// The sound if it loaded, else the built-in one.
    pub fn usable(&self, sound: Sound) -> Sound {
        match self.state.lock().unwrap().sounds.get(&sound) {
            Some(Status::Ready(_)) => sound,
            _ => Sound::BuiltIn,
        }
    }

    /// Why a sound didn't load.
    pub fn failure(&self, sound: Sound) -> Option<String> {
        match self.state.lock().unwrap().sounds.get(&sound) {
            Some(Status::Failed(error)) => Some(error.clone()),
            _ => None,
        }
    }

    pub fn keyswitches(&self, sound: Sound) -> Keyswitches {
        match self.state.lock().unwrap().sounds.get(&sound) {
            Some(Status::Ready(loaded)) => loaded.keyswitches,
            _ => Keyswitches::default(),
        }
    }

    fn unit(&self, sound: Sound) -> Option<AudioUnit> {
        match self.state.lock().unwrap().sounds.get(&sound) {
            Some(Status::Ready(loaded)) => Some(loaded.unit),
            _ => None,
        }
    }

    /// Opens, configures, checks and connects one sound.
    fn load(&'static self, sound: Sound) -> Result<Loaded, String> {
        let unit = new_unit(sound)?;
        if sound != Sound::BuiltIn {
            guard_exit();
        }
        let result = (|| {
            set(unit, MAX_FRAMES, GLOBAL, 0, &SLICE, "its slice size")?;
            set(unit, STREAM_FORMAT, OUTPUT, 0, &format(self.rate), "its format")?;
            if let Sound::Bbc(family, patch) = sound {
                choose_patch(unit, family, patch)?;
            }
            if let Sound::Pigments(preset) = sound {
                choose_preset(unit, preset)?;
            }
            // SAFETY: a configured unit.
            check(unsafe { AudioUnitInitialize(unit) }, "starting it")?;
            if sound == Sound::Ivory {
                choose_piano(unit)?;
            }
            let mut keyswitches = Keyswitches::default();
            if sound != Sound::BuiltIn {
                let probe = match sound {
                    Sound::Bbc(family, patch) => {
                        crate::instruments::ALL.iter().find(|i| i.bbc == Some((family, patch))).map(|i| i.probe).unwrap_or(60)
                    }
                    Sound::Pigments(preset) => {
                        crate::instruments::ALL.iter().find(|i| i.pigments == Some(preset)).map(|i| i.probe).unwrap_or(60)
                    }
                    _ => 60,
                };
                let deadline = Instant::now() + Duration::from_secs(90);
                let mut sounded = 0;
                // The unit's own sample time, always moving on.
                let mut clock = 0.;
                while sounded < 2 {
                    if Instant::now() > deadline {
                        return Err("stayed silent for 90 s".into());
                    }
                    if let Sound::Bbc(..) = sound {
                        keyswitches = Keyswitches::choose(&articulations(unit));
                        if let Some(key) = keyswitches.long {
                            midi(unit, [0x90, key, 100]);
                            midi(unit, [0x80, key, 0]);
                        }
                    }
                    midi(unit, [0x90, probe, 90]);
                    let on = self.render_paced(unit, 0.3, &mut clock);
                    midi(unit, [0x80, probe, 0]);
                    self.render_paced(unit, 0.2, &mut clock);
                    sounded = if on > 1e-3 { sounded + 1 } else { 0 };
                }
                // Quiet before it joins the mix.
                midi(unit, [0xb0, 123, 0]);
                midi(unit, [0xb0, 120, 0]);
                let mut left = vec![0f32; 512];
                let mut right = vec![0f32; 512];
                for _ in 0..(self.rate as usize / 512) {
                    render_into(unit, &mut left, &mut right, clock);
                    clock += 512.;
                }
            }
            let mut state = self.state.lock().unwrap();
            if state.buses >= BUSES {
                return Err("can't join the mix: too many sounds loaded".into());
            }
            let bus = state.buses;
            state.buses += 1;
            drop(state);
            // SAFETY: the mixer's input volume.
            unsafe { AudioUnitSetParameter(self.mixer, 0, INPUT, bus as u32, if sound == Sound::BuiltIn { 0.8 } else { 1. }, 0) };
            self.shared.slots[bus].store(unit, Ordering::Release);
            Ok(Loaded { unit, keyswitches })
        })();
        if result.is_err() {
            // SAFETY: a unit nothing else holds.
            unsafe { AudioComponentInstanceDispose(unit) };
        }
        result
    }

    /// Renders an unconnected unit for `seconds` at real-time pace (its
    /// samples load meanwhile); the loudest sample.
    fn render_paced(&self, unit: AudioUnit, seconds: f64, clock: &mut f64) -> f32 {
        let frames = 512usize;
        let mut left = vec![0f32; frames];
        let mut right = vec![0f32; frames];
        let mut peak = 0f32;
        let start = Instant::now();
        let chunks = (seconds * self.rate / frames as f64).ceil() as usize;
        for i in 0..chunks {
            render_into(unit, &mut left, &mut right, *clock);
            *clock += frames as f64;
            peak = left.iter().chain(right.iter()).fold(peak, |p, s| p.max(s.abs()));
            let due = start + Duration::from_secs_f64(((i + 1) * frames) as f64 / self.rate);
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
        }
        peak
    }

    /// Plays `performance` from `from` seconds, replacing what plays. The
    /// play's generation.
    pub fn play(&'static self, performance: &Performance, from: f64) -> u64 {
        self.wake();
        let mut due = Vec::new();
        // A little ahead, so the first events aren't late.
        let lead = (self.rate * 0.05) as u64;
        let start = self.shared.frame.load(Ordering::Relaxed) + lead;
        for part in &performance.parts {
            let Some(unit) = self.unit(part.sound) else { continue };
            for event in &part.events {
                if event.seconds < from {
                    if event.setup {
                        due.push(Due { frame: start, unit, bytes: event.bytes });
                    }
                    continue;
                }
                let frame = start + ((event.seconds - from) * self.rate) as u64;
                due.push(Due { frame, unit, bytes: event.bytes });
            }
        }
        due.sort_by_key(|d| d.frame);
        let quiet = self.quiet();
        let mut schedule = self.shared.schedule.lock().unwrap();
        schedule.now.extend(quiet);
        schedule.generation += 1;
        schedule.playing = true;
        schedule.events = due;
        schedule.next = 0;
        schedule.start_frame = start;
        schedule.from_seconds = from;
        schedule.generation
    }

    /// All notes off on every loaded sound.
    fn quiet(&self) -> Vec<Due> {
        let state = self.state.lock().unwrap();
        let mut out = Vec::new();
        for (sound, status) in &state.sounds {
            if let Status::Ready(loaded) = status {
                let channels = if *sound == Sound::BuiltIn { 16 } else { 1 };
                for channel in 0..channels {
                    out.push(Due { frame: 0, unit: loaded.unit, bytes: [0xb0 | channel, 123, 0] });
                    out.push(Due { frame: 0, unit: loaded.unit, bytes: [0xb0 | channel, 64, 0] });
                }
            }
        }
        out
    }

    /// Stops the play `generation`, if it's still the one playing.
    pub fn stop(&self, generation: u64) {
        let quiet = self.quiet();
        let mut schedule = self.shared.schedule.lock().unwrap();
        if schedule.generation != generation || !schedule.playing {
            return;
        }
        schedule.playing = false;
        schedule.events.clear();
        schedule.now.extend(quiet);
    }

    /// The play's position in seconds, or `None` once another started or
    /// it stopped.
    pub fn position(&self, generation: u64) -> Option<f64> {
        let schedule = self.shared.schedule.lock().unwrap();
        if schedule.generation != generation || !schedule.playing {
            return None;
        }
        let frame = self.shared.frame.load(Ordering::Relaxed);
        Some(schedule.from_seconds + frame.saturating_sub(schedule.start_frame) as f64 / self.rate)
    }

    /// Sends messages to a sound now (note input's preview).
    pub fn send(&'static self, sound: Sound, messages: &[[u8; 3]]) {
        let Some(unit) = self.unit(sound) else { return };
        self.wake();
        let mut schedule = self.shared.schedule.lock().unwrap();
        schedule.now.extend(messages.iter().map(|&bytes| Due { frame: 0, unit, bytes }));
    }
}

fn midi(unit: AudioUnit, bytes: [u8; 3]) {
    // SAFETY: an initialized music device nothing else renders yet.
    unsafe { MusicDeviceMIDIEvent(unit, bytes[0] as u32, bytes[1] as u32, bytes[2] as u32, 0) };
}

/// Renders one slice of `unit` into the two buffers.
fn render_into(unit: AudioUnit, left: &mut [f32], right: &mut [f32], sample_time: f64) {
    let frames = left.len().min(right.len()) as u32;
    let mut list = BufferList {
        count: 2,
        buffers: [
            AudioBuffer { channels: 1, size: frames * 4, data: left.as_mut_ptr() as *mut c_void },
            AudioBuffer { channels: 1, size: frames * 4, data: right.as_mut_ptr() as *mut c_void },
        ],
    };
    let time = TimeStamp { sample_time, flags: SAMPLE_TIME_VALID, ..TimeStamp::default() };
    let mut flags = 0u32;
    // SAFETY: buffers the size asked for.
    let status = unsafe { AudioUnitRender(unit, &mut flags, &time, 0, frames, &mut list) };
    if status != 0 {
        static TOLD: AtomicBool = AtomicBool::new(false);
        if !TOLD.swap(true, Ordering::Relaxed) {
            log::warn!("score: rendering failed ({status})");
        }
        left.fill(0.);
        right.fill(0.);
    }
}

/// Ivory: the American Concert D, MidAmb microphones.
fn choose_piano(unit: AudioUnit) -> Result<(), String> {
    let param = parameter(unit, "Piano Microphone 1 Selection").unwrap_or(9);
    let text = cf_string("i3 American Concert D MidAmb");
    let mut lookup = ValueFromString { param, string: text, value: -1. };
    let mut size = std::mem::size_of::<ValueFromString>() as u32;
    // SAFETY: the property's documented struct.
    let found = unsafe { AudioUnitGetProperty(unit, VALUE_FROM_STRING, GLOBAL, 0, &mut lookup as *mut _ as *mut c_void, &mut size) };
    // SAFETY: made above.
    unsafe { CFRelease(text) };
    // Ivory's own list: 0 is no piano, 3 the MidAmb microphones.
    let value = if found == 0 && lookup.value >= 1. { lookup.value } else { 3. };
    // SAFETY: a parameter of this unit.
    check(unsafe { AudioUnitSetParameter(unit, param, GLOBAL, 0, value, 0) }, "choosing the piano")
}

/// A parameter's id by its name.
fn parameter(unit: AudioUnit, wanted: &str) -> Option<u32> {
    // SAFETY: the documented list and info properties.
    unsafe {
        let mut size = 0u32;
        if AudioUnitGetPropertyInfo(unit, PARAMETER_LIST, GLOBAL, 0, &mut size, std::ptr::null_mut()) != 0 {
            return None;
        }
        let mut ids = vec![0u32; size as usize / 4];
        if AudioUnitGetProperty(unit, PARAMETER_LIST, GLOBAL, 0, ids.as_mut_ptr() as *mut c_void, &mut size) != 0 {
            return None;
        }
        ids.into_iter().find(|&id| {
            let mut info: ParameterInfo = std::mem::zeroed();
            let mut size = std::mem::size_of::<ParameterInfo>() as u32;
            if AudioUnitGetProperty(unit, PARAMETER_INFO, GLOBAL, id, &mut info as *mut _ as *mut c_void, &mut size) != 0 {
                return false;
            }
            let end = info.name.iter().position(|&b| b == 0).unwrap_or(info.name.len());
            // kAudioUnitParameterFlag_CFNameRelease: the name is ours to release.
            if !info.cf_name.is_null() && info.flags & (1 << 4) != 0 {
                CFRelease(info.cf_name);
            }
            &info.name[..end] == wanted.as_bytes()
        })
    }
}

/// The plugin's state (`jucePluginState`), as stored by JUCE: `VC2!`, the
/// XML's length, the XML.
fn juce_state(xml: &str) -> Vec<u8> {
    let mut bytes = xml.as_bytes().to_vec();
    bytes.push(0);
    let mut out = b"VC2!".to_vec();
    out.extend((bytes.len() as u32).to_le_bytes());
    out.extend(bytes);
    out
}

/// The XML that makes BBC SO load a patch by name.
fn patch_xml(family: &str, patch: &str) -> String {
    let escape = |s: &str| s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?> <SPITFIREAUDIO_AUNTIE><META family=\"{}\" name=\"Core - {}\" productMode=\"5\" version=\"1.5.0\" tags=\"\" modified=\"0\"/><ARTICS></ARTICS></SPITFIREAUDIO_AUNTIE>",
        escape(family),
        escape(patch)
    )
}

fn choose_patch(unit: AudioUnit, family: &str, patch: &str) -> Result<(), String> {
    // SAFETY: CoreFoundation objects made and released here; the class
    // info is the unit's documented dictionary.
    unsafe {
        let mut info: CFTypeRef = std::ptr::null();
        let mut size = std::mem::size_of::<CFTypeRef>() as u32;
        check(AudioUnitGetProperty(unit, CLASS_INFO, GLOBAL, 0, &mut info as *mut _ as *mut c_void, &mut size), "reading its state")?;
        if info.is_null() {
            return Err("has no state".into());
        }
        let copy = CFDictionaryCreateMutableCopy(std::ptr::null(), 0, info);
        CFRelease(info);
        let state = juce_state(&patch_xml(family, patch));
        let data = CFDataCreate(std::ptr::null(), state.as_ptr(), state.len() as isize);
        let key = cf_string("jucePluginState");
        CFDictionarySetValue(copy, key, data);
        let status =
            AudioUnitSetProperty(unit, CLASS_INFO, GLOBAL, 0, &copy as *const _ as *const c_void, std::mem::size_of::<CFTypeRef>() as u32);
        CFRelease(key);
        CFRelease(data);
        CFRelease(copy);
        check(status, "choosing the patch")
    }
}

/// Pigments: the preset's file as its "Controller State".
fn choose_preset(unit: AudioUnit, name: &str) -> Result<(), String> {
    let preset = crate::pigments::find(name).ok_or_else(|| format!("has no preset \"{name}\""))?;
    let bytes = std::fs::read(&preset.path).map_err(|error| format!("can't read its preset: {error}"))?;
    // SAFETY: CoreFoundation objects made and released here; the class
    // info is the unit's documented dictionary.
    let status = unsafe {
        let mut info: CFTypeRef = std::ptr::null();
        let mut size = std::mem::size_of::<CFTypeRef>() as u32;
        check(AudioUnitGetProperty(unit, CLASS_INFO, GLOBAL, 0, &mut info as *mut _ as *mut c_void, &mut size), "reading its state")?;
        if info.is_null() {
            return Err("has no state".into());
        }
        let copy = CFDictionaryCreateMutableCopy(std::ptr::null(), 0, info);
        CFRelease(info);
        let data = CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
        let key = cf_string("Controller State");
        CFDictionarySetValue(copy, key, data);
        let status =
            AudioUnitSetProperty(unit, CLASS_INFO, GLOBAL, 0, &copy as *const _ as *const c_void, std::mem::size_of::<CFTypeRef>() as u32);
        CFRelease(key);
        CFRelease(data);
        CFRelease(copy);
        status
    };
    check(status, "choosing the preset")?;
    Ok(())
}

/// A loaded patch's articulations: (name, keyswitch note).
fn articulations(unit: AudioUnit) -> Vec<(String, u8)> {
    // SAFETY: the unit's class info and the data in it, released here.
    let text = unsafe {
        let mut info: CFTypeRef = std::ptr::null();
        let mut size = std::mem::size_of::<CFTypeRef>() as u32;
        if AudioUnitGetProperty(unit, CLASS_INFO, GLOBAL, 0, &mut info as *mut _ as *mut c_void, &mut size) != 0 || info.is_null() {
            return Vec::new();
        }
        let key = cf_string("jucePluginState");
        let data = CFDictionaryGetValue(info, key);
        CFRelease(key);
        let text = if data.is_null() {
            String::new()
        } else {
            let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(data), CFDataGetLength(data) as usize);
            String::from_utf8_lossy(bytes).into_owned()
        };
        CFRelease(info);
        text
    };
    parse_articulations(&text)
}

fn parse_articulations(text: &str) -> Vec<(String, u8)> {
    let value = |block: &str, id: &str| {
        let marker = format!("id=\"{id}\" value=\"");
        let start = block.find(&marker)? + marker.len();
        let end = block[start..].find('"')? + start;
        Some(block[start..end].to_string())
    };
    text.split("<ARTIC>")
        .skip(1)
        .filter_map(|block| {
            let block = block.split("</ARTIC>").next()?;
            let name = value(block, "a_name")?;
            let name = name.rsplit(" - ").next()?.to_string();
            let key: i32 = value(block, "t_keyswitch")?.parse().ok()?;
            (0..=127).contains(&key).then_some((name, key as u8))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// What the editor uses.

/// A score playing.
pub struct Player {
    generation: u64,
    tempo: crate::perform::Tempo,
    /// Where the music ends, in quarter notes.
    pub end_beats: f64,
}

impl Player {
    /// Plays `performance` from `from` quarter notes.
    pub fn start(performance: &Performance, from: f64, end_beats: f64) -> Result<Player, String> {
        let engine = engine()?;
        let generation = engine.play(performance, performance.tempo.seconds(from.max(0.)));
        Ok(Player { generation, tempo: performance.tempo.clone(), end_beats })
    }

    /// The playhead, in quarter notes.
    pub fn beats(&self) -> f64 {
        match engine().ok().and_then(|e| e.position(self.generation)) {
            Some(seconds) => self.tempo.beats(seconds),
            None => self.end_beats,
        }
    }

    pub fn finished(&self) -> bool {
        self.beats() >= self.end_beats
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Ok(engine) = engine() {
            engine.stop(self.generation);
        }
    }
}

/// Note input's sound: the note just written, on its staff's sound.
pub fn preview(sound: Sound, program: u8, keys: &[u8], on: bool) {
    let Ok(engine) = engine() else { return };
    // A sound still loading previews built-in.
    let _ = engine.prepare(&[sound, Sound::BuiltIn]);
    let sound = engine.usable(sound);
    let mut messages = Vec::new();
    // Built-in previews on channel 16, set to the staff's program.
    let channel = if sound == Sound::BuiltIn { 15 } else { 0 };
    if on && sound == Sound::BuiltIn {
        messages.push([0xc0 | channel, program, 0]);
    }
    if on && let Sound::Bbc(..) = sound {
        if let Some(key) = engine.keyswitches(sound).long {
            messages.push([0x90, key, 100]);
            messages.push([0x80, key, 0]);
        }
        messages.push([0xb0, 1, 90]);
    }
    for &key in keys {
        messages.push(if on { [0x90 | channel, key, 80] } else { [0x80 | channel, key, 0] });
    }
    engine.send(sound, &messages);
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_articulations_and_writes_state() {
        let text = r#"<ARTICS><ARTIC><SETTING id="a_name" value="b - Violins 1 - Long"/><SETTING id="t_keyswitch" value="1"/></ARTIC><ARTIC><SETTING id="a_name" value="b - Violins 1 - Short Spiccato"/><SETTING id="t_keyswitch" value="4"/></ARTIC><ARTIC><SETTING id="a_name" value="b - Violins 1 - Tremolo"/><SETTING id="t_keyswitch" value="-1"/></ARTIC></ARTICS>"#;
        let found = super::parse_articulations(text);
        assert_eq!(found, [("Long".to_string(), 1), ("Short Spiccato".to_string(), 4)]);
        let switches = super::Keyswitches::choose(&found);
        assert_eq!((switches.long, switches.short), (Some(1), Some(4)));
        let state = super::juce_state(&super::patch_xml("Strings", "Violins 1"));
        assert!(state.starts_with(b"VC2!"));
        assert_eq!(u32::from_le_bytes(state[4..8].try_into().unwrap()) as usize, state.len() - 8);
        assert!(String::from_utf8_lossy(&state).contains("name=\"Core - Violins 1\""));
    }
}
