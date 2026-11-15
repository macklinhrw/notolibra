// Do the two rasterizers draw the same picture? Renders the scenes below with
// the browser's (native/crates/learn/explainer/scene3d-raster.js) and with the
// app's (native/crates/scene3d, through its `render_json` example), and
// compares the pixels.
//
//   node scripts/learn/scene3d_parity.mjs [--out <directory>] [--png]
//
// The directory (default native/target/scene3d-parity) gets the scenes'
// JSON and each rasterizer's pixels; --png also writes the app's pictures.
// Fails if, in any scene, more than 1% of pixels differ by more than 8/255
// in a channel.
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const args = process.argv.slice(2);
const outAt = args.indexOf('--out');
const out = path.resolve(outAt >= 0 ? args[outAt + 1] : path.join(root, 'native/target/scene3d-parity'));
fs.mkdirSync(out, { recursive: true });
vm.runInThisContext(fs.readFileSync(path.join(root, 'native/crates/learn/explainer/scene3d-raster.js'), 'utf8'), { filename: 'scene3d-raster.js' });

// ---------- geometry ----------
function sphere(radius, around, down) {
  const positions = [], normals = [], indices = [];
  for (let iy = 0; iy <= down; iy++) {
    for (let ix = 0; ix <= around; ix++) {
      const t = iy / down * Math.PI, p = ix / around * 2 * Math.PI;
      const n = [-Math.cos(p) * Math.sin(t), Math.cos(t), Math.sin(p) * Math.sin(t)];
      positions.push(n[0] * radius, n[1] * radius, n[2] * radius);
      normals.push(...n);
    }
  }
  const row = around + 1;
  for (let iy = 0; iy < down; iy++) {
    for (let ix = 0; ix < around; ix++) {
      const a = iy * row + ix + 1, b = iy * row + ix, c = (iy + 1) * row + ix, d = (iy + 1) * row + ix + 1;
      if (iy !== 0) indices.push(a, b, d);
      if (iy !== down - 1) indices.push(b, c, d);
    }
  }
  return { positions, indices, normals, colors: null };
}
function surface(size, n, height, color) {
  const positions = [], colors = [], indices = [];
  for (let iz = 0; iz <= n; iz++) {
    for (let ix = 0; ix <= n; ix++) {
      const x = (ix / n - 0.5) * size, z = (iz / n - 0.5) * size, y = height(x, z);
      positions.push(x, y, z);
      if (color) colors.push(...color(x, z, y));
    }
  }
  const row = n + 1;
  for (let iz = 0; iz < n; iz++) {
    for (let ix = 0; ix < n; ix++) {
      const a = iz * row + ix, b = a + 1, c = a + row, d = c + 1;
      indices.push(a, c, b, b, c, d);
    }
  }
  return { positions, indices, normals: null, colors: color ? colors : null };
}
function cube(size) {
  const h = size / 2, positions = [], normals = [], indices = [];
  const faces = [[[1, 0, 0], [0, 0, -1], [0, 1, 0]], [[-1, 0, 0], [0, 0, 1], [0, 1, 0]], [[0, 1, 0], [1, 0, 0], [0, 0, -1]], [[0, -1, 0], [1, 0, 0], [0, 0, 1]], [[0, 0, 1], [1, 0, 0], [0, 1, 0]], [[0, 0, -1], [-1, 0, 0], [0, 1, 0]]];
  for (const [n, u, v] of faces) {
    const base = positions.length / 3;
    for (const [su, sv] of [[-1, -1], [1, -1], [1, 1], [-1, 1]]) {
      for (let k = 0; k < 3; k++) positions.push(h * (n[k] + su * u[k] + sv * v[k]));
      normals.push(...n);
    }
    indices.push(base, base + 1, base + 2, base, base + 2, base + 3);
  }
  return { positions, indices, normals, colors: null };
}
function grid(size, divisions) {
  const h = size / 2, positions = [];
  for (let i = 0; i <= divisions; i++) {
    const k = -h + size * i / divisions;
    positions.push(-h, 0, k, h, 0, k, k, 0, -h, k, 0, h);
  }
  return { positions, indices: null, normals: null, colors: null };
}
function helix(count) {
  const positions = [], colors = [];
  for (let i = 0; i < count; i++) {
    const t = i * 0.09;
    positions.push(Math.cos(t) * (0.4 + t * 0.05), 0.05 * t - 0.6, Math.sin(t) * (0.4 + t * 0.05));
    colors.push(0.5 + 0.5 * Math.cos(t), 0.5 + 0.5 * Math.sin(t), 0.8);
  }
  return { positions, indices: null, normals: null, colors };
}
const buffers = {
  sphere: sphere(1, 40, 20),
  cube: cube(1),
  grid: grid(6, 12),
  floor: surface(6, 1, () => 0, null),
  quad: surface(3, 1, () => 0, null),
  wave: surface(5, 48, (x, z) => 0.9 * Math.cos(1.6 * Math.hypot(x, z)) * Math.exp(-0.12 * (x * x + z * z)), (x, z, y) => { const t = (y + 0.9) / 1.8; return [0.15 + 0.85 * t, 0.25 + 0.5 * (1 - Math.abs(2 * t - 1)), 0.95 - 0.8 * t]; }),
  helix: helix(300),
  axes: { positions: [0, 0, 0, 2.5, 0, 0, 0, 0, 0, 0, 2.5, 0, 0, 0, 0, 0, 0, 2.5], indices: null, normals: null, colors: [1, 0.3, 0.3, 1, 0.3, 0.3, 0.3, 0.9, 0.4, 0.3, 0.9, 0.4, 0.35, 0.55, 1, 0.35, 0.55, 1] },
};

