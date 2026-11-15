# Sheet music

Requested November 6, 2026 ([product-design.md](product-design.md), "Sheet music"). Notes hold engraved music in two ways:

- **Snippets:** a fenced `lilypond` block, drawn as notation in Live preview and Reading view. It's written with the score editor, not by hand, and `/music` inserts one.
- **Scores:** `![[Song.musicxml]]` or `![[Song.mxl]]` embeds an exported score (MuseScore, Sibelius, Dorico, Finale), drawn as engraved pages. PDF and image scores already embed (`![[Song.pdf#page=2]]`).

````markdown
```lilypond
\relative c'' {
  \key g \major \time 3/4
  d4 g,8 a b c | d4 g, g |
}
```
````

## Stages

Each stage ends with a check-in with Macklin.

1. **Drawing** (done November 6, 2026). Verovio as a shared library (`scripts/build-verovio.sh`, `vendor/verovio`); the `score` crate (the LilyPond subset to MEI, Verovio's SVG in the note's colours, MusicXML); `lilypond` fences and MusicXML embeds in notes and chat replies.
2. **Score applet and editor** (requested November 6, 2026; product-design.md, "Score applet"). A reusable score editor component, edited as Dorico is edited (below), with playback; the Score applet opens `.ly` files in it; `![[Song.ly]]` embeds it in a note in a minimal view; `/music` makes a score file and embeds it.
3. **From a recording.** **Make notation** on a Piano recording (and its `midi-notes` block): estimate a beat, round to sixteenths, split hands at middle C or by voice-leading, and write a score.

## Editing as in Dorico

Dorico 5.1's default key commands (its Quick Reference Poster, August 2024), macOS keys:

