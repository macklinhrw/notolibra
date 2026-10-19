// Test vectors for canvas_core::freehand from perfect-freehand 1.2.3 (the bundled dist/esm build).
// Usage, from the repository root: node native/crates/canvas_core/tests/fixtures/freehand.mjs "$PWD" > native/crates/canvas_core/tests/fixtures/freehand.json
// Inputs are generated, not stored: tests/freehand.rs rebuilds them with the same integer PRNG and
// arithmetic and checks their checksums. Outputs are stored to 11 significant digits.
const { getStroke, getStrokePoints } = await import(`${process.argv[2]}/node_modules/perfect-freehand/dist/esm/index.mjs`);

// xorshift32; floats are exact quotients, so Rust reproduces every input bit for bit.
const rng = seed => () => { seed ^= seed << 13; seed >>>= 0; seed ^= seed >>> 17; seed ^= seed << 5; seed >>>= 0; return seed / 4294967296; };
function walk(n, seed, x0 = 200, y0 = 150) {
  const r = rng(seed), pts = []; let x = x0, y = y0, vx = 3, vy = 0;
  for (let i = 0; i < n; i++) { vx = vx * 0.8 + (r() - 0.5) * 6; vy = vy * 0.8 + (r() - 0.5) * 6; x += vx; y += vy; pts.push([x, y, 0.2 + r() * 0.7]); }
  return pts;
}
// Must match `inputs()` in tests/freehand.rs.
const inputs = {
  dot: [[100, 100, 0.5]],
  dotNoPressure: [[100, 100, -1]],
  two: [[10, 10, 0.5], [60, 40, 0.7]],
  twoClose: [[10, 10, 0.5], [10.5, 10.25, 0.6]],
  line3: [[0, 0, 0.5], [40, 0, 0.5], [80, 0, 0.5]],
  line12: Array.from({ length: 12 }, (_, i) => [i * 9, i * 4, 0.3 + i * 0.05]),
  tiny: [[5, 5, 0.5], [5.4, 5.2, 0.5], [5.8, 5.1, 0.5]],
  same: Array.from({ length: 6 }, () => [42, 17, 0.5]),
  dupWalk: walk(30, 7).flatMap(p => [p, p.slice()]),
  zigzag: Array.from({ length: 12 }, (_, i) => [i * 20, (i % 2) * 80, 0.5]),
  reverse: [...Array.from({ length: 10 }, (_, i) => [i * 10, 0, 0.5]), ...Array.from({ length: 10 }, (_, i) => [90 - i * 10, 0.5, 0.5])],
  badPressure: walk(20, 11).map((p, i) => i % 3 ? p : [p[0], p[1], -1]),
  walk5: walk(5, 1), walk20: walk(20, 2), walk60: walk(60, 3), walk150: walk(150, 4), walk400: walk(400, 5),
  far: walk(40, 6, 1e6, -2e6),
};
const sets = {
  pen: [{ size: 6.125, thinning: 0.62, smoothing: 0.62, streamline: 0.4, simulatePressure: false, last: true }, Object.keys(inputs)],
  penXl: [{ size: 17.5, thinning: 0.62, smoothing: 0.62, streamline: 0.4, simulatePressure: false, last: true }, ['dot', 'two', 'walk60', 'reverse']],
  mouse: [{ size: 6.125, thinning: 0.5, smoothing: 0.62, streamline: 0.4, simulatePressure: true, last: true }, Object.keys(inputs).filter(k => !['walk400', 'walk150', 'walk60', 'far'].includes(k))],
  highlight: [{ size: 29, thinning: 0, smoothing: 0.6, streamline: 0.5, simulatePressure: false, last: true }, Object.keys(inputs).filter(k => !['walk400', 'walk150', 'walk60', 'zigzag', 'far', 'dupWalk'].includes(k))],
  defaults: [{}, Object.keys(inputs).filter(k => !['walk400', 'walk150', 'walk60', 'zigzag', 'far'].includes(k))],
  tapered: [{ size: 12, start: { taper: 40 }, end: { taper: true } }, ['dot', 'two', 'line12', 'tiny', 'walk20', 'walk150', 'same']],
  taperedCustom: [{ size: 20, thinning: 0.7, start: { taper: true, cap: false, easing: t => t * t }, end: { taper: 25, easing: t => Math.sqrt(t) }, last: true }, ['dot', 'two', 'line12', 'walk60', 'reverse']],
  flat: [{ size: 8, thinning: -0.4, smoothing: 0.3, streamline: 0.7, simulatePressure: false, easing: t => t * t, start: { cap: false }, end: { cap: false }, last: true }, ['dot', 'two', 'line3', 'walk20', 'zigzag', 'reverse']],
  zero: [{ size: 0 }, ['walk5']],
};
const short = x => +x.toPrecision(11);
const checksums = Object.fromEntries(Object.entries(inputs).map(([k, pts]) => [k, pts.reduce((s, p) => s + p[0] + p[1] * 3 + p[2] * 7, 0)]));
const cases = [];
for (const [name, [options, keys]] of Object.entries(sets)) for (const input of keys) {
  const out = getStroke(inputs[input], options);
  cases.push({ options: name, input, out: out.flatMap(([x, y]) => [short(x), short(y)]) });
}
const points = ['two', 'walk20', 'dupWalk', 'same', 'dot'].map(input => ({ input, options: 'mouse', points: getStrokePoints(inputs[input], sets.mouse[0]).map(p => [...p.point, p.pressure, ...p.vector, p.distance, p.runningLength]) }));
process.stdout.write(JSON.stringify({ checksums, cases, points }));
