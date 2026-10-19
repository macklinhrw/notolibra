//! The soft two-note chime of `src/notifications/sound.ts`, synthesized as
//! the Web Audio graph does: G5 then D6 (a rising fifth), each a sine with a
//! little of its octave and twelfth, a 15 ms exponential attack and a long
//! exponential fade, through a 2.6 kHz low-pass, at the setting's gain on a
//! curve (`chimeGain`). Rendered once per volume into a WAV in memory.

const RATE: u32 = 44_100;

/// The chime as 16-bit mono PCM WAV bytes, at `level` (0–100).
pub fn wav(level: f64) -> Vec<u8> {
    let gain = organize::notify::chime_gain(level);
    let length = (RATE as f64 * 1.65) as usize;
    let mut samples = vec![0f64; length];
    let start = 0.02;
    for (frequency, at, duration) in [(783.99, start, 1.2), (1174.66, start + 0.13, 1.4)] {
        for (ratio, level) in [(1., 1.), (2., 0.16), (3., 0.04)] {
            let fade = duration / ratio;
            let stop = at + duration + 0.05;
            for (i, sample) in samples.iter_mut().enumerate() {
                let t = i as f64 / RATE as f64;
                if t < at || t > stop {
                    continue;
                }
                let since = t - at;
                // setValueAtTime(0.0001) → exponentialRamp to `level` in 15 ms → to 0.0001 at `fade`.
                let envelope = if since < 0.015 {
                    0.0001 * (level / 0.0001f64).powf(since / 0.015)
                } else if since < fade {
                    level * (0.0001 / level).powf((since - 0.015) / (fade - 0.015))
                } else {
                    0.0001
                };
                *sample += envelope * (2. * std::f64::consts::PI * frequency * ratio * since).sin();
            }
        }
    }
    // A one-pole low-pass at 2.6 kHz, twice (about the biquad's slope).
    let alpha = {
        let dt = 1. / RATE as f64;
        let rc = 1. / (2. * std::f64::consts::PI * 2600.);
        dt / (rc + dt)
    };
    for _ in 0..2 {
        let mut last = 0.;
        for sample in samples.iter_mut() {
            last += alpha * (*sample - last);
            *sample = last;
        }
    }
    let mut out = Vec::with_capacity(44 + length * 2);
    let data = (length * 2) as u32;
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    for sample in samples {
        let value = (sample * gain * i16::MAX as f64).clamp(i16::MIN as f64, i16::MAX as f64) as i16;
        out.extend(value.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn renders_a_quiet_wav() {
        let bytes = super::wav(60.);
        assert_eq!(&bytes[..4], b"RIFF");
        let peak = bytes[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs()).max().unwrap();
        assert!(peak > 500 && peak < 8000, "{peak}");
        assert!(super::wav(0.)[44..].iter().all(|b| *b == 0));
    }
}