| Keys | Does |
|---|---|
| ⇧N, Esc or Return | Start, stop note input (a caret on the staff) |
| Click (note input) | A note where the pointer is: a shadow note shows its pitch and beat (eighths, or the note value when shorter); after the music, the next bar. Outside note input, a click on an empty place starts note input there, and a click on a note selects it |
| A–G | A note at the caret, nearest the last; ⌥⇧ above, ⌃ below |
| 1–9 | Note value (6 quarter, 5 eighth, 7 half, 8 whole, 9 breve, 4 sixteenth…); twice for dotted |
| `.`, ⌥. | Dotted on or off; cycle dots |
| `-` `0` `=` | Flat, natural, sharp, for the next note (or the selection) |
| `,` | Rests instead of notes |
| Q | Chords: notes stack at the caret |
| T, S / ⇧S | Tie; start / stop a slur |
| `;` `:` | Start, stop a triplet (3:2) |
| `<` `>` | Crescendo, diminuendo |
| `[` `]` `\` `{` `}` | Accent, staccato, tenuto, marcato, staccatissimo |
| Space | Advance the caret (input); play / stop (otherwise), from the selection or caret, or from the start when that's past the last note |
| P | Play from the selection |
| ← → (⇧ to extend) | Move the caret or selection |
| ⌥↑↓, ⇧⌥↑↓, ⌥⌘↑↓ | Pitch by step, semitone, octave |
| ⌥← → | Move the note earlier or later |
| ⌥- ⌥= | Respell below / above |
| R | Repeat the selection |
| Delete | Notes become rests |
| ⌘Z ⇧⌘Z | Undo, redo |
| `</>` (toolbar) | The LilyPond as text, above the music: the music follows as you type whenever the text reads (and the file keeps the text as typed); when it doesn't, the reason shows and the music waits. A file that can't be read opens here to be fixed. While the score or its text has the keys, the note's own bindings stay out |
| ⇧K ⇧M ⇧C ⇧D ⇧T | Key, time signature, clef, dynamic, tempo (a small popover, as Dorico's) |

## The LilyPond subset

The app's own parser reads (and the editor writes) this much of [LilyPond's notation](https://lilypond.org/doc/v2.24/Documentation/notation/index). Anything else is an error naming the construct and pointing here, and the block stays code.

- **Pitches:** Dutch names (`c d e f g a b`, `is`/`es` and their doubles, `r` rest, `s` spacer, `R` full-bar rest), octave marks `'` `,`, absolute or `\relative c'' { }`, `\fixed c' { }`.
- **Durations:** `1 2 4 8 16 32 64`, dots, carried forward from the previous note; `\breve`.
- **Grace notes:** `\acciaccatura c8` (small, slashed, slurred to its note), `\appoggiatura c8` (slurred), `\grace { c16 d }` (beamed together) and `\slashedGrace`. They take no time; they sound a 32nd each just before the beat, their note on it (an appoggiatura too, not on the beat as classical style would). Not `\afterGrace`.
- **Chords** `<c e g>4`, **ties** `~`, **slurs** `( )`, **beams** `[ ]` (otherwise automatic), **tuplets** `\tuplet 3/2 { }` and `\times 2/3 { }`, **bar checks** `|`, `\bar "|."` and the other bar strings.
- **Context:** `\key g \major` (and `\minor` and the modes), `\time 3/4`, `\clef treble|bass|alto|tenor|"treble_8"`, `\tempo 4 = 96` and `\tempo "Andante"`, `\partial 4`.
- **Marks:** dynamics `\pp`…`\ff`, `\sf`, `\<` `\>` `\!`; articulations `-.` `->` `--` `-^` `-_` `-!` and `\fermata` `\trill` `\staccato` `\accent`; fingerings `-1`…`-5`; text `^"dolce"` `_"rit."`; the sustain pedal `\sustainOn` `\sustainOff` (both at once is a change).
- **Structure:** `\repeat volta 2 { }` with `\alternative`; `<< { } \\ { } >>` voices; `\new Staff`, `\new PianoStaff << >>`, `\new GrandStaff`, `\new StaffGroup` and `\new ChoirStaff`, with `\with { instrumentName = "…" shortInstrumentName = "…" }` (printed left of the staff; other settings are left out); `\new Voice = "name"`; `\new Dynamics { s1\f s2\< s2\sustainOn }`, a line of marks on spacer rests under the staff before it (with `\with { pedalSustainStyle = #'text|bracket|mixed }`); lyrics as `\addlyrics { }` after the melody, or `\new Lyrics \lyricsto "name" \words` with `words = \lyricmode { … }`; `\chords { }` / `\chordmode { }` as chord symbols above the staff; `\header { title = "…" subtitle = "…" composer = "…" }`; variables (`melody = { … }`, `\melody`); `\score { … }` with its `\layout` and `\midi` blocks; `\version` is accepted and ignored.
- **Text:** `^"dolce"`, `_"rit."`, and `^\markup { \italic cresc. }` (its words, as plain text; formatting is left out).
- **Not read:** Scheme (`#(…)`), `\override`/`\set`/`\tweak`, music functions, `\include`, `\markup` outside a note's text, `\with` and `\header`, `\transpose`, `\afterGrace`, figured bass, drum and tablature staves.

## How it works

- **Verovio** ([rism-digital/verovio](https://github.com/rism-digital/verovio), LGPL-3.0) is built by `native/scripts/build-verovio.sh` at a pinned revision (`vendor/verovio/VERSION`) into `libverovio.dylib` with its C API (`tools/c_wrapper.h`) and its resources (the SMuFL fonts, under the OFL). The bundle copies the library into `Contents/Frameworks` and the resources into `Contents/Resources/verovio`. The app loads the library at run time, so it can be replaced, as the LGPL requires; the source is offered with the app (THIRD_PARTY_NOTICES.md).
- **`crates/score`** (no gpui):
  - `lilypond` parses the subset; `model` lays it out in time; `mei` writes MEI for Verovio (notes keep ids, bars are `m{n}`, their staves `m{n}s{k}`); `write` writes the score back as LilyPond (reading what it writes gives the same engraving).
  - `edit` is Dorico's editing without a UI: caret, selection, `Command`s, overwrite input, rests along the beats, undo, and the popovers' text (`parse_popover`).
  - `geometry` reads Verovio's SVG for where bars, staves and notes are (a staff Verovio leaves out of a system while it rests has no playhead there; until November 7 it fell back to the staff's last drawn bar, so a second playhead looped in the Lacrimosa's bar 2); `midi` writes the score as a MIDI file (ties held, dynamics as loudness); `playback` plays it (Playback, below). Hidden verification runs make no sound.
  - `files` makes new score files in the Scores folder.
- **`crates/score_editor`** (gpui): the component. It engraves off the UI thread at its width (in 40px steps; the applet larger), paints caret, selection and playhead over the picture, maps keys (`keys`, Dorico's defaults) to commands, and takes them before any key binding while focused (a keystroke interceptor; inside a note, the note editor's bindings would otherwise win). Presets: Applet (toolbar always) and Embed (the music alone until focused). It emits `Changed` with the LilyPond after each change, and `Done` on Esc with nothing selected.
- **The Score applet** (`crates/applets/score`, `app/src/workspace/score_host.rs`): the `score` pane kind; `.ly` links open there; a start page (New score, the vault's scores); saves half a second after a change, and on close.
- **In notes** (`note_editor`): `![[Song.ly]]` reserves a box (`media.rs`, `Content::LiveScore`) at the height the editor measured; the note editor lays the score editor out and paints it in that box during its own layout, as it does its header, so it scrolls with the text and takes its own clicks. Each change writes the file. `/music` makes `Scores/Score <date time>.ly`, embeds it on its own line and starts note input there. Fenced `lilypond` blocks still render as pictures (`editor/diagram.rs`), for agents and chat replies.
- **Check:** `NOTOLIBRA_CAPTURE=<dir>/native.png NOTOLIBRA_SCORE_TEST=1 target/debug/notolibra-native` (November 7, 2026: 37 of 38 pass; the one failure is the floating guard on the existing `/` menu popup, not the score). Pictures `native-score-window-{embed,input,applet,music-command}.png`.

## Playback

November 7, 2026 (Macklin: "can you make it so its configurable to use my ivory + BBC orchestra").

- **Settings → Music** (vault settings, off by default; the defaults, below): *Pianos play on Ivory* (`musicIvory`), *The orchestra plays on BBC Symphony Orchestra* (`musicBbcSymphonyOrchestra`) and *Synths play on Pigments* (`musicPigments`; added the same day, Macklin: "i also have arturia pigments synth"). Each says when the library isn't installed; its staves then play the built-in sound.
- **Per score, per staff** (the same day, Macklin: "which instrument plays what should be configurable per-score and music; with defaults as fallbacks"): the score editor's **Instruments** button (sliders icon, in the applet's and the embed's toolbar) lists each staff and what plays it ("Default · BBC SO · Violins 1", or the sound the score chose, checked). A staff's row (or ↑ ↓ and Return) opens a search of every sound installed: Default, Ivory, BBC SO's patches by family, Pigments' presets by type, and General MIDI's 128 built-in sounds; typing narrows it (every word must match the name or group), ↑ ↓ and Return or a click choose, Esc goes back and closes. A choice is the staff's `midiInstrument`, saved in the score's LilyPond and undone with ⌘Z: `"Ivory"`, `"BBC Symphony Orchestra: Violins 1"`, `"Pigments: Voyage"`, `"General MIDI: violin"` (the built-in violin even when BBC SO is the default). Default removes it. A General MIDI name alone (`"violin"`) still names an instrument whose sound the defaults pick, as before, and a Pigments preset's name alone chooses that preset. Settings → Music's switches are the defaults: they decide every staff the score doesn't, and stand in when the score's choice is a library this Mac doesn't have (the panel says so).
- **Which instrument a staff is** (`score::instruments`): LilyPond's own `\with { midiInstrument = "violin" }` (General MIDI's names, `#"…"` or `"…"`), else its `instrumentName` in English, Italian, German or French and their abbreviations ("Violino II" → Violins 2, "Vc., Basso ed Organo" → Celli, "Corno in F" → Horn), else a `ChoirStaff`'s staff is a voice, else a piano. Each instrument has its General MIDI program (the built-in sound) and its BBC SO Core patch where Core has one. Core has no voices: they play on Flutes a3, Clarinets a3 and Bassoons a3 (as the teaching videos' orchestra does), unless `midiInstrument` names General MIDI's ("choir aahs"). Organ, harpsichord and guitar stay General MIDI. Synths ("Synth", "Lead", "Pad", "Synth Bass" by name, or General MIDI's synth programs) play on plain Pigments factory presets (tagged Simple, not sequenced): leads Back To Analog, pads Voyage, synth bass Fingered Bass, synth strings Call Me Monday, synth brass Vintage Brass. `midiInstrument` may also name any Pigments preset (`midiInstrument = "Miami Guitar Nights"`, any case; `score::pigments` reads the preset files' names and types). With Pigments off, such a staff plays General MIDI's nearest synth for the preset's type.
- **Dynamics lines and the pedal** (November 8, Macklin's screenshot of a transcribed improvisation failing on `\sustainOn`): a `\new Dynamics` line's marks belong to the staff before it (`Staff.marks`), drawn by beat (`tstamp`). For playback they're its instrument's: a piano's dynamics, written between its hands, set both hands' loudness (a voice's own dynamic wins until the line's next), and its pedal is CC 64 on every hand's channel, or once for Ivory and Pigments. A change (up and down at once) lifts at the new notes and goes down 40 ms after, so it holds them and not the old harmony. Engraved, each press is one `<pedal>` span to where it lifts, with an explicit end (`tstamp2`) rather than up marks for Verovio to pair, which it loses after a change. At a change the span ends a 64th short, and all of a staff's spans share one vertical group (`vgrp`), so they sit on one line as LilyPond's do. `pedalSustainStyle` `mixed` draws "Ped." then a line, `bracket` a line, otherwise Ped. … ✱. The writer writes each line back as `\new Dynamics` spacer rests, cut at the marks and barlines.
- **The engine** (`score::playback`): every sound is an Audio Unit into Apple's multichannel mixer into the default output. The mixer's pre-render notification sends each MIDI event due in the coming buffer, at its sample offset (`score::perform` builds them: a channel and program per built-in staff; one Ivory for every piano staff; one BBC instance per patch). The output stops after 30 s without playing.
- **Ivory** (`aumu Ivry Synt`) starts with no piano: "Piano Microphone 1 Selection" is set to "i3 American Concert D MidAmb".
- **BBC SO** (`aumu Sant SpFi`) starts with its own default patch. Its JUCE state (`jucePluginState` in the unit's class info: `VC2!`, the length, Spitfire's XML) is replaced by `<META family="Strings" name="Core - Violins 1"/><ARTICS></ARTICS>`, which makes it load that patch by name with all its articulations. Found November 7: a state with the name alone loads the startup default instead, and the library's own `Core` NKS presets hold Discover patches under Core names (Spitfire's files, dated 2024), so they can't be used. Long notes follow CC 1, set from the note's dynamic; staccato and staccatissimo notes switch to the patch's short articulation (Staccato, else Spiccato, Staccatissimo…) and back, by the keyswitch notes read from the loaded state.
- **Pigments** (`aumu Kat1 Artu`): a preset file under `/Library/Arturia/Presets/Pigments` is the plugin's own saved state (a Boost text archive), so it goes in as the class info's "Controller State". One instance per preset, all on one channel. Every Pigments preset loads on one thread that never ends: a second Pigments set up after the thread that set up the first had ended stayed silent for 90 s, though the same two presets played when set up on lasting threads (November 7, tested in our engine and in Swift). Presets' delay and reverb ring on after Stop (peak 0.14 a second after, 0.008 four seconds after), as in a DAW.
- **Exiting:** plugins don't survive the process exiting around them. Ivory crashed rendering while its library was torn down (2 of 6 early runs of the example), and Pigments' own clean-up always crashes (`mutex lock failed`, even once disposed). So when the first plugin loads, an exit handler is registered after it (handlers run newest first). It silences every plugin, stops the output, flushes C's output and ends the process (`_exit(0)`) before any plugin's clean-up runs. Since then, no crash reports from the example or the app.
- **Loading:** each sound loads on its own thread the first time a score needs it (a click in the score, Play or a note written), and stays loaded while the app runs. Before joining the mix it renders alone at real-time pace, a test note at a time, until two in a row sound (samples stream in after a patch opens). Nobody hears this. Play waits for sounds still loading ("Loading Violins 1, Flute…" beside the Play button; Play again cancels). A sound that fails, or stays silent for 90 s, plays built-in. Measured: Ivory 3 s; the Lacrimosa's seven BBC patches 22 s in parallel the first time, about 6 s once the library is in the disk cache. Note input previews on the staff's sound, or built-in while it loads.
- **Checks:** `cargo run -p score --example sounds [file.ly]` loads a score's sounds into a silent engine and reports each part's onset and level, and that nothing sounds after Stop (November 7: Violins 1, Flute, Ivory, Pigments' Back To Analog and Miami Guitar Nights, and built-in all sound within 0–25 ms of their notes, the flute's long note swelling in over about 80 ms, all six loaded in 6 s; all seven Lacrimosa patches sound). The hidden check plays and stops on the silent engine; opens the Instruments panel, chooses with Return, "violin" and Return (real keys; the file gets the staff's `midiInstrument`), undoes it with ⌘Z and closes with Esc; with `NOTOLIBRA_SCORE_PLUGINS=1` it also turns the libraries on and checks that Play waits for Ivory, then plays (passing, 3.3 s).

## Not yet

Voices (V, ⇧V), cross-staff and more staves from the editor (they read and engrave from LilyPond); lyrics and chord symbols input (⇧L ⇧Q); grace note input (they read, engrave, play and write back); insert mode (I) and lock durations; MusicXML editing (opens as pictures only); a MIDI keyboard as input; a hairpin popover's full syntax; playback of repeats and hairpins; `\sostenutoOn` and `\unaCorda`; a choice of Ivory's piano and microphones, or of BBC SO's mic mix; Pigments user presets saved elsewhere than its presets folder, and its sequenced presets following the score's tempo; other libraries (Kontakt, HALion); unloading sounds not used for a while; the score editor's own scrolling for long scores in the applet; external edits to an open score file reload only when reopened.

## References

Consulted November 6, 2026: Verovio 6.5 (repository revision `892306fe`, November 5, 2026) and its [reference book](https://book.verovio.org/); LilyPond 2.24's notation reference (syntax only; none of LilyPond's GPL code is used); MuseScore 4's [note input keys](https://handbook.musescore.org/notation/note-input) for the score editor; [midi2abc](https://www.mankier.com/1/midi2abc) for what quantizing a performance loses.
