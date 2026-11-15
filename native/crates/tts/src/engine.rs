//! pdn, Paradee's own engine (`engine/pdn.mjs` in the bundle), for
//! comparing ours against it (feature `pdn-wasm`; the app uses
//! [`crate::native`]): one
//! WebAssembly module that imports nothing, run here by Wasmtime, and one
//! `.pdn` weight file. Phoneme ids in, 24 kHz mono audio out, a sentence at
//! a time, streamed in chunks as the decoder makes them.

use wasmtime::{Config, Engine as Runtime, Instance, Memory, Module, OptLevel, Store, Val, ValType};

pub use crate::native::{Error, SAMPLE_RATE, V2G};

const WASM: &[u8] = include_bytes!("../assets/pdn.wasm");
const WASM_RELAXED: &[u8] = include_bytes!("../assets/pdn_r.wasm");

impl From<wasmtime::Error> for Error {
    fn from(error: wasmtime::Error) -> Error {
        Error(format!("{error:#}"))
    }
}

fn error(message: impl Into<String>) -> Error {
    Error(message.into())
}

/// `DT` in pdn.mjs: tensor storage types.
fn dtype(name: &str) -> Option<i32> {
    Some(match name {
        "f32" => 0,
        "f16" => 1,
        "q8" => 2,
        "q4" => 3,
        "i32" => 4,
        "q6" => 5,
        _ => return None,
    })
}

pub struct Engine {
    store: Store<()>,
    instance: Instance,
    memory: Memory,
    ids: u32,
    /// Most phoneme ids (with the `$` ends) one call takes.
    pub max_ids: usize,
    seed: i64,
    /// The relaxed-SIMD build (fused multiply-adds, int8 dot products).
    pub relaxed: bool,
}

impl Engine {
    /// Compiles the engine and loads `pdn` (a `.pdn` file's bytes), with
    /// int8 numerics as the int8 release files compute.
    pub fn new(pdn: &[u8]) -> Result<Engine, Error> {
        Engine::with(pdn, true, true)
    }

    pub fn with(pdn: &[u8], relaxed: bool, int8: bool) -> Result<Engine, Error> {
        let mut config = Config::new();
        config.cranelift_opt_level(OptLevel::Speed).wasm_simd(true).wasm_relaxed_simd(relaxed);
        let runtime = Runtime::new(&config)?;
        let (module, relaxed) = match relaxed.then(|| Module::new(&runtime, WASM_RELAXED)) {
            Some(Ok(module)) => (module, true),
            _ => (Module::new(&runtime, WASM)?, false),
        };
        let mut store = Store::new(&runtime, ());
        let instance = Instance::new(&mut store, &module, &[])?;
        let memory = instance.get_memory(&mut store, "memory").ok_or_else(|| error("pdn.wasm has no memory"))?;
        let mut engine = Engine { store, instance, memory, ids: 0, max_ids: 0, seed: 1, relaxed };
        engine.load(pdn, int8)?;
        Ok(engine)
    }

    /// Calls export `name`, converting each argument to its parameter's
    /// type; the first result as an integer (or 0).
    fn call(&mut self, name: &str, args: &[f64]) -> Result<i64, Error> {
        let func = self.instance.get_func(&mut self.store, name).ok_or_else(|| error(format!("pdn.wasm has no {name}")))?;
        let ty = func.ty(&self.store);
        let params: Vec<Val> = ty
            .params()
            .zip(args)
            .map(|(ty, &value)| match ty {
                ValType::I32 => Val::I32(value as i32),
                ValType::I64 => Val::I64(value as i64),
                ValType::F32 => Val::F32((value as f32).to_bits()),
                ValType::F64 => Val::F64(value.to_bits()),
                _ => Val::I32(0),
            })
            .collect();
        let mut results = vec![Val::I32(0); ty.results().len()];
        func.call(&mut self.store, &params, &mut results)?;
        Ok(match results.first() {
            Some(Val::I32(value)) => *value as u32 as i64,
            Some(Val::I64(value)) => *value,
            Some(Val::F32(bits)) => f32::from_bits(*bits) as i64,
            Some(Val::F64(bits)) => f64::from_bits(*bits) as i64,
            _ => 0,
        })
    }

