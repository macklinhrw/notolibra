// Reference renders from the bundle's pdn engine (deterministic noise) for check.json's sentences:
//   node ref.mjs <paradee-web-v2 folder> <output folder>
// writes <output>/{fp32,int8,rfp32}_<i>.f32 (SIMD128 fp32, SIMD128 int8, relaxed fp32).
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
const B = path.resolve(process.argv[2]) + "/";
const OUT = path.resolve(process.argv[3]);
const { createEngine } = await import(pathToFileURL(B + "engine/pdn.mjs").href);
const check = JSON.parse(fs.readFileSync(B + "check.json", "utf8"));
const pdn = fs.readFileSync(B + "models/v2g.pdn");
for (const [tag, relaxed, int8] of [["fp32", false, false], ["int8", false, true], ["rfp32", true, false]]) {
  const e = await createEngine(pdn, { relaxed, int8, wasm: B + (relaxed ? "engine/pdn_r.wasm" : "engine/pdn.wasm") });
  check.ids.forEach((ids, i) => {
    const ex = e.exports;
    const y = e.synthDet(Int32Array.from(ids));
    fs.writeFileSync(`${OUT}/${tag}_${i}.f32`, Buffer.from(y.buffer));
    if (tag === "fp32") {
      const lens = [0, 1, 2, 3].map((k) => ex.pdn_noise_len(k));
      console.log(tag, i, "ids", ids.length, "samples", y.length, "noise lens", lens.join(","), "frames(F*?)", y.length / 300);
    }
  });
}