// ---------- cameras ----------
const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const unit = v => { const l = Math.hypot(...v); return [v[0] / l, v[1] / l, v[2] / l]; };
function lookAt(eye, target) {
  const z = unit(sub(eye, target)), x = unit(cross([0, 1, 0], z)), y = cross(z, x);
  return [x[0], y[0], z[0], 0, x[1], y[1], z[1], 0, x[2], y[2], z[2], 0, -dot(x, eye), -dot(y, eye), -dot(z, eye), 1];
}
function perspective(fov, aspect, near, far) {
  const f = 1 / Math.tan(fov * Math.PI / 360);
  return [f / aspect, 0, 0, 0, 0, f, 0, 0, 0, 0, -(far + near) / (far - near), -1, 0, 0, -2 * far * near / (far - near), 0];
}
function orthographic(l, r, t, b, n, f) {
  return [2 / (r - l), 0, 0, 0, 0, 2 / (t - b), 0, 0, 0, 0, -2 / (f - n), 0, -(r + l) / (r - l), -(t + b) / (t - b), -(f + n) / (f - n), 1];
}
const move = (x, y, z) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1];
const tilt = deg => { const s = Math.sin(deg * Math.PI / 180), c = Math.cos(deg * Math.PI / 180); return [1, 0, 0, 0, 0, c, s, 0, 0, -s, c, 0, 0, 0.4, 0, 1]; };

// ---------- the scenes ----------
const W = 480, H = 300, aspect = W / H;
const lights = [{ direction: [-0.5, 0.8, 0.6], color: [0.85, 0.85, 0.85] }, { direction: [0.7, 0.2, -0.5], color: [0.25, 0.22, 0.2] }];
const scenes = [
  {
    name: 'sphere-grid-axes', quality: 'rest',
    scene: { w: W, h: H, view: lookAt([4, 3, 5], [0, 0.3, 0]), projection: perspective(45, aspect, 0.1, 100), background: '#14161cff', ambient: [0.3, 0.3, 0.33], ground: null, lights, objects: [
      { geometry: 'floor', kind: 'mesh', color: [0.2, 0.22, 0.27], side: 'double' },
      { geometry: 'grid', kind: 'segments', color: [0.45, 0.48, 0.55], width: 1 },
      { geometry: 'axes', kind: 'segments', vertexColors: true, width: 2.5 },
      { geometry: 'sphere', color: [0.38, 0.65, 0.98], matrix: move(0, 1, 0) },
      { geometry: 'cube', color: [0.98, 0.57, 0.24], matrix: move(1.9, 0.5, 0.6) },
      { geometry: 'cube', color: [0.65, 0.55, 0.98], matrix: move(-1.9, 0.5, 1), wireframe: true, width: 1.5 },
      { geometry: 'helix', kind: 'lines', color: [0.98, 0.45, 0.7], width: 2, matrix: move(-0.3, 1, 2), dash: [0.25, 0.12] },
      { geometry: 'helix', kind: 'points', vertexColors: true, size: 4, sizeAttenuation: false, matrix: move(1.5, 1.2, -1.8) },
    ] },
  },
  {
    name: 'surface', quality: 'interactive',
    scene: { w: W, h: H, view: lookAt([4.5, 3.6, 4.5], [0, 0.3, 0]), projection: perspective(45, aspect, 0.1, 100), background: null, ambient: [0.35, 0.35, 0.35], ground: [0.12, 0.12, 0.16], lights, objects: [
      { geometry: 'wave', vertexColors: true, side: 'double' },
      { geometry: 'wave', wireframe: true, color: [0.1, 0.1, 0.12], width: 0.6, opacity: 0.5 },
      { geometry: 'grid', kind: 'segments', color: [0.45, 0.48, 0.55], width: 1, matrix: move(0, -1, 0) },
    ] },
  },
  {
    name: 'planes', quality: 'rest',
    scene: { w: W, h: H, view: lookAt([3.5, 2.4, 4.2], [0, 0.3, 0]), projection: perspective(45, aspect, 0.1, 100), background: '#14161c', ambient: [0.35, 0.35, 0.38], lights, objects: [
      { geometry: 'quad', color: [0.38, 0.65, 0.98], side: 'double', matrix: tilt(25) },
      { geometry: 'quad', color: [0.98, 0.45, 0.45], side: 'double', matrix: tilt(-40) },
      { geometry: 'quad', color: [0.4, 0.9, 0.6], side: 'double', opacity: 0.55, matrix: tilt(90) },
      { geometry: 'sphere', color: [0.9, 0.8, 0.3], opacity: 0.4, matrix: move(1.2, 0.6, 1.2) },
      { geometry: 'grid', kind: 'segments', color: [0.45, 0.48, 0.55], width: 1, matrix: move(0, -1.2, 0) },
    ] },
  },
  {
    name: 'inside', quality: 'interactive',
    scene: { w: W, h: H, view: lookAt([0.3, 0.6, 0.9], [1.9, 0.5, 0.6]), projection: perspective(70, aspect, 0.05, 100), background: '#14161cff', ambient: [0.3, 0.3, 0.33], lights, objects: [
      { geometry: 'floor', color: [0.2, 0.22, 0.27], side: 'double' },
      { geometry: 'grid', kind: 'segments', color: [0.45, 0.48, 0.55], width: 1, dash: [0.1, 0.05] },
      { geometry: 'sphere', color: [0.38, 0.65, 0.98], matrix: move(0, 1, 0), side: 'double', flat: true },
      { geometry: 'cube', color: [0.98, 0.57, 0.24], matrix: move(1.9, 0.5, 0.6) },
      { geometry: 'helix', kind: 'points', color: [0.4, 0.9, 0.6], size: 0.2, matrix: move(1.2, 0.8, 0.2) },
    ] },
  },
  {
    name: 'orthographic', quality: 'rest',
    scene: { w: W / 2, h: H / 2, view: lookAt([4, 3, 5], [0, 0.3, 0]), projection: orthographic(-3.2 * aspect, 3.2 * aspect, 3.2, -3.2, 0.1, 100), background: null, ambient: [0.3, 0.3, 0.33], lights, objects: [
      { geometry: 'grid', kind: 'segments', color: [0.45, 0.48, 0.55], width: 0.5 },
      { geometry: 'axes', kind: 'segments', vertexColors: true, width: 1.25, depthTest: false, order: 2 },
      { geometry: 'sphere', normalColors: true, matrix: move(0, 1, 0) },
      { geometry: 'cube', color: [0.98, 0.57, 0.24], flat: true, matrix: [-1, 0, 0, 0, 0, 1.4, 0, 0, 0.3, 0, 1, 0, 1.9, 0.7, 0.6, 1] },
      { geometry: 'cube', color: [0.5, 0.9, 0.9], lit: false, side: 'back', matrix: move(-2, 0.5, -1) },
      { geometry: 'helix', kind: 'lines', vertexColors: true, width: 1.5, matrix: move(-1.6, 1.2, 1.2) },
      { geometry: 'helix', kind: 'points', color: [1, 1, 1], size: 2.5, opacity: 0.7, matrix: move(-1.6, 1.2, 1.2) },
    ] },
  },
].map(s => ({ ...s, width: W, height: H }));

