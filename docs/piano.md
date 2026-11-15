# Piano applet

Requested October 12, 2026: "a new applet that takes midi input and shows a keyboard and the notes that I am playing — and records those notes in a plain text format. Maybe do some research for best format, and any references. Then make the applet — keep it simple and beautiful at first."

## Using it

- Open **Piano** from the applet launcher (New tab, ⌘T, under Explore) or add it to the ribbon (hidden by default). It opens among the documents.
- **Connecting:** every connected MIDI input is heard, and keyboards plugged in later are picked up. The bar shows the device's name with a green dot, or "Connect a MIDI keyboard".
- **The keyboard** shows all 88 keys, A0 to C8, with each C labelled and middle C (C4) in bold.
  - A held key lights in the theme's accent colour.
  - A key the sustain pedal holds after you let go stays softly lit until the pedal comes up.
  - **Pedal** under the keyboard's right end lights while the pedal is down.
- **Above the keyboard:**
  - Each note rises from its key as a bar as long as the key was held, fading toward the top. Softer notes are fainter.
  - The chord you're holding is named in large type (`C`, `Am7`, `F/A`), with the sounding notes beneath. A single note is named on its own.
- **Recording:**
  - Press **Record**, then play. The recording starts at your first note or pedal press, so there's no silence at the start.
  - While recording, the bar shows the time and the number of notes.
  - **Stop** saves the recording as a note. **×** discards it.
  - A notice says where it was saved, with **Open**. A take with no notes saves nothing.
  - Recording keeps going if you switch tabs or close the applet; reopen it to stop.

## The format

A recording is a Markdown note in the Piano folder (Settings → Notes & templates → Piano folder, default `Piano`), named for when it was played: `Piano/2026-10-12 14.03 Recording.md`. It has the usual new-note properties plus `instrument`, a summary line, and a note list in a `midi-notes` code block:

````markdown
---
date: "2026-10-12"
tags: []
aliases: []
related:
  - "[[2026-10-12]]"
instrument: "Roland FP-30X"
---
# Piano · Monday, October 12, 2026 at 2:03 PM

0:42 · 128 notes

```midi-notes
# seconds from the first note; middle C is C4 (MIDI 60)
# start  length  note  velocity
0.000    0.412   C4    72
0.003    0.410   E4    68
1.200    2.500   pedal
```
````

- **One line per note:** when it started, how long the key was held (seconds, to the millisecond), its pitch, and how hard it was struck (MIDI velocity, 1–127).
- **Pitch** is written in scientific pitch notation with sharps: `C4` is middle C, MIDI note 60. The reader also accepts flats and `♯`/`♭`.
- **The sustain pedal** is its own line. As in a MIDI file, a note's length is the key, not the pedal.
- Columns are separated by spaces and aligned for reading. Lines starting with `#` are comments.
- Nothing is quantized to a beat, so the timing is exactly what was played.

### Why this format

The candidates, from most to least literal:

