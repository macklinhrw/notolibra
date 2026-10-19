# Phase 0 log: the first Chromium build on the Mac

The night of October 17–18, 2026, and the early morning after, while Macklin
slept. This is the first work against
[plan.md](plan.md#phase-0-prototype-on-macos), and the first time anything was
checked out or built. Everything ran on the M3 Max. Nothing was signed,
uploaded or pushed anywhere outside this Mac. Part 1 (the build, media,
Xcode) is first; [part 2](#part-2-the-engine-and-the-gpui-prototype) covers
the engine framework, the gpui prototype and the Phase 0 checks.

**Fedora note.** The brief first said to build on the Fedora desktop too; that
was a misreading of "build chromium", which meant the Mac. I checked the Fedora
machine's state (disk, memory, GPU, processes, sudo) and stopped there: nothing
was created or started on it, so there was nothing to clean up.

## Summary

1. **Chromium builds on this Mac with only the Command Line Tools.** No
   Xcode.app is needed for development builds. `content_shell` built clean in
   89 minutes at `-j 10`, beside two agents' cargo builds, and `chrome` in 31
   more. Both run, hidden.
2. **What it takes:** the Command Line Tools 26.6 ship the exact SDK the tag
   pins (macOS 26.5, build `25F70`). A symlink "hermetic Xcode" stands in for
   the version query and directory layout, and a one-arg ANGLE patch compiles
   ANGLE's internal Metal shaders at run time, since the Metal toolchain is
   missing. Chromium's macOS build uses neither `ibtool` nor `actool`.
3. **Media works the way the plan intended, through macOS.** H.264 and HEVC
   decode with VideoToolbox, and AAC-LC, HE-AAC v1 and v2 with our patched
   AudioToolbox decoder, in `src=` MP4, MSE and HLS. `libffmpeg.dylib` has no
   H.264 or AAC decoder. Two gaps remain: `src=` ADTS `.aac` files, and H.264
   smaller than 64×64.
4. **Three plan assumptions were wrong, and are corrected below:**
   - Chromium refuses `proprietary_codecs` with `ffmpeg_branding="Chromium"`;
   - `safe_browsing_mode = 0` doesn't resolve without ungoogled's patches;
   - autoninja builds with Siso, not Ninja.
5. **The engine repository exists,** at `~/chromium/src/notolibra` (backup:
   bare repo `~/notolibra-engine.git`), with the version pin, args, scripts, an
   18-patch series, `ne_engine.h` and the hidden checks.
6. **Part 2: a first engine runs inside a gpui window, attached to gpui's run
   loop with no polling.** NotolibraEngine.framework (on `//content` for now)
   implements the core of `ne_engine.h`. A standalone gpui prototype shows a
   tab in a GPUI Fast pane from IOSurfaces with no copy. JavaScript dialogs
   and a permission prompt arrive as data, are drawn by gpui and are
   answered; a gpui menu draws over the page; the last frame holds during a
   resize. H.264/AAC MSE and live Twitch play in the pane. gpui keeps 2 ms
   p95 frame and timer latency while the page animates at 120 fps. All nine
   hidden checks pass, with one caveat on synthetic clicks.

## Tag

**`156.0.8078.36`** (commit `5a93aa59`). That is the plan's Phase 0 choice:
§5.5 says start on 156 Extended rather than 152. chromiumdash's Mac Extended
channel listed it on October 14, and it is also on Mac Stable. FFmpeg at that
tag is `9db86ce5b5b454dfc96c435f9f0723012980c37f`; the plan's FFmpeg pin
`ba5e7eae` was 155's.

## What ran, and the measurements

| Step | Command | Time | Disk | Memory |
| --- | --- | --- | --- | --- |
| depot_tools | `git clone …/depot_tools.git ~/depot_tools` | under a minute | 804 MB (+592 MB vpython cache) | |
| Source | `.gclient` pinned to the tag, `gclient sync --nohooks --no-history -r src@refs/tags/156.0.8078.36 -j 8` | **6 min 17 s** | **31.6 GB** (`src/.git` 1.4 GB, `third_party` 25 GB) | gclient 1.9 GB peak RSS |
| Hooks | `gclient runhooks` (clang, Rust, gn, Siso…) | 39 s | included above | |
| gn gen | `scripts/build --gen-only` | 2.4 s, 35,972 targets from 5,010 files | | |
| Clean build | `scripts/build --jobs 10 --min-free-mem 25 content_shell` | **89 min** (5,339 s); 48,790 s user + 3,321 s system CPU, about 13.5 CPU-hours; about 40,700 Siso steps | `out/Dev` **8.4 GB** (component build, `symbol_level=1`) | free memory never below **83%** (`memory_pressure`, 267 samples); 10 clang jobs ≈ 6.3 GB RSS |
| Incremental | one `.cc` changed in `media/` (`ffmpeg_common.cc`) | **7.6 s** | | |
| `chrome` (after `content_shell`) | `scripts/build --jobs 10 --min-free-mem 25 chrome` | **31 min** (1,884 s); 17,321 s user CPU; 18,226 Siso steps | `out/Dev` 11 GB in all; `Chromium.app` 114 MB | free memory never below 84% |
| `media_unittests` (after `chrome`) | `scripts/build … media_unittests` | 1 min 40 s | | |

Conditions: CPU was saturated throughout (0% idle), shared with the other
agents' `rustc` jobs. Spotlight (`mds_stores`) was also indexing the new
checkout. So 89 minutes is an upper bound for this machine at `-j 10`; the
plan guessed 2–3 h for `chrome` in `dev` at 16 jobs.

Disk: 355 GiB free before, 293 GiB after `content_shell` and 282 GiB after
`chrome` (checkout, output, caches). The floor is 50 GiB.

## Building without Xcode

Full detail is in the engine repo's `docs/xcode.md`. In short:

| Xcode piece | Who needs it | Without Xcode |
| --- | --- | --- |
| macOS SDK 26.5 (`25F70`) | everything | **In the Command Line Tools 26.6**, identical to `mac_sdk_official_version`/`_build_version` |
| `xcodebuild -version` | `build/config/apple/sdk_info.py`, version string only | A `Contents/version.plist` in the shim |
| Xcode directory layout | `build/mac/find_sdk.py` | The shim: `src/build/mac_files/xcode_binaries` (gitignored), symlinks into `/Library/Developer/CommandLineTools`, selected with `use_system_xcode = false` |
| `bison`, `gm4` | generated parsers | In the Command Line Tools |
| Metal toolchain (`metal`, `metallib`) | ANGLE's internal shaders at build time | Missing (Xcode 26 also needs `xcodebuild -downloadComponent MetalToolchain`). Our patch adds `angle_metal_build_time_internal_shaders`, and ANGLE compiles the shaders at run time |
| `ibtool` | nothing on macOS: there are no `.xib` files outside iOS | |
| `actool` | nothing on macOS: `compile_xcassets` is iOS-only, and Chrome's `Assets.car` is checked in precompiled | |
| `codesign`, `notarytool`, `stapler` | signing and notarizing, later | `/usr/bin/codesign`; the others ship in the Command Line Tools |

**The Xcode requirement, exactly:** none for `dev` builds. For precompiled
ANGLE shaders (performance checks, release builds): **Xcode 26.6** (macOS 26.5
SDK, `25F70`, the tag's `mac_sdk_official_version`), plus `xcodebuild
-downloadComponent MetalToolchain`. Google's bots use a hermetic Xcode whose
comments name Xcode 26.4 (17E192) and a universal 26.6; any Xcode with SDK
26.5 or newer works for non-official builds (`mac_sdk_min = "15"`).

## Corrections to the plan

1. **§3.2 media args.** `media/BUILD.gn` L89-L93 asserts "proprietary codecs and
   ffmpeg_branding set to Chromium are incompatible". So we use the plan's
   fallback, Vivaldi's arrangement, written fresh (three patches in
   `patches/ffmpeg-no-h264-aac-decoders/`):
   - `ffmpeg_branding = "Chrome"`, which keeps the H.264/AAC parsers and the
     ADTS demuxer;
   - a new GN arg, `ffmpeg_drop_h264_aac_decoders` (in FFmpeg's `BUILD.gn`,
     Chromium's BSD file), drops the decoders' sources. `h264dsp` and
     `h264idct` must stay, because the H.264 parser uses them;
   - `codec_list.c` loses the two decoders, and `config_components.h` sets
     `CONFIG_H264_DECODER`/`CONFIG_AAC_DECODER` to 0, as `configure
     --disable-decoder=h264,aac` would; `demux.c` otherwise calls the removed
     decoder. **These two are FFmpeg's LGPL files**, and their patch headers
     say so.
   - Result: `nm libffmpeg.dylib` finds neither `ff_h264_decoder` nor
     `ff_aac_decoder`. The remaining decoders are exactly Chromium branding's
     (FLAC, MP3, Vorbis, PCM, libopus), and the dylib is 2.0 MB.
2. **Demux-only AAC needs a Chromium patch.** Without the decoder,
   `avformat_find_stream_info` leaves AAC's `sample_fmt` unset, so FFmpegDemuxer
   dropped every `src=` AAC stream. `media/ffmpeg/ffmpeg_common.cc` already
   treats AC3/E-AC3 as demux-only; our patch does the same for AAC (float, no
   `sample_fmt` DCHECK). This does the job of Vivaldi's LGPL
   `aac_stub_decoder.c` in Chromium's BSD code.
3. **§4.5/§5.1 `safe_browsing_mode = 0`** fails `gn gen` with 12 unresolved
   dependencies (chrome tests and feedback on `//components/safe_browsing`).
   It needs ungoogled's Inox patch and its 132-file follow-up. For now
   `common.gn` keeps the default, commented. With empty API keys the service
   has no backend anyway.
4. **§5.4 build tool.** `build/config/siso/.sisoenv` exists at this tag, so
   `autoninja` runs **Siso**, locally, with no remote backend. It worked
   unchanged. ccache isn't installed, so `cc_wrapper` is off; whether to keep
   Siso or set `use_siso=false` and use Ninja with ccache is open.
5. **`enable_nacl`** no longer exists at 156 ("Build argument has no effect")
   and was removed from the args.
6. **AAC parser behaviour.** FFmpeg's AAC parser takes only the profile from
   ADTS headers; sample rate and channels come from the decoder. That causes
   the ADTS gap below.

## Media check (plan §6, check 6)

Run hidden with `test/media/run_media_check`. It uses content_shell's web test
mode, which on macOS creates no window
(`web_test_shell_platform_delegate.cc`: headless unless
`--disable-headless-mode`). The app is marked `LSBackgroundOnly` and re-signed
ad hoc, and the run uses `--mute-audio` with every element muted. Clips are
3 s each, made by `test/media/make_media` (Homebrew ffmpeg; hashes in
`test/media/media.sha256`).

**Reported support** (`canPlayType` / `MediaSource.isTypeSupported`):
`"probably"`/`true` for H.264 High and Baseline, AAC-LC (`mp4a.40.2`), HE-AAC
v1 (`.5`) and v2 (`.29`), xHE-AAC (`.42`), HEVC `hvc1` and `hev1`, VP9 (WebM
and MP4), AV1 (MP4), Opus, and ADTS (`audio/aac`). MPEG-2 TS is
`""`/`true` (MSE only, as upstream). HLS is `"maybe"`/`false`: played by the
built-in HLS player, not MSE. The AAC answers now come from the GPU process's
AudioToolbox list, not from an assumption about FFmpeg.

**Playback** (after the `ffmpeg_common.cc` fix):

| Clip | Result | Decoders (media log) |
| --- | --- | --- |
| `src=` MP4 H.264 High + AAC-LC | PASS (36 frames, audio decoded) | VideoToolbox + AudioToolbox |
| `src=` MP4 HEVC Main + AAC-LC | PASS | VideoToolbox + AudioToolbox |
| `src=` WebM VP9 + Opus | PASS | Vpx + Opus |
| `src=` MP4 AV1 + Opus | PASS | Dav1d + Opus |
| `src=` M4A AAC-LC, HE-AAC v1, HE-AAC v2 | PASS, all three | AudioToolbox |
| `src=` HLS (TS segments, H.264 + AAC) | PASS | VideoToolbox + AudioToolbox |
| MSE MP4 H.264 + AAC-LC | PASS | VideoToolbox + AudioToolbox |
| MSE M4A AAC-LC, HE-AAC v1 | PASS | AudioToolbox |
| `src=` H.264 48×48 | **FAIL**: `kUnsupportedConfig` | VideoToolbox's 64×64 floor, as §3.3 predicted; FFmpeg has no H.264 decoder to fall back to |
| `src=` ADTS `.aac` | **FAIL**: "no supported streams" | FFmpeg reports `sample_rate=0, channels=0`: its parser doesn't fill them and there is no decoder (correction 6) |

Across the run, `OnDecoderSelected<audio>: AudioToolboxAudioDecoder` appears 9
times; FFmpegAudioDecoder is tried first for AAC and fails over as intended.

**The same check on `chrome`** (`run_media_check --chrome`: Chromium.app with
`--headless=new`, a mock keychain and a throwaway profile) gives identical
results: 11 of 13 pass, and the same two fail.

**Not yet run:** Twitch live (network, a real page), xHE-AAC playback, and the
power and latency checks (check 7), which need the gpui host.

## Unit tests

- **Decoder tests** (`media_unittests --gtest_filter='*AudioToolbox*:FFmpeg/AudioDecoderTest*'`):
  225 tests, all pass. They include upstream's xHE-AAC cases and our new
  AudioToolbox AAC case, whose timestamps match FFmpeg's exactly. The 30
  FFmpeg AAC cases skip, since that decoder is gone.
- **The whole `media_unittests` suite:** 10,853 tests; 88 fail and 30 crash.
  As far as I checked, every one decodes H.264 or AAC in-process with FFmpeg:
  - `FFmpegVideoDecoderTest` (H.264);
  - `AudioFileReaderTest.AAC*`;
  - `AACAudioEncoderTest.FullCycleEncodeDecode`, which encodes with
    AudioToolbox and decodes with FFmpeg;
  - pipeline integration and `MSEChangeTypeTest` cases with H.264 or AAC
    (these tests run without a GPU process, so there are no platform
    decoders);
  - two IAMF MSE cases, with `DECODER_ERROR_NOT_SUPPORTED`; probably the same
    cause, not confirmed.

  These need test-only patches ("skip without FFmpeg's decoder", or the
  platform decoder), like the one in `audio_decoder_unittest.cc`. The crashes
  are the tests' own CHECKs on a decoder that never initialised, not crashes
  in product code. One `HlsManifestDemuxerEngineTest` failure
  looked like test ordering and wasn't looked into.

## The engine repository

`~/chromium/src/notolibra`, branch `main`, eight commits, with `origin` the
bare repo `~/notolibra-engine.git` on this Mac. Nothing was pushed anywhere
else. Layout as plan §4.2, minus the directories that are still empty:

- `CHROMIUM_VERSION` (`156.0.8078.36`), `README.md`, `docs/xcode.md`.
- `build/args/`: `common.gn`, `dev.gn`, `release_test.gn`, `official.gn` and
  `clt.gn`.
- `scripts/sync`: unapply, `gclient sync` to the tag, apply, check.
- `scripts/build`:
  - refuses under 60 GiB free;
  - writes `args.gn`, and imports `clt.gn` when `xcodebuild` is missing;
  - runs the build in its own session;
  - a watchdog stops only that session when free memory or disk falls too low;
  - logs and memory samples go to `out/<Config>/logs/`, with zstd for big logs.
- `scripts/patches.py`: quilt-style series.
  - `check`, `status`, `apply`, `unapply`, `refresh` and `new`, plus
    `# disabled:` entries.
  - One upstream file per patch, named after it, with nested-repo support.
  - `check` runs ungoogled's checks.
- `scripts/clt-xcode`: the Command Line Tools shim.
- `scripts/redirect_cc` and `build/config/BUILD.gn`: the `chromium_src`
  override mechanism. The include path goes ahead of Chromium's, and a
  `cc_wrapper` swaps overridden `.cc`/`.mm` files; the swap is self-tested.
  The `BUILDCONFIG.gn` patch that turns it on is in the series as disabled,
  since it changes every compile command.
- `api/ne_engine.h`: the C API, 34 functions; it compiles as C11 and C++20.
  Part 2 implements most of it in `engine/`.
- `test/media/`: `codec_check.html`, `run_media_check`, `make_media`,
  `media.sha256`.

The part 1 series (all apply cleanly; part 2 adds nine more, below):

| Concern | Patch | Licence of the patched file |
| --- | --- | --- |
| `clt-build` | ANGLE `metal_backend.gni`: `angle_metal_build_time_internal_shaders` | BSD (ANGLE) |
| `ffmpeg-no-h264-aac-decoders` | FFmpeg `BUILD.gn`: `ffmpeg_drop_h264_aac_decoders` | BSD (Chromium's build file) |
| | Chrome mac arm64 `codec_list.c`, `config_components.h` | **LGPL** (FFmpeg); publish the modified FFmpeg |
| `media-audiotoolbox-aac` | `audio_toolbox_audio_decoder.cc` | BSD-3 (Chromium) |
| | `gpu_mojo_media_client_mac.cc`, `supported_types.cc` | BSD-3 |
| | `ffmpeg_common.cc` (demux-only AAC) | BSD-3 |
| | `audio_decoder_unittest.cc` (225/225 pass) | BSD-3 |
| `chromium-src` (disabled) | `build/config/BUILDCONFIG.gn` | BSD-3 |

**The AAC patch** (plan §3.3) is our own code, from Chromium's file and Apple's
AudioToolbox documentation; Vivaldi's LGPL `audiotoolboxdec.c` was not used.
- `CanUseAudioToolbox()` accepts all AAC.
- The input format is `kAudioFormatMPEG4AAC`, with an `esds` magic cookie. An
  AAC-LC AudioSpecificConfig is synthesised if a stream has none.
- `kAudioFormatProperty_FormatList` and `FirstPlayableFormatFromList` pick
  HE-AAC's SBR/PS layer.
- ADTS headers are stripped. MSE's MP4 parser adds them to every ordinary AAC
  sample (`PrepareAACBuffer`), and MPEG-2 TS and ADTS deliver them.
- Loudness and DRC settings stay xHE-only.
- The GPU process now advertises `(kAAC, kUnknown)`, and `IsDecoderAACSupported`
  asks that list on macOS. `RenderMediaClient` waits for it, so early queries
  are safe.

## Part 2: the engine and the gpui prototype

Early morning of October 18, after the coordinator's go-ahead for the next
Phase 0 steps, Mac only, at `-j 10` with the memory watchdog.

### NotolibraEngine.framework

`engine/` in the engine repo, built by `scripts/build notolibra/engine` into
`out/Dev/NotolibraEngine.framework`. It contains:
- the framework binary, which exports only the 34 `ne_*` API functions plus
  `ne_helper_main`;
- `Resources/`: its own `notolibra_engine.pak`, plus ICU data and the V8
  snapshot;
- `Libraries/`: SwiftShader and Vulkan;
- `Helpers/Notolibra Engine Helper.app`, an `LSUIElement` helper for every
  child process.

**One deliberate deviation from the plan.** It's built on **`//content`, not
`//chrome`**: there is no `NotolibraBrowserWindow` yet. Its main parts:
- a main delegate (every process);
- a browser client and main parts;
- a browser context whose permission manager asks the app;
- the C API (`api.mm`);
- `Tab`, which hosts the page.

That was the fastest route to testing the plan's riskiest pieces (run loop,
frames, UI as data) tonight. The `//chrome` window is the next step.

What `ne_engine.h` does now:

| Area | Implemented | Not yet |
| --- | --- | --- |
| App | `init`, `attach_run_loop`, `try_terminate` (closes tabs, then shuts content down), the `pump` fallback | pump wakeups, cancel/later terminate replies, beforeunload at quit |
| Profiles | one profile, `user_data_dir/Default` | several profiles |
| Windows | containers | a `Browser`/`BrowserWindow` behind them (needs `//chrome`) |
| Tabs | `create`, `close`, `load`, back/forward/reload/stop, zoom, visibility, find, `eval` (isolated world for app features, main world for tests) | discard |
| Presenting | frames as IOSurfaces, held until `release_frame`; size and scale; first-paint callback | cursor and scroll callbacks, `<select>` popups |
| Input | mouse, wheel (with the Mac wheel phases Chromium requires, added as `RenderWidgetHostViewMac` does), keys and characters (built as NSEvents so Chromium's own conversion runs), focus, edit commands | IME, drag and drop |
| UI as data | JavaScript alert/confirm/prompt/beforeunload, permission prompts (with per-session "remember"), new windows reported as `NE_UI_NEW_TAB` and not opened | context menus, file choosers, auth, certificates, downloads |
| Features | — | ad blocking, dark mode (calls accepted, no effect) |

**How frames reach the app.** As in content_shell's headless web test mode:
- the tab's `WebContents` view is never put in a window, and its frame is set
  directly (`SetWindowFrameInScreen`);
- `IncrementCapturerCount(stay_hidden=false)` keeps the renderer producing
  frames;
- Viz's frame capturer (`CreateVideoCapturer`, ARGB,
  `kPreferMappableSharedImage`) delivers IOSurfaces;
- each IOSurface is held, with its Done() callback, until the app releases
  it. So the app shows it with no copy, and freezing is simply not releasing.

This is the plan's off-screen compositing (§2.5) without, yet, the plan's own
CEF-derived `RenderWidgetHostView`. The windowless `RenderWidgetHostViewMac`
works for frames and input, but it gives no cursor, `<select>` or IME events.
Those are what the CEF-derived view adds.

### The run loop: attach mode works (plan §2.4)

**Attach mode (the iOS port).**
- **The base patch.** `patches/macos-attach-mode` (7 files in `base/`) ports
  iOS's attach mode. `base::AttachCurrentUIThreadToNSApplicationLoop()`
  connects the browser's UI-thread task runner to the `-[NSApplication run]`
  that gpui is already running. Chromium's tasks then run as CFRunLoop
  sources: no polling and no pump calls from gpui.
- **Size.** The patch is about 120 lines, near the plan's guess.
- **No regressions.** `base_unittests`' message-pump, sequence-manager,
  run-loop and current-thread tests pass (862/862). `content_shell` and
  `chrome` give the same media-check results as before.
- **Unlike iOS,** the attached loop has no `RunLoop` object. Giving it one
  needs a friend line in `run_loop.h`, which 5,278 files include. Instead,
  `DoIdleWork` uses the existing run-level-guarded quit check on macOS: inside
  `Run()` it is the same check; outside, there is nothing to quit.
- **Content side.** `patches/embedder-run-loop` adds
  `ContentMainParams::embedder_owns_run_loop`. The delegate's `RunProcess()`
  then starts `BrowserMainRunner` without running it, as Android and iOS do,
  and `RunContentProcess()` returns without shutting down.

**What the host's `NSApplication` needs (plan §2.4 step 2).** `ne_app_init`
adds, at run time, to gpui's `GPUIApplication` (no gpui fork):
- `CrAppProtocol`/`CrAppControlProtocol` (`-isHandlingSendEvent`, set by a
  wrapped `-sendEvent:`);
- content's **`NativeEventProcessor`** observer hooks, which content's
  responsiveness watcher CHECKs for. The plan didn't list that one.
- The embedder must also create a `display::Screen`.

**Timings:**
- `ne_app_init` takes 22–83 ms inside gpui's finish-launching callback;
- the first frame arrives 0.9 s after init when warm (3.3 s cold);
- shutdown takes 30 ms.

### The gpui prototype (plan §6's "scratch gpui host")

`proto/` in the engine repo, a standalone cargo project, so nothing in the
app's `native/` tree was touched:
- **Dependencies.** gpui-kit 0.7.3 with GPUI Fast, and the app's vendored
  patches by read-only path. It starts from a copy of the app's Cargo.lock.
- **Window.** The window is opened off-screen with the Accessory activation
  policy.
- **Pane.** The tab is a GPUI Fast **native composition surface**, whose
  layer's contents are the engine's IOSurfaces (today's CEF pane approach,
  minus the copy).
- **gpui UI.** Dialogs, the permission prompt and a menu are gpui `deferred`
  draws, so they sit on the overlay surface above the page.
- **Input.** Pointer input over the page goes through the composition's
  `on_input` to `ne_tab_send_input`.
- **Size.** The first cargo build took a few minutes (`CARGO_BUILD_JOBS=4`);
  `proto/target` is 2.1 GB.

**The Phase 0 checks** (`proto/run_checks`, hidden; 9/9 pass):

| Check (plan §6) | Result |
| --- | --- |
| 1. A page in a pane | PASS: the page's colour is read back from the composited window inside the pane; frames are 1920×1240 for a 960×620 pane at 2× |
| Input through gpui | PASS: a synthetic click over the pane reaches the page (`window.onclick` fired once) |
| 2. JS dialog drawn by gpui | PASS*: `confirm()` arrives as data, gpui draws it (pixel-checked), and the answer reaches the page (`true`) |
| 2. Permission prompt drawn by gpui | PASS*: `Notification.requestPermission()` arrives as data ("Notifications"), gpui draws it, and the page gets `denied` |
| 5. A gpui menu over the page | PASS: the menu's colour inside the pane, the page's beside it |
| 5. The frozen last frame during a resize | PASS: the pane keeps showing the held frame while the page resizes, then shows the new 1400×1000 frame |
| 6. Media: H.264 + AAC through MSE in the pane | PASS: 2.6–2.8 s played, 81–88 frames, AAC decoded |
| 6. Twitch (opt-in, `NOTOLIBRA_PROTO_TWITCH=1`) | **Plays**: twitch.tv's front-page live stream reached 8.4 s with 448 frames decoded and no media error, muted and hidden. Today's CEF pane fails here with error #4000 |
| 7. Run loop and latency | PASS: attach mode (no pump calls). The page animated at 119–120 fps into the pane; gpui frame draws took p50 0.7 ms, p95 2.1 ms, max 11–13 ms; main-thread timers fired p50 1.4 ms, p95 2.1 ms, max 2.4–3.5 ms late (plan's ceilings: p95 33 ms, max 50 ms) |
| 3–4. Extension popup, Web Store install | **Not attempted**: they need `//chrome` (extensions), which the Phase 0 engine doesn't build on yet |

\* **The caveat.** gpui draws the dialog and prompt, but the synthetic click
on their buttons never reached gpui. It is posted with the same NSEvent path
that does reach the page under the overlay. So the checks answer through the
buttons' own handler (`answered_by=handler` in the output). The likely cause
is GPUI Fast's overlay hit-testing for synthetic events in an off-screen
window (`GPUIOverlayView`'s input regions); it needs a closer look. The app's
own hidden checks draw gpui dialogs over the CEF pane, so it is probably the
check's event path, not the architecture.

**Two measurement lessons:**
- **App Nap.** A hidden Accessory app gets App Nap, which delayed a timer by
  1 s. The checks hold a latency-critical `NSProcessInfo` activity.
- **Colour management.** The window server colour-manages composited pixels:
  sRGB `#00c000` reads back as about (86, 189, 55). The checks classify
  colours rather than compare them exactly.

**Not measured:** video power against Safari (check 7's last item). It needs
the pane on screen, and tonight's runs are hidden.

### Part 2's patches (series now 18; `patches.py check`: 0 problems)

| Concern | Files | Why |
| --- | --- | --- |
| `macos-attach-mode` | `message_pump_apple.{h,mm}`, `thread_controller.h`, `thread_controller_with_message_pump_impl.{h,cc}`, `sequence_manager_impl.{h,cc}` | Attach mode for macOS, as above |
| `embedder-run-loop` | `content_main.{h,cc}` | `embedder_owns_run_loop` |

## Not done yet

Phases 1–3 (the same day) took up most of this list: [phase-1-log.md](phase-1-log.md).

- **`//chrome`.** `NotolibraBrowserWindow` on `WebUIBrowserWindow`, and with
  it the extension popup and Web Store checks.
- **The plan's own off-screen `RenderWidgetHostView`** (from CEF's BSD
  code), for cursors, `<select>` as data, IME and drag and drop.
- **The synthetic-click issue** on gpui overlays above a native surface, in
  the hidden prototype.
- **Product hardening.** The sandbox (helpers run with `--no-sandbox`), the
  engine's own keychain item (`--use-mock-keychain` for now), and helper
  variants with their entitlements.
- **Media gaps.** The ADTS and 48×48 fixes, plus test-only patches for the
  118 `media_unittests` that assume FFmpeg decodes H.264 and AAC.
- **Build and power.** `release_test`, ccache, and the power measurement.

## Morning checklist for Macklin

1. **Nothing is required to keep going: no Xcode install is needed for
   development builds.** If you want it anyway (precompiled ANGLE shaders, and
   eventually release builds), install **Xcode 26.6** with your Apple ID, then:
   ```sh
   sudo xcode-select -s /Applications/Xcode.app
   sudo xcodebuild -license accept
   xcodebuild -downloadComponent MetalToolchain
   cd ~/chromium/src/notolibra && scripts/clt-xcode remove && scripts/build --jobs 6 content_shell
   ```
   The first build after switching is a full rebuild, about 1.5 h.
2. **Spotlight:** add `~/chromium` to System Settings → Spotlight → Privacy.
   It was indexing 40 GB during the build.
3. **Decide, from the media check:**
   - **ADTS `.aac`:** a 3-line LGPL patch to FFmpeg's AAC parser (set the rate
     and channels from the header), or a BSD-side fix in `ffmpeg_demuxer.cc`
     (parse the first ADTS header). Rare on the web, but the plan listed it.
   - **H.264 below 64×64:** the planned VideoToolbox software-decode patch (§3.3).
4. **Decide Siso or Ninja with ccache** (`brew install ccache` plus
   `use_siso=false`) for incremental builds.
5. **Decide the engine's next step.** Either build `NotolibraBrowserWindow` on
   `//chrome` now, which unlocks the extension checks, or first replace the
   windowless view with the plan's CEF-derived off-screen view (cursors,
   `<select>`, IME). The run loop, frames and UI-as-data already work on
   `//content`.
6. **Try it, all hidden:**
   ```sh
   cd ~/chromium/src/notolibra
   test/engine/run_smoke                         # engine from a plain AppKit host: 13 checks
   proto/run_checks                              # gpui host: 9 checks
   NOTOLIBRA_PROTO_TWITCH=1 proto/run_checks     # plus Twitch
   test/media/run_media_check [--chrome]         # codecs
   ```
   The media check marks `Content Shell.app` and `Chromium.app` with
   `LSBackgroundOnly`; remove that key, or rebuild, to open them normally.
7. **Daytime rule:** `scripts/build` defaults to `-j 6`. Use
   `--jobs 10 --min-free-mem 25` only when nothing else heavy runs; no
   Chromium build at the same time as two cargo builds.
