# Rebuilding Paradee's engine (October 23–24, 2026)

Read aloud first ran the paradee-web-v2 bundle's own engine, **pdn** (136 kB of WebAssembly, published without source), under Wasmtime. Macklin asked to translate it to readable C and write our own engine: "don't stop until we reach the same speed as the WASM (or faster)". Our engine is `native/crates/tts/src/native`. It matches pdn's renders within the tolerance the bundle allows between pdn's own two builds and runs 3.6 times faster on Apple's matrix coprocessor (1.25 times faster on our own NEON kernel alone). The app no longer ships pdn or Wasmtime.

## Where the source is (and isn't)

The bundle came from a Reddit post, ["Making Kokoro TTS 50-100x faster without knowing how"](https://www.reddit.com/r/LocalLLaMA/comments/1xcuqor/making_kokoro_tts_50100x_faster_without_knowing/) (u/mesmerlord, the owner of mesmer.tools). The author says the work was mostly Claude Opus hill-climbing, and that everything is Apache-2.0 except eSpeak NG. pdn's C source is not public. Searched on October 24, 2026:

- [sahilmahendrakar/paradee](https://github.com/sahilmahendrakar/paradee) has Paradee-8M v1.0/v1.1 training and export, last pushed October 19, before v2. It has no pdn and no `web/misaki.js`, although the bundle's LICENSES.md names that file as coming from "the Paradee repository".
- mesmerlord's GitHub repositories, Hugging Face (only v1.0/v1.1) and mesmer.tools hold no engine source; `/paradee/v2/` and `MODEL_CARD.md` return 404.
- [akhenakh/pdg](https://github.com/akhenakh/pdg) (Apache-2.0, `f2180847`) is an independent Go engine for v2g, about 30× real time. It was useful as a cross-check, but none of its code is used.

## Reading the WebAssembly: what worked

- **WebAssembly to C.** `wasm2c` (wabt 1.0.42) turns `pdn.wasm` (65 functions) into 2.1 MB of C that compiles but cannot be read: every value goes through a virtual stack. `wasm2wat` gives 57,561 lines. REA (Ghidra) does not open WebAssembly. The exports named the pipeline: `pdn_text`, `pdn_dec_begin`, `pdn_dec_step`, `pdn_noise_ptr`/`len`, and `pdn_dbg`, which returns 13 internal buffer pointers.
- **The readable spec was the release ONNX graph.** `paradee_v2g_noint8.onnx` (mesmer.tools, SHA-256 `067ba764…3006`) has 1,684 nodes, and constant folding with onnxruntime (`ORT_ENABLE_BASIC`) leaves 775. pdn's MANIFEST.json says its weights were converted from that graph's training-time twin. Printed one node per line with shapes (`tools/reference/dump.py`), the whole network can be read in an hour.
- **The weight file**, decoded and checked tensor by tensor against the ONNX initializers (`tools/reference/pdnfile.py`). The layout is `PDN1`, a u32 header length, a JSON header with config and a tensor table, then one blob:
  - `f32`, `f16` and `i32` tensors are stored as is.
  - `q8` (6- or 8-bit grids) is one signed byte per code with an f16 scale per row.
  - `q4` is two signed (two's complement) nibbles per byte, low nibble first, with an f16 scale per row per 32 inputs.
  - Matrices are stored `[out][in]`, convolutions `[out][in][tap]`.

  Every network tensor equals its ONNX twin exactly. The only exception is the embedding rows the tokenizer never emits, which are stored as zeros.
  - The trunk norms' four vectors (`g, b, a, c`) reduce to `x·a + c`, and `n2` is the identity.
  - `h.Mt*`/`h.Mn*` are the band-to-bin interpolation matrices as two taps per row.
  - `h.fr2pi*` are bin frequencies, `h.sgn*` are all ones, and `dsp.w300.*` is the sine window and its squares.
- **A NumPy reference** (`tools/reference/ref.py`) runs the folded graph with the `.pdn` weights and pdn's parity noise. It matched pdn's deterministic renders on the first attempt: relative RMS 2.0e-4, 2.5e-4 and 1.0e-4 on `check.json`'s three sentences. pdn's noise buffers are N samples (unused by v2g), then `[2][76][4F+1]` and `[2][75][4F+1]`, each filled from k = 1.

## The network

With T phoneme tokens and F frames at 40 per second:

1. **Text encoder.** Embedding plus position, LayerNorm (eps 1e-12), 128→192, then three post-LN attention layers with shared weights (4 heads of 48, GELU FFN 384).
2. **Duration predictor.** 192→128, three ConvNeXt blocks (depthwise k5, dilations 1, 2, 4), LayerNorm, a fourth block, then 50 sigmoid logits summed. Durations are `max(1, floor(sum/speed + 0.5))`.
3. **Alignment.** Each frame gets its token's 128 features, three position features (position in the token, duration/10, 1/duration) and the sentence mean. That's 259 channels, taken to 96 by a 1×1 conv, then four ConvNeXt blocks (k3, dilations 1–8).
4. **F0 and noise predictor.** Three residual blocks (LayerNorm, LeakyReLU 0.2, conv k3); the second upsamples ×2 with a depthwise transposed conv and a repeated 1×1 shortcut. 1×1 projections give F0 (×100, Hz) and the noise curve at 2F. Stride-2 k3 convs take both back to F.
5. **Trunk.** ASR features (192→384 GELU→512) gathered to frames, plus F0 and noise: 514 channels. An encoder residual block goes to 128 channels. Three decoder blocks each take [x, ASR residual (512→64), F0, noise] = 194 channels. A fourth block upsamples to 2F at 64 channels. Every block uses a fixed affine norm, LeakyReLU, two k3 convs and a 1×1 shortcut, scaled by 1/√2.
6. **Head (2F frames).** Conv k7 64→160, LayerNorm, four ConvNeXt blocks (k7, ×γ), LayerNorm, then 160→642. That is two STFT frames of 321 rows each: 4×80 bands (log magnitude, filter real part, filter imaginary part, noise gain) plus a delay value.
7. **DSP.**
   - Harmonic source: a closed-form sine bank, `0.1·sin(Kθ)·sin((K+1)θ)/sin θ`, K harmonics below 11 kHz. The phase is linear within each half-frame-offset frame, and K is taken from the sample's own frame.
   - Analysis: a 300-point STFT, hop 150, sine window, reflect-padded.
   - Per bin: `H = mag·(re + i·im)/|re + i·im|·e^{iω·tanh(d)/2/max(F0, 60)}`, plus Gaussian noise × gain × √150 (√300 at DC and Nyquist, real part only).
   - Synthesis: inverse STFT overlap-add, normalized by sin² + cos², with the first hop dropped.
   - The graph writes the 300-point transforms as radix-2 even/odd 150-point DFT matrices.

## Our engine

- **Layout and matrix products.** Activations are time-major `[t][c]`. A dense k-tap convolution reads overlapping rows, so im2col costs no copy. Matrix products go to Accelerate's `cblas_sgemm` on one thread (`BLASSetThreading`, about 1 TFLOP/s on these shapes) on macOS, else to a 6×16 NEON micro-kernel (24 accumulators, FMA by lane; portable code off aarch64).
- **Element-wise kernels.** GELU uses a branch-free rational erf (|error| < 4e-7) with a reciprocal estimate refined by Newton steps. LayerNorm and the depthwise convolutions use NEON.
- **DSP.** One real 300-point FFT each way per frame (a 150-point complex Stockham FFT, radices 5·5·3·2), four frames per SIMD lane group. Branch-free `exp` and `sincos`.
- **Noise.** Rows of a 2048×64 table of standard normals, chosen by xoshiro128+, as the ONNX graph draws its noise. pdn's parity noise is available for comparison.

## Results

On `check.json`'s three sentences (16.2 s of audio), one thread, M3 Max (`cargo run --release -p tts --features pdn-wasm --example bench`):

| | × real time | ms per round |
|---|---|---|
| pdn (WebAssembly, int8, relaxed SIMD, Wasmtime) | 231 | 69.5 |
| ours, NEON kernel | 290 | 55.4 |
| ours, Accelerate | 844 | 18.9 |

The Accelerate round splits as text 4.8 ms, trunk 3.2, head 4.3, DSP 7.2. Our first build ran at 139×. The steps after that:

| Change | × real time |
|---|---|
| Branch-free GELU | 178 |
| FFT DSP | 226 |
| Attention as matrix products | 246 |
| Accelerate | 558 |
| Four-lane DSP | 673 |
| NEON LayerNorm and GELU | 844 |

Accuracy, with pdn's parity noise (`cargo test -p tts --features pdn-wasm`):
- Ours differs from pdn's SIMD128 fp32 renders by 2.7e-4 to 6.6e-4 relative RMS, against a bar of 1e-3.
- pdn's own relaxed build differs from its SIMD128 build by 3.4e-4, 7.4e-4 and 3.6e-4.
- pdn's int8 mode, which the app used, differs from its fp32 by 13–15%.

The high bins' phase, ω·delay with ω up to 75,000 rad/s, amplifies any 1e-6 difference in the delay. That is why every pair of implementations differs at this level.

## Not done

- pdn streams the text side and the trunk. Ours computes a sentence whole and hands it out in pieces; a 4 s sentence takes about 5 ms.
- int8 numerics. They aren't needed for speed, and they cost accuracy.
- A tuned kernel for x86. The portable code runs there.