    fn alloc(&mut self, bytes: usize) -> Result<u32, Error> {
        Ok(self.call("pdn_alloc", &[bytes as f64])? as u32)
    }

    fn put(&mut self, bytes: &[u8]) -> Result<u32, Error> {
        let at = self.alloc(bytes.len())?;
        self.memory.write(&mut self.store, at as usize, bytes).map_err(|e| error(e.to_string()))?;
        Ok(at)
    }

    /// `createEngine`'s set-up: the weights, the tensor table and the
    /// configuration into the engine's memory, then `pdn_init`.
    fn load(&mut self, pdn: &[u8], int8: bool) -> Result<(), Error> {
        if pdn.len() < 8 || &pdn[..4] != b"PDN1" {
            return Err(error("not a .pdn file"));
        }
        let n = u32::from_le_bytes(pdn[4..8].try_into().unwrap()) as usize;
        let header: serde_json::Value =
            serde_json::from_slice(pdn.get(8..8 + n).ok_or_else(|| error("short .pdn header"))?).map_err(|e| error(e.to_string()))?;
        let blob = &pdn[8 + n..];
        let cfg = &header["cfg"];
        let tensors = header["tensors"].as_array().ok_or_else(|| error(".pdn without tensors"))?;
        let blob_at = self.put(blob)?;
        let int = |value: &serde_json::Value| value.as_i64().unwrap_or(0) as i32;
        let mut desc = vec![0u8; 64 * tensors.len()];
        for (index, t) in tensors.iter().enumerate() {
            let o = 64 * index;
            let name = t["name"].as_str().unwrap_or("").as_bytes();
            let len = name.len().min(23);
            desc[o..o + len].copy_from_slice(&name[..len]);
            let numel: i32 = match t["shape"].as_array() {
                Some(shape) => shape.iter().map(int).product(),
                None => int(&t["rows"]) * int(&t["cols"]),
            };
            let (rows, cols) = if t["rows"].as_i64().is_some_and(|r| r != 0) { (int(&t["rows"]), int(&t["cols"])) } else { (1, numel) };
            let kind = dtype(t["dtype"].as_str().unwrap_or("")).ok_or_else(|| error(format!("unknown tensor type {}", t["dtype"])))?;
            let fields = [kind, rows, cols, int(&t["off"]), int(&t["bits"]), int(&t["group"]), int(&t["ngroups"]), int(&t["soff"]), numel];
            for (k, value) in fields.into_iter().enumerate() {
                desc[o + 24 + 4 * k..o + 28 + 4 * k].copy_from_slice(&value.to_le_bytes());
            }
        }
        let desc_at = self.put(&desc)?;
        // icfg zero-padded: trailing flags are absent in older files.
        let mut icfg: Vec<i32> = cfg["icfg"].as_array().map(|a| a.iter().map(int).collect()).unwrap_or_default();
        icfg.extend([0; 8]);
        let icfg: Vec<u8> = icfg.iter().flat_map(|v| v.to_le_bytes()).collect();
        let fcfg: Vec<u8> = cfg["fcfg"]
            .as_array()
            .map(|a| a.iter().flat_map(|v| (v.as_f64().unwrap_or(0.) as f32).to_le_bytes()).collect())
            .unwrap_or_default();
        let icfg_at = self.put(&icfg)?;
        let fcfg_at = self.put(&fcfg)?;
        self.max_ids = cfg["text"]["max_pos"].as_u64().unwrap_or(512) as usize;
        // The input buffer, below the per-call arena mark.
        self.ids = self.alloc(4 * self.max_ids)?;
        let missing = self.call("pdn_init", &[blob_at as f64, desc_at as f64, tensors.len() as f64, icfg_at as f64, fcfg_at as f64])?;
        if missing != 0 {
            return Err(error(format!("pdn_init: {missing} tensors missing")));
        }
        if int8 {
            self.call("pdn_set_int8", &[1.])?;
        }
        Ok(())
    }

