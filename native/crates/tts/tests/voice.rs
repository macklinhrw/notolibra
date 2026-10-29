//! The voice as the app uses it: misaki-lite's phonemes and ids for the
//! bundle's check sentences equal real misaki's (`check.json`), sentences
//! become audio, and the speaker plays through the output device.

fn check() -> serde_json::Value {
    serde_json::from_str(include_str!("../assets/check.json")).unwrap()
}

fn ids(value: &serde_json::Value) -> Vec<i32> {
    value.as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i32).collect()
}

#[test]
fn phonemes_and_ids_match_misaki() {
    let check = check();
    let phonemizer = tts::phonemes::Phonemizer::new();
    let tokenizer = tts::text::Tokenizer::new();
    for (i, text) in check["texts"].as_array().unwrap().iter().enumerate() {
        let ps = phonemizer.phonemize(text.as_str().unwrap());
        assert_eq!(ps, check["phonemes"][i].as_str().unwrap(), "{text}");
        assert_eq!(tokenizer.ids(&ps), ids(&check["ids"][i]));
    }
}

#[test]
fn sentences_become_speech_in_pieces() {
    let mut voice = tts::Voice::load().unwrap();
    let started = std::time::Instant::now();
    let audio = voice.synth("The quick brown fox jumps over the lazy dog. Lucilius wrote to Seneca.", 1.).unwrap();
    let seconds = audio.len() as f64 / 24_000.;
    let took = started.elapsed().as_secs_f64();
    eprintln!("{seconds:.1} s of audio in {:.0} ms ({:.0}x real time, phonemes included)", took * 1e3, seconds / took);
    assert!(seconds > 3. && seconds < 10.);
    let rms = (audio.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / audio.len() as f64).sqrt();
    assert!(rms > 0.01, "rms {rms}");
    let mut chunks = 0;
    let ids = voice.ids("Streaming comes in pieces.").remove(0);
    voice
        .engine
        .stream(&ids, 1., 16, 40, |_| {
            chunks += 1;
            true
        })
        .unwrap();
    assert!(chunks > 1);
}

/// The real output device opens and plays (silence: a sentence with nothing
/// to say still gets its turn), and the events come in order.
#[test]
fn the_speaker_plays_through_the_output_device() {
    let speaker = tts::Speaker::new();
    let (sender, receiver) = std::sync::mpsc::channel();
    speaker.play(vec![tts::Sentence { id: 7, text: "…".into() }], move |event| {
        let _ = sender.send(event);
    });
    let mut events = Vec::new();
    while let Ok(event) = receiver.recv_timeout(std::time::Duration::from_secs(10)) {
        let done = matches!(event, tts::SpeakerEvent::Finished | tts::SpeakerEvent::Failed(_));
        events.push(event);
        if done {
            break;
        }
    }
    assert_eq!(events, [tts::SpeakerEvent::Loading, tts::SpeakerEvent::Started(7), tts::SpeakerEvent::Finished]);
}
