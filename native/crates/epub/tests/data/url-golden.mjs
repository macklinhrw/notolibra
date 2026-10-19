// resolveURL from src/epub/vendor/epub.js (copied: the module isn't exported),
// over generated paths. Writes url-golden.json: [url, base, result].
const resolveURL = (url, relativeTo) => {
    try {
        if (relativeTo.includes(':')) return new URL(url, relativeTo)
        const root = 'https://invalid.invalid/'
        const obj = new URL(url, root + relativeTo)
        obj.search = ''
        return decodeURI(obj.href.replace(root, ''))
    } catch(e) {
        return url
    }
}
let seed = 7
const rand = n => { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % n }
const pieces = ['a', 'b c', '..', '.', '%2e', '%2E%2e', '/', '/', '/', '\\', '#', '?', 'q=1', 'x%20y', '%2F', '%zz', '%C3%A9', 'é', '%', ' ', '\t', '\n', 'img.png', 'ch 1.xhtml', '%25', '~', '^', '{', '"', '[', ']', '|', '`', '%E2%82', ':', '@', '&', '=']
const bases = ['OEBPS/content.opf', 'content.opf', 'OPS/Text/nav.xhtml', 'a b/c d/package.opf', '', 'x/', 'deep/er/still/p.opf']
const out = []
for (let i = 0; i < 4000; i++) {
  let url = ''
  const len = 1 + rand(7)
  for (let j = 0; j < len; j++) url += pieces[rand(pieces.length)]
  const base = bases[rand(bases.length)]
  out.push([url, base, String(resolveURL(url, base))])
}
process.stdout.write(JSON.stringify(out))