const input = path.join(out, 'scenes.json');
fs.writeFileSync(input, JSON.stringify({ buffers, scenes }));
execFileSync('cargo', ['run', '-q', '-p', 'scene3d', '--release', '--example', 'render_json', '--', input, out, ...(args.includes('--png') ? ['--png'] : [])], { cwd: path.join(root, 'native'), stdio: 'inherit', env: { ...process.env, CARGO_BUILD_JOBS: process.env.CARGO_BUILD_JOBS || '4' } });

let failed = false;
console.log(`${W} x ${H}; per scene: mean absolute difference per channel (of 255), pixels differing by more than 8, the largest difference`);
for (const s of scenes) {
  const renderer = Scene3dRaster.create();
  const started = performance.now();
  const js = renderer.render(s.scene, id => buffers[id] || null, s.width, s.height, s.quality);
  const ms = performance.now() - started;
  fs.writeFileSync(path.join(out, s.name + '.js.rgba'), js.data);
  const rust = fs.readFileSync(path.join(out, s.name + '.rgba'));
  if (rust.length !== js.data.length) throw new Error(`${s.name}: ${rust.length} bytes from the app, ${js.data.length} from the browser's`);
  let sum = 0, over = 0, max = 0, drawn = 0;
  for (let i = 0; i < rust.length; i += 4) {
    let worst = 0;
    for (let k = 0; k < 4; k++) { const d = Math.abs(rust[i + k] - js.data[i + k]); sum += d; if (d > worst) worst = d; }
    if (worst > 8) over++;
    if (worst > max) max = worst;
    if (js.data[i + 3] > 0) drawn++;
  }
  const pixels = rust.length / 4, share = over / pixels;
  if (share > 0.01 || drawn < pixels / 20) failed = true;
  console.log(`${s.name.padEnd(18)} ${s.quality.padEnd(11)} mean ${(sum / rust.length).toFixed(5)}  over 8: ${over} of ${pixels} (${(100 * share).toFixed(3)}%)  max ${max}  drawn ${(100 * drawn / pixels).toFixed(0)}%  js ${ms.toFixed(0)} ms`);
}
if (failed) { console.error('The rasterizers disagree (or a scene drew nothing).'); process.exit(1); }
