// fixations() from src/epub/bionic.ts over generated text (Node strips the
// types). Writes bionic-golden.json: [text, strength, [[start, end], …]] in UTF-16.
import { fixations } from '../../../../../src/epub/bionic.ts'
let seed = 99
const rand = n => { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % n }
const pool = ['a', 'b', 'e', 'r', 'T', 'NASA', 'Ж', 'ж', 'λ', 'Ω', 'é', 'é', '­', '-', "'", '’', ' ', ' ', ' ', ' ', '\n', '3', '@', 'http://', 'www.', '中', 'か', 'م', 'ש', '😀', 'ǅ', 'ß', 'ﬁ', 'ͣ', 'ᴀ', 'ⅷ', 'Ⓐ', '«', '.', ',', 'x', 'ō', 'ŉ', 'İ', 'ı', 'ǈ', 'ʰ', 'ᵃ', 'ꭐ', '𝐀', 'Ѐ', 'ꙮ', '҃', 'ↄ']
const out = []
for (let i = 0; i < 3000; i++) {
  let text = ''
  const len = 1 + rand(30)
  for (let j = 0; j < len; j++) text += pool[rand(pool.length)]
  const strength = ['light', 'medium', 'strong'][rand(3)]
  out.push([text, strength, fixations(text, strength)])
}
process.stdout.write(JSON.stringify(out))
