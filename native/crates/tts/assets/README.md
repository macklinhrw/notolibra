# tts assets

From the paradee-web-v2 bundle (mesmer.tools, "Free TTS Generator that runs on your device"), downloaded October 23, 2026 from `https://cdn.mesmer.tools/paradee/paradee-web-v2.zip` (SHA-256 `22948ff6b0ae59b2edee04940a35489e97236c72609d3f778359e0446a1f6e09`, built 2026-10-22T13:15:18Z). Each file below matches the bundle's `SHA256SUMS`. Licences: `LICENSES.md` (the bundle's, unchanged): Apache-2.0; the voice derives from Paradee-8M v1.1 (Sahil Mahendrakar) and Kokoro-82M (hexgrad), credits kept.

| File | Bundle path | SHA-256 |
| --- | --- | --- |
| `v2g.pdn` | `models/v2g.pdn` (from `candidates/v2g_t3sg.onnx`) | `e265507ca8387a9d5874748fa4b99304d0522a2964aba431150e7a5acaeb24b4` |
| `pdn.wasm` | `engine/pdn.wasm` (SIMD128) | `03bb25d967a3210eea7338dfca6e0d8b3be35b11eaf0e515b41b905cac1be040` |
| `pdn_r.wasm` | `engine/pdn_r.wasm` (relaxed SIMD) | `5db821f8315660348bedb2d502547f937a988e90c03410eeb7de6a1f524e04be` |
| `tokenizer.json` | `frontend/tokenizer.json` | `77a02c8e164413299b4b4c403b14f8e0e1c1b727db4d46a09d6327b861060a34` |
| `check.json` | `check.json` (the self-check's references, for `tests/parity.rs`) | `9d5da3d7ef87b182e35cbcf5ba99268c1c6bd3f35fee97dc0430f35ace2e5a9b` |
| `us_gold.fc.txt.gz` | `frontend/us_gold.fc.txt` (`b487f6d4…81eb`), gzipped | `9015c42a0b71d1f3a5051a0c8e64318db2a7d4f08bfb71245732d9b1bf23e3a1` |
| `us_silver.fc.txt.gz` | `frontend/us_silver.fc.txt` (`19c0182d…6dece`), gzipped | `79f890e4efc38905fda5953db6bc4c779ebb9ff55f27cb4982e1db94ccbeef64` |

Not from the bundle: `cmudict-extra.txt.gz`, CMUdict (`cmusphinx/cmudict` at `74790861f652b15e4ac49015a90074ad62a27690`, `cmudict.dict` SHA-256 `81917843c7f44ce2b094ac63873c2c7a4cf802040792c455ba3ca406891c3d22`) less the words misaki's lexicons hold, made by `python3 -I tools/cmudict_subset.py <cmudict.dict> <us_gold.fc.txt> <us_silver.fc.txt>`; licence `CMUDICT-LICENSE`.

The app embeds `v2g.pdn`, the lexicons, `tokenizer.json` and the CMUdict subset; `pdn.wasm`, `pdn_r.wasm` and `check.json` are used only by the tests and the benchmark (feature `pdn-wasm`), where our engine (`src/native`) is compared with pdn. The v2f and v2f_lite voices, the JavaScript, the worker and player, and the eSpeak NG chain (GPL-3.0) are not copied.