    fn write_ids(&mut self, ids: &[i32]) -> Result<(), Error> {
        if ids.len() > self.max_ids {
            return Err(error(format!("at most {} phonemes per call", self.max_ids)));
        }
        let bytes: Vec<u8> = ids.iter().flat_map(|v| v.to_le_bytes()).collect();
        let at = self.ids as usize;
        self.memory.write(&mut self.store, at, &bytes).map_err(|e| error(e.to_string()))
    }

    fn wave(&mut self, from: usize, to: usize) -> Result<Vec<f32>, Error> {
        let base = self.call("pdn_wave", &[])? as usize;
        let mut bytes = vec![0u8; 4 * (to - from)];
        self.memory.read(&self.store, base + 4 * from, &mut bytes).map_err(|e| error(e.to_string()))?;
        Ok(bytes.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect())
    }

    /// One sentence's ids, streamed: the text side and trunk run first,
    /// then the head and DSP in chunks of `first`, then `chunk` 80-fps
    /// frames. `each` gets the pieces in order and returns false to stop.
    pub fn stream(
        &mut self,
        ids: &[i32],
        speed: f32,
        first: usize,
        chunk: usize,
        mut each: impl FnMut(Vec<f32>) -> bool,
    ) -> Result<(), Error> {
        self.write_ids(ids)?;
        let seed = self.seed;
        self.seed += 1;
        self.call("pdn_noise_mode", &[0., seed as f64])?;
        self.call("pdn_text", &[self.ids as f64, ids.len() as f64, speed as f64])?;
        let total = self.call("pdn_dec_begin", &[])? as usize;
        let (mut done, mut frames) = (0, first);
        while done < total {
            let got = self.call("pdn_dec_step", &[frames as f64])? as usize;
            frames = chunk;
            if got > done {
                let piece = self.wave(done, got)?;
                done = got;
                if !each(piece) {
                    break;
                }
            } else {
                // No progress: never expected, but never a busy loop.
                break;
            }
        }
        Ok(())
    }

    /// One sentence whole.
    pub fn synth(&mut self, ids: &[i32], speed: f32) -> Result<Vec<f32>, Error> {
        let mut out = Vec::new();
        self.stream(ids, speed, 16, 40, |piece| {
            out.extend(piece);
            true
        })?;
        Ok(out)
    }

    /// `synthDet`: the deterministic parity noise d(k) = 1.3 sin(0.7311 k)
    /// in place of the generator's, for comparing renders byte for byte.
    pub fn synth_deterministic(&mut self, ids: &[i32], speed: f32) -> Result<Vec<f32>, Error> {
        self.write_ids(ids)?;
        let seed = self.seed;
        self.seed += 1;
        self.call("pdn_noise_mode", &[1., seed as f64])?;
        self.call("pdn_text", &[self.ids as f64, ids.len() as f64, speed as f64])?;
        for index in 0..4 {
            let n = self.call("pdn_noise_len", &[index as f64])? as usize;
            if n == 0 {
                continue;
            }
            let at = self.call("pdn_noise_ptr", &[index as f64])? as usize;
            let noise: Vec<u8> = (0..n).flat_map(|k| ((1.3 * (0.7311 * (k + 1) as f64).sin()) as f32).to_le_bytes()).collect();
            self.memory.write(&mut self.store, at, &noise).map_err(|e| error(e.to_string()))?;
        }
        let samples = self.call("pdn_decode", &[])? as usize;
        self.wave(0, samples)
    }
}
