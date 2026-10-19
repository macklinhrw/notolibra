// Random edit sequences through src/epub/book-note.ts, for parity tests.
// Node can't resolve the app's extensionless imports, so run it on copies:
// EPUB_TS_DIR holds epub/book-note.ts, epub/highlights.ts (imports given
// `.ts` extensions), pdf/preferences.ts and epub/vendor/epubcfi.js.
// Writes book-note-golden.json.
const dir = process.env.EPUB_TS_DIR
const note = await import(`${dir}/epub/book-note.ts`)
const links = await import(`${dir}/epub/highlights.ts`)
const { compare } = await import(`${dir}/epub/vendor/epubcfi.js`)
let seed = 2026
const rand = n => { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % n }
const pick = list => list[rand(list.length)]
const books = ['Books/Letters from a Stoic.epub', 'A [b] #c^.epub', 'x/Odd|name%.epub']
const colors = ['yellow', 'red', 'note', 'important']
const chapters = ['Letter I', 'Letter II', 'letter  ii', ' ', '', 'Notes [x] | y', 'Highlights', 'Epilogue']
const texts = ['Judging from what you tell me', '# Not a heading *really* [x]\n\nSecond paragraph', '1. numbered', '- dash', 'a == b', '', '  spaced   out  \n  lines ', '> quote', 'under_score `code` <tag>', 'one two three four five six seven eight nine ten eleven twelve thirteen']
const comments = ['', 'Restlessness\nsign of a sick mind', '  only  ', 'a\n\nb']
const cfi = () => {
  const spine = 2 * (1 + rand(4)), a = 2 * (1 + rand(5)), b = 1 + 2 * rand(2), o = rand(30)
  return rand(2) ? `epubcfi(/6/${spine}!/4/${a},/${b}:${o},/${b}:${o + 1 + rand(9)})` : `epubcfi(/6/${spine}!/4/${a}/${b}:${o})`
}
const randomLine = book => pick([
  () => `## ${pick(chapters)}`,
  () => '# Title',
  () => `## ${pick(chapters)} ##`,
  () => `- ${pick(texts).replace(/\n/g, ' ')} (${links.highlightLink(book, { cfi: cfi(), color: pick(colors) }, pick(chapters))})`,
  () => `- words (${links.bookmarkLink(book, cfi(), pick(chapters))})`,
  () => `- other ${links.highlightLink('Other.epub', { cfi: cfi(), color: 'red' }, 'x')}`,
  () => '```', () => '~~~~', () => '', () => '', () => 'Plain paragraph.', () => '  continued line', () => '  - a comment', () => `  ${links.highlightLink(book, { cfi: cfi(), color: pick(colors) }, 'Letter II')}`,
  () => '* starred item', () => '---',
])()
const cases = []
for (let i = 0; i < 600; i++) {
  const book = pick(books)
  let markdown = pick([
    () => note.bookNoteTemplate(book, pick(['', 'Seneca'])),
    () => note.bookmarkNoteTemplate(book, ''),
    () => Array.from({ length: rand(14) }, () => randomLine(book)).join(pick(['\n', '\r\n'])) + pick(['', '\n']),
    () => note.bookNoteTemplate(book, '') + Array.from({ length: rand(10) }, () => randomLine(book)).join('\n'),
  ])()
  const start = markdown, steps = []
  const known = () => [...note.noteEntries(markdown, book), ...note.bookmarkEntries(markdown, book)].map(e => e.cfi)
  for (let j = 0; j < 1 + rand(6); j++) {
    const existing = known(), target = existing.length && rand(2) ? pick(existing) : cfi()
    const op = pick(['addHighlight', 'addHighlight', 'addBookmark', 'setColor', 'setComment', 'removeHighlight', 'removeBookmark'])
    let args
    if (op === 'addHighlight') { args = { cfi: target, color: pick(colors), text: pick(texts), chapter: pick(chapters), comment: pick(comments) }; markdown = note.addHighlight(markdown, book, args, compare, args.comment) }
    if (op === 'addBookmark') { args = { cfi: target, text: pick(texts), chapter: pick(chapters) }; markdown = note.addBookmark(markdown, book, args, compare) }
    if (op === 'setColor') { args = { cfi: target, color: pick(colors) }; markdown = note.setHighlightColor(markdown, book, target, args.color) }
    if (op === 'setComment') { args = { cfi: target, comment: pick(comments) }; markdown = note.setHighlightComment(markdown, book, target, args.comment) }
    if (op === 'removeHighlight') { args = { cfi: target }; markdown = note.removeHighlight(markdown, book, target) }
    if (op === 'removeBookmark') { args = { cfi: target }; markdown = note.removeBookmark(markdown, book, target) }
    const entries = list => list.map(e => [e.cfi, e.color, e.start, e.end, e.link, e.section, e.comment])
    steps.push({ op, args, markdown, highlights: entries(note.noteEntries(markdown, book)), bookmarks: entries(note.bookmarkEntries(markdown, book)) })
  }
  cases.push({ book, start, steps })
}
const titles = ['Letters from a Stoic: Classics', 'A/B? "C"', '...', '  a : b :: c  ', 'x'.repeat(200), 'Tab\there', 'end.', 'é: ü']
process.stdout.write(JSON.stringify({ cases, titles: titles.map(t => [t, note.bookNoteTitle(t), note.bookmarkNoteTitle(t)]) }))
