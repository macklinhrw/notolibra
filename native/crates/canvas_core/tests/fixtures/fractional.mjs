// Test vectors for canvas_core::fractional from fractional-indexing 4.0.0.
// Usage, from the repository root: node native/crates/canvas_core/tests/fixtures/fractional.mjs "$PWD" > native/crates/canvas_core/tests/fixtures/fractional.json
const { generateKeyBetween, generateNKeysBetween } = await import(`${process.argv[2]}/node_modules/fractional-indexing/src/index.js`);
let seed = 0x2545f491;
const rand = () => { seed ^= seed << 13; seed >>>= 0; seed ^= seed >>> 17; seed ^= seed << 5; seed >>>= 0; return seed / 2 ** 32; };
const outcome = f => { try { return f(); } catch (e) { return { error: e.message, type: e.name }; } };
const between = [], nkeys = [], pool = [];
const one = (a, b) => { const r = outcome(() => generateKeyBetween(a, b)); between.push([a, b, r]); if (typeof r === 'string') pool.push(r); return r; };
one(null, null);
let k = null; for (let i = 0; i < 500; i++) k = one(k, null);
k = null; for (let i = 0; i < 500; i++) k = one(null, k);
// Deepening toward a bound grows the fraction.
k = 'a1'; for (let i = 0; i < 120; i++) k = one('a0', k);
k = 'a0'; for (let i = 0; i < 120; i++) k = one(k, 'a1');
k = 'Zz'; for (let i = 0; i < 60; i++) k = one(k, 'a0');
const largest = 'z' + 'z'.repeat(26), nearSmallest = 'A' + '0'.repeat(25) + '1';
one(largest, null); one(null, nearSmallest); one(null, 'A' + '0'.repeat(26) + 'V'); one('zz', null); one(null, 'B' + '0'.repeat(25));
k = largest; for (let i = 0; i < 20; i++) k = one(k, null);
k = 'A' + '0'.repeat(26) + '1'; for (let i = 0; i < 20; i++) k = one(null, k);
const pick = () => pool[Math.floor(rand() * pool.length)];
for (let i = 0; i < 400; i++) { const a = pick(), b = rand() < 0.03 ? a : pick(); one(a, b); }
const invalid = ['', 'a', 'a00', 'b0', 'b0V0', '?0', ' 0', 'A' + '0'.repeat(26), 'a0V0', 'zz', 'Z', 'a0é', 'aé0', 'é0', 'a0 ', 'A1', 'a0'];
for (const x of invalid) { one(x, null); one(null, x); one(x, 'a5'); one('Zz', x); }
one('a0', 'a0'); one('a1', 'a0'); one('a0V', 'a0V'); one('b10', 'b10');
const bounds = [[null, null], ['a0', null], [null, 'a0'], ['a0', 'a1'], ['a0', 'a0V'], ['a1', 'a0'], ['Zz', 'a0'], ['a0', 'a00001'], [largest, null], [null, nearSmallest], ['a0V', 'a0VV'], ['b12', 'b13']];
for (const [a, b] of bounds) for (let n = 0; n <= 20; n++) nkeys.push([a, b, n, outcome(() => generateNKeysBetween(a, b, n))]);
for (const [a, b] of [['a0', 'a0'], ['', null], ['a00', 'a1'], [null, 'b0']]) for (const n of [0, 1, 2, 5]) nkeys.push([a, b, n, outcome(() => generateNKeysBetween(a, b, n))]);
nkeys.push(['a0', 'a1', 200, outcome(() => generateNKeysBetween('a0', 'a1', 200))]);
process.stdout.write(JSON.stringify({ between, nkeys }));