| Format | What it keeps | Why not (or why) |
|---|---|---|
| Raw event log, e.g. [midicsv](https://fourmilab.ch/webtools/midicsv/) (`2, 0, Note_on_c, 1, 79, 81`) | Every MIDI message; converts back to an identical MIDI file | A note's start and end are separate lines far apart, so it's hard to read or edit. |
| **Note list** (onset, length or offset, pitch, velocity) | Every note and the pedal, to the millisecond | **Chosen.** One readable line per note. It's what piano transcription datasets use; [MAPS](https://adasp.telecom-paris.fr/resources/2010-07-08-maps-database/) ships each recording's ground truth as an onset, offset and pitch text file, and [mir_eval](https://mir-eval.readthedocs.io/latest/api/transcription.html) scores notes as intervals with pitches. |
| ABC, LilyPond, MusicXML, Humdrum `**kern` | Notation: beats, bars and note values | All assume a tempo and a beat grid. A free performance has to be quantized to fit, and the feel is lost. Even [midi2abc](https://www.mankier.com/1/midi2abc) says its output is a first approximation that needs tidying. These can be generated from a note list later. |

The note list loses only MIDI channels and controllers other than the sustain pedal, which a piano recording rarely needs.

## Recordings in notes

November 7, 2026 (Macklin: "for these piano pages, i should see the midi as something i can play (using ivory) with the notes/etc"). In the native app a recording note's `midi-notes` block shows as a piano roll that plays (`score_editor::roll`, hosted by the note editor as a live block, as live scores are; the file is unchanged):

- **The roll:** time across, pitch up (the keys played, out to whole octaves), each note a bar shaded by its velocity and lit while it sounds; black-key rows darker, each C named; the pedal as a band along the bottom.
- **The overview** above it: the whole recording in the roll's width, the part shown framed; a click or drag there moves the roll.
- **Playing:** Play or Space plays from the playhead, with the pedal, through the score engine (docs/sheet-music.md, Playback). It uses Ivory when Settings → Music → "Pianos play on Ivory by default" is on and Ivory is installed, else the built-in piano (the toolbar names it); a sound still loading is waited for. The roll follows the playhead a page at a time. A click in the roll moves the playhead (and playing goes on from there); Home and ⏮ go to the start, ← → five seconds, `-` `=` and the zoom buttons zoom about the playhead; sideways scrolling (or Shift and the wheel) moves along.
- **`</>`** puts the caret in the note list, which then shows as text to edit, as a diagram's source does; moving the caret out shows the roll again.
- **Check:** the score check (`NOTOLIBRA_SCORE_TEST=1`) opens a recording note, checks the roll's notes, plays and stops it with Space, and shows the text with `</>`; `NOTOLIBRA_SCORE_RECORDING=<file>` uses a real recording instead (November 7: the 12:54, 4,363-note recording of November 6 passes).

## How it works

- `src/piano/model.ts`:
  - reads MIDI messages (a note-on with velocity 0 is a note-off; controller 64 is the sustain pedal);
  - the `Recorder` turns key and pedal events into a note list;
  - formats and parses the note list (`formatNoteList`, `parseNoteList`, `notesInNote`);
  - names chords (the bass is tried as root first, so A C E G is Am7 and C E G A is C6);
  - lays out the keyboard.
- `src/piano/session.ts` is one MIDI session per window, started when the applet first opens.
  - It asks for MIDI access without system-exclusive messages.
  - It listens to every input and follows devices as they connect and disconnect.
  - It keeps the held keys, the pedal, the recording, and the strokes the trail draws.
  - Times come from MIDI event time stamps.
- `src/piano/PianoPane.tsx` is the applet. The keyboard is SVG. The trail is a canvas that animates only while something is in view.
- **Permissions:** the main window's permission handler grants MIDI to the app's own page. Electron 44 asks for `midiSysex` even when the page asks for no SysEx, so that is the name granted. The applet never asks for SysEx and never sends MIDI.
- **Saving:** a recording is saved with `createConfigured({ kind: 'piano' })`. A second take in the same minute gets ` 2` added to its name.

## Open defaults

Macklin hasn't chosen between options for these:

- Every MIDI input is heard at once; there's no device picker.
- Recordings go in their own folder and are not linked from the daily note beyond the usual `related` property.
- The recording starts at the first note; times are relative to it, with the wall-clock start in the title.
- An unsaved recording is lost if the app quits while recording.
- There's no playback, MIDI file export or sound. The keyboard you play makes the sound.

## Validation

- `npx vitest run tests/piano.test.ts`:
  - note names and MIDI messages;
  - recording with a pedal and a key struck twice;
  - writing and reading the note list;
  - the recording note;
  - chord names;
  - the live session.
- `npx vitest run tests/note-creation.test.ts` checks the Piano folder, its setting and that takes don't collide.
- `npm run test:piano` runs the hidden desktop app with a stand-in MIDI keyboard. It checks:
  - MIDI access is granted;
  - keys light, the chord is named and the pedal holds keys;
  - an empty take saves nothing;
  - a recording is saved to the Piano folder with the right lines, and opens.

## Native app (October 19, 2026)

The native app (`native/`) has the applet too; see [native/README.md, Piano applet](../native/README.md#piano-applet).

- **MIDI** comes from CoreMIDI (the `coremidi` crate, MIT): every source is heard, keyboards plugged in later are picked up from CoreMIDI's notifications, and nothing is ever sent. A key lights in the next frame (about 0.4 ms from the message to the drawn frame in the check, before the display's refresh).
- **Recordings** are the same notes, byte for byte: the same folder setting (`pianoFolder`), name, properties, title, summary and `midi-notes` block. The example above is read back by `cargo test -p piano`.
- **Validation:** `cargo test -p piano` (including a CoreMIDI virtual keyboard) and the hidden `NOTOLIBRA_PIANO_TEST=1` check, a port of `npm run test:piano` with a virtual MIDI source in place of the keyboard.
