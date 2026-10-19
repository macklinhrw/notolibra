// Writes the app icon's master SVG (concept 7, "Facets", from
// ../app-icon-concepts-2.html, in its "Soft" 7j variation) and, with rsvg-convert and iconutil, the
// macOS icon set: `node docs/brand/icon/make-icon.mjs`.
import { writeFileSync, mkdirSync, rmSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const icns = join(here, "../../../native/crates/bundle/assets/AppIcon.icns");

// Seeded, so every run draws the same facets.
function rng(seed) {
  return () => {
    seed |= 0; seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
const lerp = (a, b, t) => a + (b - a) * t;
function mixHex(a, b, t) {
  const p = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
  const x = p(a), y = p(b);
  return "#" + x.map((v, i) => Math.round(lerp(v, y[i], t)).toString(16).padStart(2, "0")).join("");
}
function ramp(stops, t) {
  t = Math.max(0, Math.min(1, t));
  const n = stops.length - 1, i = Math.min(n - 1, Math.floor(t * n));
  return mixHex(stops[i], stops[i + 1], t * n - i);
}

// Facets: a 7×7 grid of jittered points, two triangles per cell, each
// shaded by where it sits along one light direction. The same seed gives
// the same grid, so the letters' facets line up with the background's.
const INDIGO = ["#283066", "#5a5fb8", "#9aafff", "#b9a3f0", "#d9c9ff"];
const BRIGHT = ["#9aafff", "#b9a3f0", "#d9c9ff", "#f1ecff", "#ffffff"];
function facets({ stops, darkMin, darkRange, jitter }) {
  const r = rng(21), n = 7, pts = [];
  for (let j = 0; j <= n; j++) {
    pts.push([]);
    for (let i = 0; i <= n; i++) {
      const edge = i == 0 || j == 0 || i == n || j == n;
      pts[j].push([100 + (i * 824) / n + (edge ? 0 : (r() - 0.5) * 90), 100 + (j * 824) / n + (edge ? 0 : (r() - 0.5) * 90)]);
    }
  }
  const fmt = (p) => `${p[0].toFixed(1)} ${p[1].toFixed(1)}`;
  let out = "";
  const tri = (p, q, s) => {
    const cx = (p[0] + q[0] + s[0]) / 3, cy = (p[1] + q[1] + s[1]) / 3;
    const t = ((cx - 100) / 824) * 0.55 + ((cy - 100) / 824) * 0.45;
    const c = mixHex(ramp(stops, t * 0.95 + (r() - 0.5) * jitter), "#0b0c16", darkMin + r() * darkRange);
    out += `<path d="M${fmt(p)}L${fmt(q)}L${fmt(s)}Z" fill="${c}" stroke="${c}" stroke-width="1.5"/>\n`;
  };
  for (let j = 0; j < n; j++)
    for (let i = 0; i < n; i++) {
      const a = pts[j][i], b = pts[j][i + 1], c = pts[j + 1][i], d = pts[j + 1][i + 1];
      if ((i + j) % 2) { tri(a, b, d); tri(a, d, c); } else { tri(a, b, c); tri(b, d, c); }
    }
  return out;
}

// "Soft" (7j, chosen October 18, 2026, ../app-icon-7j-variations.html):
// lightly darkened facets, and letters cut from a brighter crystal.
const back = facets({ stops: INDIGO, darkMin: 0.35, darkRange: 0.2, jitter: 0.2 });
const letters = facets({ stops: BRIGHT, darkMin: 0.05, darkRange: 0.08, jitter: 0.3 });
const strokes = (attrs) => `<path d="M267 682 V342 L477 682 V342" fill="none" stroke-linecap="round" stroke-linejoin="round" ${attrs}/>
<path d="M605 342 V682 H757" fill="none" stroke-linecap="round" stroke-linejoin="round" ${attrs}/>`;

// macOS's grid: an 824-point body in a 1024 canvas, with the shadow inside the canvas.
const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
<defs>
<clipPath id="body"><rect x="100" y="100" width="824" height="824" rx="185"/></clipPath>
<linearGradient id="sheen" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".2"/><stop offset=".5" stop-color="#fff" stop-opacity="0"/></linearGradient>
<filter id="drop" x="0" y="0" width="1024" height="1024" filterUnits="userSpaceOnUse"><feDropShadow dx="0" dy="10" stdDeviation="12" flood-color="#000" flood-opacity=".35"/></filter>
<filter id="blur" x="0" y="0" width="1024" height="1024" filterUnits="userSpaceOnUse"><feGaussianBlur stdDeviation="22"/></filter>
<mask id="letters" x="0" y="0" width="1024" height="1024" maskUnits="userSpaceOnUse">${strokes('stroke="#fff" stroke-width="72"')}</mask>
</defs>
<rect x="100" y="100" width="824" height="824" rx="185" fill="#1b1f40" filter="url(#drop)"/>
<g clip-path="url(#body)">
${back}<g transform="translate(0 12)" opacity=".7">${strokes('stroke="#04050a" stroke-width="80" filter="url(#blur)"')}</g>
<g mask="url(#letters)">
${letters}</g>
<rect x="100" y="100" width="824" height="824" fill="url(#sheen)" opacity=".3"/>
</g>
</svg>
`;
writeFileSync(join(here, "notolibra-icon.svg"), svg);

// The icon set: every size macOS asks for, 1x and 2x.
const set = join(here, "AppIcon.iconset");
rmSync(set, { recursive: true, force: true });
mkdirSync(set);
for (const size of [16, 32, 128, 256, 512]) {
  for (const scale of [1, 2]) {
    const name = `icon_${size}x${size}${scale == 2 ? "@2x" : ""}.png`;
    execFileSync("rsvg-convert", ["-w", String(size * scale), "-h", String(size * scale), "-o", join(set, name), join(here, "notolibra-icon.svg")]);
  }
}
mkdirSync(dirname(icns), { recursive: true });
execFileSync("iconutil", ["-c", "icns", set, "-o", icns]);
rmSync(set, { recursive: true, force: true });
console.log(icns);
