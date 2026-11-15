//! Text embeddings on the device: a GGUF embedding model run by the
//! vendored llama.cpp (Metal), through `src/shim.c`.
//!
//! - [`Model`]: the models we support, each with the prompts its card
//!   recommends for search queries and documents, and its pooling.
//! - [`LoadedModel`]: a model file in memory (Metal), shared by contexts.
//! - [`Embedder`]: one context on a loaded model. It tokenizes, cuts each text to
//!   [`Embedder::max_tokens`] (keeping the final token, which last-token
//!   pooling reads), packs texts into batches, and returns L2-normalized
//!   vectors. Use it from one thread at a time.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::Path;
use std::sync::Arc;

/// llama.cpp's revision, from `native/vendor/llama-cpp/VERSION`.
pub const LLAMA_CPP_REVISION: &str = env!("LLAMA_CPP_REVISION");

unsafe extern "C" {
    fn nl_load(path: *const c_char, gpu: c_int) -> *mut c_void;
    fn nl_unload(model: *mut c_void);
    fn nl_open(model: *mut c_void, pooling: c_int, n_batch: c_int, n_seq: c_int) -> *mut c_void;
    fn nl_dim(e: *const c_void) -> c_int;
    fn nl_tokenize(e: *const c_void, text: *const c_char, len: c_int, tokens: *mut i32, max: c_int) -> c_int;
    fn nl_embed(e: *mut c_void, tokens: *const i32, lens: *const i32, n: c_int, out: *mut f32) -> c_int;
    fn nl_close(e: *mut c_void);
}

/// An embedding model we know how to prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Model {
    /// Google's EmbeddingGemma 2 (October 2026, Apache-2.0): 270M text
    /// parameters, 768 dimensions (Matryoshka: 512, 256, 128), mean pooling.
    EmbeddingGemma2,
    /// Qwen3-Embedding-0.6B (June 2025, Apache-2.0): 1024 dimensions,
    /// last-token pooling, an instruction on the query side only.
    Qwen3Embedding06B,
}

impl Model {
    pub const ALL: [Model; 2] = [Model::EmbeddingGemma2, Model::Qwen3Embedding06B];

    /// A stable name, used in store file names.
    pub fn id(self) -> &'static str {
        match self {
            Model::EmbeddingGemma2 => "embeddinggemma-2-q8",
            Model::Qwen3Embedding06B => "qwen3-embedding-0.6b-q8",
        }
    }

    /// The GGUF file's name and where it is published.
    pub fn file(self) -> &'static str {
        match self {
            Model::EmbeddingGemma2 => "embeddinggemma-2-Q8_0.gguf",
            Model::Qwen3Embedding06B => "Qwen3-Embedding-0.6B-Q8_0.gguf",
        }
    }

    pub fn url(self) -> &'static str {
        match self {
            Model::EmbeddingGemma2 => "https://huggingface.co/ggml-org/embeddinggemma-2-GGUF/resolve/main/embeddinggemma-2-Q8_0.gguf",
            Model::Qwen3Embedding06B => "https://huggingface.co/Qwen/Qwen3-Embedding-0.6B-GGUF/resolve/main/Qwen3-Embedding-0.6B-Q8_0.gguf",
        }
    }

    /// The dimensions kept: EmbeddingGemma 2's first 512 of 768 (trained
    /// for it, Matryoshka); on the vault's test set they rank as well as
    /// all 768 (docs/vault-embeddings.md) for two thirds of the storage.
    pub fn dims(self) -> usize {
        match self {
            Model::EmbeddingGemma2 => 512,
            Model::Qwen3Embedding06B => 1024,
        }
    }

    /// llama.cpp's pooling type, or -1 for the model's own.
    fn pooling(self) -> c_int {
        match self {
            Model::EmbeddingGemma2 => -1,
            Model::Qwen3Embedding06B => 3,
        }
    }

    /// A search query as the model card prompts it.
    pub fn query(self, query: &str) -> String {
        match self {
            Model::EmbeddingGemma2 => format!("task: search result | query: {query}"),
            Model::Qwen3Embedding06B => {
                format!("Instruct: Given a search query, retrieve relevant passages from the user's personal notes\nQuery:{query}")
            }
        }
    }

    /// A passage of a note titled `title`, as the model card prompts it.
    pub fn document(self, title: &str, text: &str) -> String {
        match self {
            Model::EmbeddingGemma2 => format!("title: {} | text: {text}", if title.is_empty() { "none" } else { title }),
            Model::Qwen3Embedding06B => format!("{title}\n{text}"),
        }
    }
}

/// A model file loaded once and shared by [`Embedder`]s (llama.cpp's
/// models may be used by several contexts, each on its own thread).
pub struct LoadedModel {
    raw: *mut c_void,
    model: Model,
}

unsafe impl Send for LoadedModel {}
unsafe impl Sync for LoadedModel {}

impl LoadedModel {
    /// Loads `path` (a GGUF of `model`), on Metal when `gpu`. The first
    /// load in a process also compiles llama.cpp's Metal shaders (about 7 s
    /// on an M3 Max); do it off the UI thread.
    pub fn load(model: Model, path: &Path, gpu: bool) -> Result<Arc<LoadedModel>, String> {
        let c = CString::new(path.to_string_lossy().as_bytes()).map_err(|_| "the model path has a NUL byte".to_owned())?;
        let raw = unsafe { nl_load(c.as_ptr(), gpu as c_int) };
        if raw.is_null() {
            return Err(format!("llama.cpp couldn't load {}", path.display()));
        }
        Ok(Arc::new(LoadedModel { raw, model }))
    }

