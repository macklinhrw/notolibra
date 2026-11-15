//! Warm time to first sound: phonemes and the engine to the first audio
//! chunk, pdn's streaming against ours, and the speaker's play() to the
//! first sample sounding. `cargo run --release -p tts --features pdn-wasm --example first_sound`
use std::time::Instant;

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn main() {
    let sentences = [
        "Reading is a conversation with an idea.",
        "We pause, return to a sentence, and discover a connection we had not noticed before.",
        "It gives us a place to follow the question, rather than simply collecting another answer, and that is why we keep notes at all.",
    ];
    let mut voice = tts::Voice::load().unwrap();
    let mut pdn = tts::engine::Engine::new(tts::native::V2G).unwrap();
    for s in sentences {
        let ids = voice.ids(s).remove(0);
        let audio_s = voice.engine.synth(&ids, 1.).unwrap().len() as f64 / 24_000.;
        // Warm both.
        for _ in 0..3 {
            pdn.stream(&ids, 1., 16, 40, |_| false).unwrap();
            voice.engine.stream(&ids, 1., 16, 40, |_| false).unwrap();
        }
        let (mut g2p, mut ours, mut theirs, mut ours_total) = (vec![], vec![], vec![], vec![]);
        for _ in 0..30 {
            let t = Instant::now();
            let _ = voice.ids(s);
            g2p.push(t.elapsed().as_secs_f64() * 1e3);
            let t = Instant::now();
            pdn.stream(&ids, 1., 16, 40, |_| false).unwrap();
            theirs.push(t.elapsed().as_secs_f64() * 1e3);
            let t = Instant::now();
            voice.engine.stream(&ids, 1., 16, 40, |_| false).unwrap();
            ours.push(t.elapsed().as_secs_f64() * 1e3);
            let t = Instant::now();
            voice.engine.synth(&ids, 1.).unwrap();
            ours_total.push(t.elapsed().as_secs_f64() * 1e3);
        }
        println!(
            "{audio_s:.1} s sentence: phonemes {:.2} ms; first chunk: pdn {:.2} ms, ours {:.2} ms (ours whole sentence {:.2} ms)",
            median(g2p),
            median(theirs),
            median(ours),
            median(ours_total)
        );
    }
    // The speaker: play() to the first sample handed to the output device.
    let speaker = tts::Speaker::new();
    let mut lat = vec![];
    for i in 0..8 {
        let (tx, rx) = std::sync::mpsc::channel();
        let t = Instant::now();
        speaker.play(vec![tts::Sentence { id: i, text: sentences[1].into() }], move |e| {
            if let tts::SpeakerEvent::Started(_) = e {
                let _ = tx.send(t.elapsed());
            }
        });
        if let Ok(d) = rx.recv_timeout(std::time::Duration::from_secs(5)) {
            if i > 0 {
                lat.push(d.as_secs_f64() * 1e3);
            }
        }
        speaker.stop();
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    println!(
        "speaker play() to first sample sounding (warm, silent device run): median {:.1} ms, all {:?}",
        median(lat.clone()),
        lat.iter().map(|v| (v * 10.).round() / 10.).collect::<Vec<_>>()
    );
}
