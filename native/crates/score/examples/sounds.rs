//! Loads the sounds a score needs into a silent engine (rendered at
//! real-time pace, never heard), plays each part alone, and reports when it
//! loaded, its keyswitches, and when and how loud it sounded.
//!
//! cargo run -p score --example sounds [file.ly]

use std::time::{Duration, Instant};

use score::instruments::cast;
use score::perform::{Library, Performance, Sound, perform, sound_for};
use score::playback::{Engine, Readiness};

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: *const std::ffi::c_void;
    fn CFRunLoopRunInMode(mode: *const std::ffi::c_void, seconds: f64, once: u8) -> i32;
}

/// Plugins finish loading on the main thread's run loop, as in the app.
fn wait(seconds: f64) {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    while Instant::now() < end {
        // SAFETY: the main thread's run loop.
        unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.02, 0) };
    }
}

const DEFAULT: &str = r#"<<
  \new Staff \with { instrumentName = "Violino I" } { \tempo 4 = 90 c''4-. d''-. e''2 | g''1 }
  \new Staff \with { instrumentName = "Flauto" } { r2 g''2 | c'''1 }
  \new Staff \with { instrumentName = "Pianoforte" } { <c' e' g'>2 <b d' g'>2 | <c' e' g'>1 }
  \new Staff \with { instrumentName = "Harpsichord" } { c'1 | c'1 }
  \new Staff \with { instrumentName = "Synth" } { e'2 g' | c''1 }
  \new Staff \with { midiInstrument = "Miami Guitar Nights" } { g'1 | c''1 }
>>"#;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let source =
        std::env::args().nth(1).map(|path| std::fs::read_to_string(path).expect("reading the file")).unwrap_or_else(|| DEFAULT.into());
    let score = score::read_lilypond(&source).expect("reading the score");
    let castings = cast(&score);
    let library = Library { ivory: true, bbc: true, pigments: true };
    let wanted: Vec<Sound> = castings.iter().map(|c| sound_for(c, library)).collect();
    for (staff, (c, s)) in castings.iter().zip(&wanted).enumerate() {
        println!("staff {staff} {:?}: {} → {}", score.staves[staff].name, c.instrument.id, score::playback::name(*s));
    }
    let engine: &'static Engine = Box::leak(Box::new(Engine::new(false).expect("engine")));
    let started = Instant::now();
    loop {
        match engine.prepare(&wanted) {
            Readiness::Ready => break,
            Readiness::Loading(names) => {
                if started.elapsed() > Duration::from_secs(150) {
                    println!("still loading after 150 s: {names:?}");
                    break;
                }
                wait(0.25);
            }
        }
    }
    println!("loaded after {:.1} s", started.elapsed().as_secs_f64());
    let mut sounds = Vec::new();
    for &sound in &wanted {
        let usable = engine.usable(sound);
        if let Some(why) = engine.failure(sound) {
            println!("  {}: {why}", score::playback::name(sound));
        }
        if !sounds.contains(&sound) {
            println!("  {}: keyswitches {:?}", score::playback::name(sound), engine.keyswitches(sound));
        }
        sounds.push(usable);
    }
    let whole = perform(&score, &castings, &sounds, &|s| engine.keyswitches(s));
    // Each part alone: when it starts sounding, how loud.
    for part in &whole.parts {
        let alone = Performance { parts: vec![part.clone()], tempo: whole.tempo.clone() };
        let first = part.events.iter().find(|e| !e.setup && e.bytes[0] & 0xf0 == 0x90).map(|e| e.seconds).unwrap_or(0.);
        let generation = engine.play(&alone, 0.);
        engine.take_peak();
        let mut onset = None;
        let mut loudest = 0f32;
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_secs_f64(first + 1.5) {
            wait(0.01);
            let peak = engine.take_peak();
            loudest = loudest.max(peak);
            if onset.is_none() && peak > 0.003 {
                onset = engine.position(generation);
            }
        }
        engine.stop(generation);
        wait(3.0);
        match onset {
            Some(at) => {
                println!("  {}: sounds at {:.3} s (first note {:.3} s), peak {:.3}", score::playback::name(part.sound), at, first, loudest)
            }
            None => println!("  {}: SILENT (peak {:.5})", score::playback::name(part.sound), loudest),
        }
    }
    // All together, then stopped: nothing left sounding.
    let generation = engine.play(&whole, 0.);
    wait(2.);
    engine.stop(generation);
    wait(0.8);
    engine.take_peak();
    wait(0.5);
    println!("after stop: peak {:.5}", engine.take_peak());
    for second in 2..=4 {
        wait(1.);
        println!("  {second} s after: peak {:.5}", engine.take_peak());
    }
}