    pub fn model(&self) -> Model {
        self.model
    }

    /// A context for embedding: batches of up to `n_batch` tokens and
    /// `n_seq` texts.
    pub fn embedder(self: &Arc<Self>, n_batch: usize, n_seq: usize) -> Result<Embedder, String> {
        let raw = unsafe { nl_open(self.raw, self.model.pooling(), n_batch as c_int, n_seq as c_int) };
        if raw.is_null() {
            return Err(format!("llama.cpp couldn't make an embedding context for {}", self.model.id()));
        }
        let full = unsafe { nl_dim(raw) } as usize;
        Ok(Embedder {
            raw,
            loaded: self.clone(),
            model: self.model,
            full,
            dim: self.model.dims().min(full),
            n_batch,
            n_seq,
            max_tokens: 1024.min(n_batch),
        })
    }
}

impl Drop for LoadedModel {
    fn drop(&mut self) {
        unsafe { nl_unload(self.raw) }
    }
}

/// One context on a loaded model (see the module documentation).
pub struct Embedder {
    raw: *mut c_void,
    // Keeps the model alive while the context uses it.
    #[allow(dead_code)]
    loaded: Arc<LoadedModel>,
    model: Model,
    /// The model's output size, and the size kept ([`Model::dims`]).
    full: usize,
    dim: usize,
    n_batch: usize,
    n_seq: usize,
    max_tokens: usize,
}

// The context is used by one thread at a time (`&mut self`).
unsafe impl Send for Embedder {}

impl Embedder {
    /// Loads a model and one context on it with room for 8,192 tokens.
    pub fn open(model: Model, path: &Path, gpu: bool) -> Result<Embedder, String> {
        LoadedModel::load(model, path, gpu)?.embedder(8192, 64)
    }

    pub fn model(&self) -> Model {
        self.model
    }

    /// The vectors' size ([`Model::dims`]).
    pub fn dim(&self) -> usize {
        self.dim
    }

    /// The longest text embedded whole, in tokens; longer ones are cut.
    pub fn max_tokens(&self) -> usize {
        self.max_tokens
    }

    /// A text's tokens, cut to `max_tokens` with its last token kept.
    pub fn tokens(&self, text: &str) -> Vec<i32> {
        let mut tokens = vec![0i32; text.len() + 16];
        let mut n = unsafe { nl_tokenize(self.raw, text.as_ptr().cast(), text.len() as c_int, tokens.as_mut_ptr(), tokens.len() as c_int) };
        if n < 0 {
            tokens.resize((-n) as usize, 0);
            n = unsafe { nl_tokenize(self.raw, text.as_ptr().cast(), text.len() as c_int, tokens.as_mut_ptr(), tokens.len() as c_int) };
        }
        tokens.truncate(n.max(0) as usize);
        if tokens.len() > self.max_tokens {
            let last = *tokens.last().unwrap();
            tokens.truncate(self.max_tokens - 1);
            tokens.push(last);
        }
        tokens
    }

    /// Embeds texts as given (already prompted), one unit vector each.
    pub fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        let tokens: Vec<Vec<i32>> = texts.iter().map(|t| self.tokens(t)).collect();
        self.embed_tokens(&tokens)
    }

    /// Embeds tokenized texts ([`Embedder::tokens`]), packing as many in a
    /// batch as fit.
    pub fn embed_tokens(&mut self, tokens: &[Vec<i32>]) -> Result<Vec<Vec<f32>>, String> {
        let mut out = vec![Vec::new(); tokens.len()];
        let mut start = 0;
        while start < tokens.len() {
            let (mut end, mut total) = (start, 0);
            while end < tokens.len() && end - start < self.n_seq && total + tokens[end].len().max(1) <= self.n_batch {
                total += tokens[end].len().max(1);
                end += 1;
            }
            let packed: Vec<i32> = tokens[start..end].iter().flat_map(|t| if t.is_empty() { vec![0] } else { t.clone() }).collect();
            let lens: Vec<i32> = tokens[start..end].iter().map(|t| t.len().max(1) as i32).collect();
            let mut vectors = vec![0f32; lens.len() * self.full];
            let rc = unsafe { nl_embed(self.raw, packed.as_ptr(), lens.as_ptr(), lens.len() as c_int, vectors.as_mut_ptr()) };
            if rc != 0 {
                return Err(format!("llama.cpp failed to embed a batch ({rc})"));
            }
            for (i, chunk) in vectors.chunks(self.full).enumerate() {
                // The first `dim` values, made a unit vector again.
                let kept = &chunk[..self.dim];
                let norm = kept.iter().map(|x| x * x).sum::<f32>().sqrt().max(f32::MIN_POSITIVE);
                out[start + i] = kept.iter().map(|x| x / norm).collect();
            }
            start = end;
        }
        Ok(out)
    }
}

impl Drop for Embedder {
    fn drop(&mut self) {
        unsafe { nl_close(self.raw) }
    }
}

/// The dot product of two unit vectors (their cosine).
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
