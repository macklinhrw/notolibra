//! Text to speech on the device: Paradee v2g's voice (Apache-2.0, derived
//! from Paradee-8M v1.1 by Sahil Mahendrakar and Kokoro-82M by hexgrad) on
//! our own engine, native Rust. Nothing leaves the machine.
//!
//! - [`text`]: sentences, the model's window and token ids (no voice
//!   needed; the reader splits book text with it).
//! - [`phonemes`]: misaki-lite, misaki's American-English G2P.
//! - [`native`]: the engine: phoneme ids to 24 kHz audio.
//! - [`engine`] (feature `pdn-wasm`, for tests and benchmarks): the
//!   bundle's own WebAssembly engine, pdn, run by Wasmtime.
//! - [`speaker`]: a queue of sentences synthesized ahead and played, with
//!   an event as each begins.

pub mod text;

#[cfg(feature = "pdn-wasm")]
pub mod engine;
#[cfg(feature = "voice")]
pub mod native;
#[cfg(feature = "voice")]
pub mod phonemes;
#[cfg(feature = "voice")]
pub mod speaker;

#[cfg(feature = "voice")]
pub use speaker::{Sentence, Speaker, SpeakerEvent};

/// Phonemes, ids and the engine together: text in, audio out.
#[cfg(feature = "voice")]
pub struct Voice {
    pub engine: native::Engine,
    pub phonemizer: phonemes::Phonemizer,
    pub tokenizer: text::Tokenizer,
}

#[cfg(feature = "voice")]
impl Voice {
    /// The v2g voice (reading the weights and the lexicons).
    pub fn load() -> Result<Voice, native::Error> {
        let started = std::time::Instant::now();
        let lexicons = std::thread::spawn(phonemes::Phonemizer::new);
        let engine = native::v2g()?;
        let phonemizer = lexicons.join().map_err(|_| native::Error("the lexicons failed to load".into()))?;
        log::info!("tts: v2g loaded in {:.0} ms", started.elapsed().as_secs_f64() * 1e3);
        Ok(Voice { engine, phonemizer, tokenizer: text::Tokenizer::new() })
    }

    /// A sentence's id sequences, each within the model's window.
    pub fn ids(&self, sentence: &str) -> Vec<Vec<i32>> {
        let phonemes = self.phonemizer.phonemize(sentence);
        text::split_phonemes(&phonemes).iter().map(|p| self.tokenizer.ids(p)).filter(|ids| ids.len() > 2).collect()
    }

    /// Text whole, sentence after sentence (for tests and tools).
    pub fn synth(&mut self, text: &str, speed: f32) -> Result<Vec<f32>, native::Error> {
        let mut out = Vec::new();
        for sentence in text::split_sentences(text) {
            for ids in self.ids(&sentence) {
                out.extend(self.engine.synth(&ids, speed)?);
            }
        }
        Ok(out)
    }
}
