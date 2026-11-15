//! Sings phonemes on a pitch pattern and measures the result: the check
//! behind Learn's `pitch-listen` (docs/learn-language-courses.md, Phase 4).
//!
//! `cargo run --release -p tts --example pitch_shape -- <out.wav> <groups> <levels>`
//! where `groups` are phoneme groups separated by `.` ("ta.be.ɾɯ.ga") and
//! `levels` one H or L per group ("LHLL"). Prints each group's sung and
//! measured F0, so a pattern is checked by numbers, not by ear.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (out, groups, levels) = (&args[1], &args[2], &args[3]);
    let groups: Vec<&str> = groups.split('.').collect();
    let high: Vec<bool> = levels.chars().map(|c| c == 'H').collect();
    let tokenizer = tts::text::Tokenizer::new();
    let mut engine = tts::native::v2g().unwrap();
    let text: String = groups.concat();
    let ids = tokenizer.ids(&text);
    // Which group each id belongs to ($ at both ends: none).
    let mut owner = vec![usize::MAX];
    for (g, group) in groups.iter().enumerate() {
        owner.extend(std::iter::repeat_n(g, tokenizer.ids(group).len() - 2));
    }
    owner.push(usize::MAX);
    assert_eq!(owner.len(), ids.len());
    let (low_hz, high_hz) = (190., 255.);
    let mut spans = Vec::new();
    let audio = engine
        .synth_tuned(&ids, 0.9, |durations, f0| {
            let mut target = Vec::with_capacity(f0.len());
            let mut at = 0;
            for (i, &d) in durations.iter().enumerate() {
                let g = owner[i];
                let hz = if g == usize::MAX {
                    low_hz
                } else if high[g] {
                    high_hz
                } else {
                    low_hz
                };
                if g != usize::MAX {
                    spans.push((g, at, at + d));
                }
                at += d;
                target.extend(std::iter::repeat_n(hz, 2 * d));
            }
            // Glide: a moving average over 40 ms.
            let k = 6;
            (0..target.len())
                .map(|i| {
                    let (a, b) = (i.saturating_sub(k), (i + k + 1).min(target.len()));
                    let mean = target[a..b].iter().sum::<f32>() / (b - a) as f32;
                    if f0[i] < 40. { f0[i] } else { mean }
                })
                .collect()
        })
        .unwrap();
    write_wav(out, &audio);
    for (g, group) in groups.iter().enumerate() {
        let frames: Vec<(usize, usize)> = spans.iter().filter(|s| s.0 == g).map(|s| (s.1, s.2)).collect();
        let (a, b) = (frames.first().unwrap().0, frames.last().unwrap().1);
        let measured = pitch(&audio[a * 600..(b * 600).min(audio.len())]);
        eprintln!("{group}: frames {a}..{b} of {} samples", audio.len());
        println!(
            "{group}\t{}\tsung {:.0} Hz\tmeasured {:.0} Hz",
            if high[g] { "H" } else { "L" },
            if high[g] { high_hz } else { low_hz },
            measured
        );
    }
}

/// The median F0 of 30 ms windows (autocorrelation, 80–500 Hz).
fn pitch(samples: &[f32]) -> f32 {
    let mut found = Vec::new();
    for w in samples.windows(720).step_by(240) {
        let energy: f32 = w.iter().map(|v| v * v).sum();
        if energy < 1e-3 {
            continue;
        }
        let (mut best, mut lag) = (0f32, 0);
        for l in 48..300 {
            let r: f32 = w[..720 - l].iter().zip(&w[l..]).map(|(a, b)| a * b).sum();
            if r > best {
                (best, lag) = (r, l);
            }
        }
        if lag > 0 && best > 0.3 * energy {
            found.push(24000. / lag as f32);
        }
    }
    found.sort_by(f32::total_cmp);
    found.get(found.len() / 2).copied().unwrap_or(0.)
}

fn write_wav(path: &str, samples: &[f32]) {
    let mut bytes = Vec::new();
    let data = samples.len() * 2;
    bytes.extend(b"RIFF");
    bytes.extend(((36 + data) as u32).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(24000u32.to_le_bytes());
    bytes.extend(48000u32.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend((data as u32).to_le_bytes());
    for s in samples {
        bytes.extend(((s.clamp(-1., 1.) * 32767.) as i16).to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}
