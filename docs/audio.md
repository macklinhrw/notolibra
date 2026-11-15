# Audio control system

Requested November 3, 2026 (Macklin: "I want to add the ability to not only mute tabs/play, but also change the pane-individual audio as well as app-wide audio, consolidating these into a single system, audio control system"). The native app's sound goes through one model, `native/crates/app/src/audio.rs`. The ribbon's Audio panel, each tab's ⋯ → Volume, and the keys all read and change it.

## The model

- **Sources.** Each view that can make a sound registers itself once (`audio::register`) with three functions. One lists what it plays now. One plays or pauses one of those, or unmutes its own player. One applies the `Mix` the model works out for it. Each source has a stable key (`<view entity>/<own key>`) and the pane it plays in, found through the workspace (`audio::Host`, `workspace/audio_host.rs`). A view inside another view, such as the Library viewer inside the Library applet, plays in its parent's pane (`audio::nest`).
- **Panes.** Each pane (a tab: browser, note, Library, Feeds, EPUB …) has a volume from 0 to 100% and a mute.
- **Master.** The app has a master volume and a master mute.
- **What plays.** A source plays at master volume × pane volume. It is silent when the master, its pane or the source itself is muted (`audio::compose`). Play and pause stay per source.
- **A source's own mute.** In the Audio panel, a pane with several sources (a note with several audio embeds) gets a mute per source. It lasts while the app runs. A player's own controls (the Library viewer's `m` and volume keys, an embed's speaker button, a page's own volume slider) still work and compose underneath: the player plays at its own volume × the model's gain, muted if either mutes.
- **Persistence.**
  - The master volume and mute are app settings, saved in the browser store's settings beside the look's (`audio-master-volume`, `audio-master-muted`).
  - A pane's volume and mute are saved in that pane's state (`PaneDescriptor.state.audio`, `{"volume": 70, "muted": false}`, left out at the default), with the layout. They survive restarts, workspace switches, and a closed tab reopened.
  - A slider saves once released.
- **One API.** It lives in `audio.rs`:
  - `Target::{Master, Pane, Source, View}`;
  - `set_volume`, `set_muted`, `toggle_mute` and `step` (to the next multiple of 10%, which also unmutes, as macOS's volume keys do);
  - `play`, for a source, every source in a pane, or everything;
  - `set_master`, `set_pane_level`, `level` and `sources`.

  Changes are applied at once. A one-second sync also picks up sources that started or moved since. Calls from inside a view's own update are deferred (`window.defer`), since the model reads the workspace and updates the views.
- **Showing a change.** A change bumps `audio::Revision`, which the open panel observes, so a mute shows there at once. Keys say what they did through `vim_layer::say`: "Volume 70%", "Muted", "Unmuted", "Master volume 40%", "All audio muted", "All audio unmuted". Tabs have no speaker icon yet, so there is none to update.

## What each source supports

| Source | Volume | Mute | How |
|---|---|---|---|
| Web pages (browser panes) | yes | yes | Volume goes through `AUDIO_SCRIPT` (`browser_engine.rs`), in every frame, from document start with the page's current factor. Mute is the engine's tab mute (`ne_tab_set_audio_muted`), which the page can't undo, and it is applied again at a recreated page's first commit. An engine without tab muting mutes media elements by script instead. |
| Library viewer (video, audio) | yes | yes | Its AVPlayer plays at the viewer's own volume × gain, muted by either (`library/player.rs`). |
| Note audio and video embeds | yes | yes, per embed too | AVPlayer volume and mute (`editor/platform_mac.rs`), per player. |
| A feed's podcast episode | yes | yes | The same player. |
| A book read aloud (EPUB) | yes | yes | The app's one voice (`tts::Speaker::set_output`) scales its samples. It is applied while that book reads. |
| Chimes (timers, Pomodoro, notifications, chat) | master only | master only | Not listed in the panel, and they have no pane. They ring at the notification volume × the master and stay silent while it is muted (`organize/sink.rs`). |
| Piano | — | — | It makes no sound. It shows and records a MIDI keyboard's notes. |
| Notebook web outputs (`web_view.rs`) | not controlled | not controlled | Not registered as sources, so they play at full volume. |

### Web pages in detail

`AUDIO_SCRIPT` runs in the page's main world before any page script:

- **Media elements.** `HTMLMediaElement.prototype.volume` is wrapped. The page reads back exactly what it set, and the element plays at that value × the gain. So a site's own volume slider still works, and the two compose. Out-of-range values still throw the engine's own error. Elements are scaled when first seen: on `play()` (including elements never added to the document), on any media event, or when the page sets their volume.
- **Web Audio.** `BaseAudioContext.prototype.destination` is patched. Each context's destination is a `GainNode` connected to the real one, so graphs the page builds connect through it. The node forwards `maxChannelCount`. `OfflineAudioContext` keeps its real destination, since it renders rather than plays.
- **Elements fed into Web Audio.** An element passed to `createMediaElementSource` plays at the page's own volume inside the graph, where the destination's gain scales it once.
- **Hooks.** `window.__notolibraAudio.gain(g)` sets the factor and `levels()` reports `{gain, media: [[page's volume, actual]], graphs: [gains]}` for checks.

**What can't be reached:**

- Plugins: there are none, since the engine has no NPAPI or Pepper.
- Audio played by a WebRTC peer connection straight to the output, or by a `<video>` that the page hands a `MediaStream` (`srcObject`). The element's volume covers the latter, but audio the engine plays without an element or a context doesn't go through the script.
- A page that keeps a destination node from before the patch: none can, since the script runs first.
- A page that checks `destination instanceof AudioDestinationNode`, or reads `numberOfOutputs` (1 on the gain node, 0 on a real destination).
- A cross-origin frame's script runs in that frame's own process. It is still covered, since the script and the gain reach every frame.

All of these are still silenced by mute, which is the engine's tab mute.

## The Audio panel

The ribbon's Audio button (`workspace/ribbon/audio.rs`) is the single control surface. Since November 10, 2026 the button is hidden in the default ribbon: the bell's control centre has the master volume and a Now playing row, which opens this same panel beside the bell (native/README.md → Ribbon → The control centre); shown in Settings → Ribbon, the button still opens it. Its top to bottom:

- **Header:** Audio, and Pause all while something plays.
- **Master row:** its speaker button is Mute all / Unmute all. Its label reads "All audio" or "All audio muted". It has a slider (`ui::Slider`) and the percentage.
- **One group per pane, in the order its sources came.** A paused source with a player stays listed, as before, so Play can resume it.
  - A pane with one source is one row: icon, title (click to show its pane, switching workspace if needed), detail and state, Play or Pause, the pane's mute, and the pane's volume slider. Unmuting there also clears the source's own mute.
  - A pane with several sources has a header with the pane's title (Show), mute and slider. Below it is one row per source, with Play or Pause and the source's own mute.

The panel uses the floating material (`Panel::popover`), with no glow.

**Changed from before:** the header's **Mute all** became the master row's mute. Mute all used to mute each listed source. Now it is the master mute, which also silences sources that start later and survives restarts. Pause all is unchanged.

**⋯ → Volume ▸**: each tab with sound (a registered source plays in it, or it has a level of its own) gets **Volume · 70%** (or **Volume · Muted**) in its ⋯ menu and its tab's context menu (`audio_host::volume_row`). It lists Mute or Unmute, Louder and Quieter (with their keys), then 100%, 75%, 50% and 25%.

## Keys

The keys are registry actions (`keymap/defaults.rs`, group **Audio**), so the palette, which-key, `?` and Settings → Hotkeys list them.

| Action | Vim mode | Regular mode |
|---|---|---|
| Media mode | `Space v`, then the keys below until Escape, ↵ or `q` | none |
| Pane volume up / down (10%) | media mode's `k` / `j` everywhere; `)` / `(` on a page in normal mode | palette, ⋯ → Volume, panel |
| Mute this pane | media mode's `m` (it also leaves the mode); `M` on a page | ⌃M on a page; palette, ⋯, panel |
| Playback speed faster / slower | ⌃. / ⌃,; media mode's `l` / `h` | ⌃. / ⌃, |
| Normal playback speed | ⌃/; media mode's `=` or `0` | ⌃/ |
| Master volume up / down | `Space u k` / `Space u j` | palette, panel |
| Mute all audio | `Space u m` | palette, panel |

Why these keys:

- **`(` `)` on a page.** These are mpv's volume keys `9` and `0` with Shift held. Bare digits are Vim counts there, so they can't be used. `-`, `=` and `+` are zoom in the PDF reader and the graph, and ⌘− ⌘= zoom pages, so they stay zoom's. Arrows scroll the page, and `[` `]` start `[[` `]]`.
- **`M` stays the pane's mute.** Since a page is its pane's only source, it is the same as the old tab mute, now saved with the pane.
- **`Space v`** reaches every pane, the Library, Feeds and the readers included, which keep their own letters. `v` sits beside the thumb on the bottom row. Rarer groups are placed further away ([keymaps.md → Leader by reach](keymaps.md#leader-by-reach)). It opens **media mode** (November 4, 2026; Macklin: "a mode where i can repeatedly press j or k to change volume, or the playback speed change, mute mutes then escapes the mode, otherwise i can press escape to leave the mode"). Like `Space w r`'s resize mode, it is sticky. `j` `k` (or ↓ ↑) step the focused pane's volume, `h` `l` (or ← →, `<` `>`) its playback speed, and `=` or `0` set normal speed. `m` mutes and leaves the mode, and Escape, ↵ or `q` just leave. A hint at the window's foot lists the keys, above the message each key gives. Until then, `Space v k`, `Space v j` and `Space v m` were three separate commands; typing them still does the same thing, but now leaves the mode open.
- **Playback speed** steps through 0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 3, 4 and 8× (the Library viewer's list, which is Eagle's). From a speed between two steps, such as a page's own 1.1×, a key moves to the next step past it. Each key says what it did: "Speed 1.5×" or "Normal speed". The panes that handle speed are web pages and the Library viewer. A page's player is the one playing, else the largest visible video, else the first element with a source. The main frame is tried first, then each child frame, so an ad in a frame keeps its speed while the page itself has a player. A page with no player says "No video or audio on this page". In other panes, media mode says "Nothing here plays at another speed". Notes' audio and video embeds have no speed control yet.
- **⌃. and ⌃,** step the speed in both modes, and ⌃/ resets it. They are bound on pages and in the Library viewer only. The bare keys were already taken: `<` `>` are seek on a page and the Library viewer's own speed keys, `[` `]` start `[[` `]]`, and `-` `=` `+` are zoom. No app or macOS key uses ⌃. ⌃, or ⌃/, and only pages that bind them themselves lose them.
- **The master under `Space u`** ("toggles and all audio"), as asked. `j` and `k` are home-row keys and Vim's down and up, and `m` is for mute.
- **⌃M** is Firefox's Mute Tab. It is bound only on pages, since in the terminal ⌃M is Return, and Code keeps it for Jump to bracket.
- **No regular-mode chords for volume steps or the master.** macOS's media apps use ⌘↑ ⌘↓, but those move to the start and end of text and pages. ⌃⌘ arrows resize panes, ⌥⌘ arrows focus them, ⌥⌘−/= is macOS Zoom, ⌥⌘M minimizes all windows, and the Hyper chord and ⌥+letter belong to window managers. So the master stays with the palette and the panel, and a pane's volume with ⋯ → Volume and the panel. `keymap.json` can bind any of these actions (`audio::PaneVolumeUp`, `audio::PaneVolumeDown`, `audio::TogglePaneMute`, `audio::MasterVolumeUp`, `audio::MasterVolumeDown`, `audio::ToggleMasterMute`, `audio::FasterPlayback`, `audio::SlowerPlayback`, `audio::NormalPlayback`, `vim::MediaMode`).

The pane the keys change is the active tab of the group keyboard focus is in (`keyboard_group`), as for the other pane keys.

## Verification

- `cargo test -p notolibra-native --bin notolibra-native audio` covers:
  - composition: master × pane, either mute, a source mute, and which mutes keep a page listed;
  - clamping and 10% steps;
  - a pane level's round trip through its saved state (missing, odd and out-of-range values included);
  - what the keys say.
- `NOTOLIBRA_AUDIO_TEST=1` (`workspace/audio_check.rs`) runs in a hidden window with its own `NOTOLIBRA_SUPPORT_DIR`:

  ```sh
  cargo build -p notolibra-native && cargo run -p bundle -- --out /tmp/notolibra-audio-bundle
  NOTOLIBRA_CAPTURE=/tmp/nl-audio-check/native.png NOTOLIBRA_AUDIO_TEST=1 NOTOLIBRA_URL=about:blank \
    NOTOLIBRA_SUPPORT_DIR=/tmp/nl-audio-check/support NOTOLIBRA_ENGINE_SWITCHES=autoplay-policy=no-user-gesture-required \
    /tmp/notolibra-audio-bundle/notolibra-native.app/Contents/MacOS/notolibra-native
  ```

  A local page builds a tone in an `<audio controls>`, at its own volume 0.5, and a Web Audio oscillator. The volume checks read levels, not sound, so they hold even if `play()` is refused. The run checks that:
  - at a pane volume of 50%, the element plays at 0.25 while the page reads 0.5, and the destination gain is 0.5;
  - the page's own `volume = 0.3` and a new element at 0.8 both play at half;
  - master 50% composes (0.075 and 0.25);
  - master mute mutes the tab and shows in the Audio panel opened from the ribbon (master and row muted, in its pane), and unmuting shows at once;
  - a closed tab drops out of the Audio panel, even while something still holds its view;
  - the pane's 50% is in the layout read back from disk, a closed tab reopened keeps it, and the reopened page starts at it;
  - in regular mode, ⌃M mutes and unmutes the pane (real keys);
  - in Vim mode, `)` `(` step the pane by 10% and the page follows, `M` mutes the tab, and `Space u j` `Space u k` `Space u m` change the master, each with its message;
  - `Space v` opens media mode: `k` `k` `j` step the pane's volume with the mode still open, `l` `l` `h` set the page's player to 1.25× (read back from the page) and `=` to 1×, Escape leaves (a later `k` changes nothing), and `m` mutes and leaves (a picture, `-media-mode`);
  - in regular mode, ⌃. ⌃. make the player 1.5×, ⌃, 1.25× and ⌃/ 1×, each with its message.

  19 passed on November 3, 2026; 23 of 23 on November 4, with media mode and speed; 24 of 24 on November 5, with a closed tab dropping out.
- `NOTOLIBRA_ENGINE_UI_TEST=audio` (the panel's Pause, Play, Mute, Unmute) still passes 9 of 9, and `NOTOLIBRA_CHAT_TEST=vim` passes 125 of 125.
- **Checked by unit tests and code only, not by a hidden run:**
  - the Library viewer's, embeds', the podcast's and read-aloud's gains, since hidden runs keep players silent;
  - the chimes;
  - ⋯ → Volume;
  - dragging the panel's sliders, since hidden runs get no AppKit mouse moves. The check calls the same `audio::set_volume` the slider calls.
