import * as CFI from '../../../../../src/epub/vendor/epubcfi.js'
let seed = 12345
const rand = n => { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % n }
const alphabet = ['/', '/', '/', '0', '1', '2', '3', '4', '6', '8', '10', ':', ':', '~', '@', '[', ']', '!', ',', ';', '=', '^', '.', 's', 'a', 'b', ' ', 'x', '(', ')']
const strings = new Set()
for (let i = 0; i < 3000; i++) {
  let s = ''
  const len = 1 + rand(24)
  for (let j = 0; j < len; j++) s += alphabet[rand(alphabet.length)]
  strings.add(rand(2) ? `epubcfi(${s})` : s)
}
const step = () => `/${2 * rand(8) + rand(2)}` + (rand(3) ? '' : `[id${rand(3)}]`) + (rand(2) ? `:${rand(20)}` : '')
const path = () => Array.from({ length: 1 + rand(4) }, step).join('')
const levels = () => Array.from({ length: 1 + rand(3) }, path).join('!')
for (let i = 0; i < 1500; i++) strings.add(rand(3) ? `epubcfi(${levels()})` : `epubcfi(${levels()},${path()},${path()})`)
const attempt = f => { try { const v = f(); return v === undefined || (typeof v === 'string' && v.includes('NaN')) ? null : v } catch { return null } }
const list = [...strings]
const cases = list.map(s => ({ s, start: attempt(() => CFI.collapse(s)), end: attempt(() => CFI.collapse(s, true)) }))
const usable = cases.filter(c => c.start !== null && c.end !== null).map(c => c.s)
const compares = []
for (let i = 0; i < 6000; i++) {
  const a = usable[rand(usable.length)], b = usable[rand(usable.length)]
  const r = attempt(() => CFI.compare(a, b))
  if (r !== null) compares.push([a, b, r])
}
const structured = [...strings].filter(s => /^epubcfi\(\/[0-9]/.test(s) && !s.includes(',') && !/[\^~@;\[ ]/.test(s))
const ranges = []
for (let i = 0; i < 1500; i++) {
  const a = path(), b = path(), index = rand(6)
  const r = attempt(() => CFI.fromCalibreHighlight({ spine_index: index, start_cfi: '/2' + a, end_cfi: '/2' + b }))
  if (r !== null) ranges.push([CFI.fake.fromIndex(index) + '!' + a, CFI.fake.fromIndex(index) + '!' + b, r])
}
process.stdout.write(JSON.stringify({ cases, compares, ranges }))
