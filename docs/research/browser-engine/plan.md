# Notolibra's own Chromium build (option D): implementation plan

Written October 18, 2026, after the [direction change](README.md#direction-changed-october-18-2026): Macklin chose to build our own Chromium directly, with Dia's ArcCore as the model, instead of a custom CEF build. **This is a plan only.** Nothing was checked out, downloaded or built. Every Chromium fact below was read from source or docs at the pins in the next table, through the web.

It builds on the two research reports, and doesn't repeat them:
- [own-chromium.md](own-chromium.md): the `//chrome` seams, churn, Brave's layout and the effort estimate;
- [cef.md](cef.md): what CEF does, which is our reference for off-screen rendering and window hosting.

It also builds on the [Dia teardown](../teardowns/dia/README.md) and on [native/README.md](../../../native/README.md), which describes today's CEF browser pane. That pane is what our build has to replace.

## Pinned revisions

| Source | Pin | Link |
| --- | --- | --- |
| Chromium, for reading | tag `155.0.8059.85`, the Stable release for Mac on October 15, 2026 (read through the official GitHub mirror) | [tree](https://github.com/chromium/chromium/tree/155.0.8059.85) |
| Chromium's FFmpeg | `ba5e7eaea38b6a54157870e0085b2e8c75aa6bcb` (the `ffmpeg_revision` in that tag's `DEPS`) | [gitiles](https://chromium.googlesource.com/chromium/third_party/ffmpeg/+/ba5e7eaea38b6a54157870e0085b2e8c75aa6bcb) |
| WebRTC | `5bd86a2f17a35dfc986b87d058f511e45805bd1d` (the WebRTC hash chromiumdash lists for 155.0.8059.85) | [webrtc.gni](https://webrtc.googlesource.com/src/+/5bd86a2f17a35dfc986b87d058f511e45805bd1d/webrtc.gni) |
| Release channels | chromiumdash `fetch_releases` for Mac, Stable and Extended, fetched October 18, 2026 | [API](https://chromiumdash.appspot.com/fetch_releases?channel=Extended&platform=Mac&num=12) |
| CEF, as a reference | `14c5a089e8452874cb1a556dc3fde26ed2d87723` (branch 8037, the same pin as cef.md) | [osr/](https://github.com/chromiumembedded/cef/tree/14c5a089e8452874cb1a556dc3fde26ed2d87723/libcef/browser/osr) |
| ungoogled-chromium | `c7b4b99027bb6f9f33848fdbee8a319a3ba3b238` (October 15, 2026, Chromium 155.0.8059.84; still `master` on October 18) | [series](https://github.com/ungoogled-software/ungoogled-chromium/blob/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238/patches/series) |
| ungoogled-chromium-macos | `b1238bb72b02cd36219991d9029c1c65183ea295` | [flags.macos.gn](https://github.com/ungoogled-software/ungoogled-chromium-macos/blob/b1238bb72b02cd36219991d9029c1c65183ea295/flags.macos.gn) |
| Vivaldi | source tarball 8.2.4133 (August 28, 2026), read file by file through the **unofficial** mirror `KaKi87/vivaldi-source` at `596f2dd90686f2271e16daa74c46ee4a5b348a7e` | [vivaldi.com/source](https://vivaldi.com/source/), [mirror](https://github.com/KaKi87/vivaldi-source/tree/596f2dd90686f2271e16daa74c46ee4a5b348a7e/vivaldi-source/platform_media) |
| brave-core | `40baf8d82851b7e05af89204e5e1f9d3995be745` (layout docs, as in own-chromium.md) and `04f511d58432ffc5b26ec684730b9be752d76aee` (GN defaults) | [patching doc](https://github.com/brave/brave-core/blob/40baf8d82851b7e05af89204e5e1f9d3995be745/docs/patching_and_chromium_src.md), [GN defaults](https://github.com/brave/brave-core/blob/04f511d58432ffc5b26ec684730b9be752d76aee/build/args/blink_platform_defaults.gni) |
| Helium (macOS) | `imputnet/helium-macos` at `20986a63e4248238b619809fceb92ce2684fcbc3` | [flags.macos.gn](https://github.com/imputnet/helium-macos/blob/20986a63e4248238b619809fceb92ce2684fcbc3/flags.macos.gn) |
| Electron | `bcc5c510df7abedb85fd11843e3607e9115c0566` (`main`, October 18, 2026) | [release.gn](https://github.com/electron/electron/blob/bcc5c510df7abedb85fd11843e3607e9115c0566/build/args/release.gn) |
| Apple | Xcode and Apple SDKs Agreement, EA2002, 06/08/2026 (SHA-256 `5e6bd16b…2a26ec`) | [xcode.pdf](https://www.apple.com/legal/sla/docs/xcode.pdf) |
| Patent pools | Via LA and Access Advance pages, read October 18, 2026 (URLs in [§3.7](#37-patents-and-licences)) | |

Evidence labels:
- **[source]**: read in source code or build files at the pin.
- **[official]**: an official document or a licensor's own page.
- **[inferred]**: my inference or estimate, not tested.

---

## Summary

1. **First release:** macOS only. It replaces today's CEF pane feature for feature and plays H.264, AAC and HEVC by having macOS decode them. Extensions and the Web Store, passwords and autofill, import, Widevine, Windows and Linux follow in that order of phases.
2. **The engine is a downloaded framework, `NotolibraEngine`.** It is pristine Chromium, built from `//chrome`, plus our own directory. Its API is a C ABI in ArcCore's object shape, implemented in C++ (Objective-C++ on macOS), and a Rust crate wraps it for gpui.
3. **The browser process runs inside the Notolibra app, as ArcCore does and today's CEF does.** Chromium's macOS message pump has no "attach to someone else's run loop" mode; only iOS has one. The plan is to port that iOS mode to macOS, a small `base/` patch. Polling as today's CEF pump does is the fallback.
4. **Pages reach panes by off-screen compositing, as today.** Our own `RenderWidgetHostView` is adapted from CEF's BSD-3 off-screen view. Chromium's frame capturer hands us IOSurfaces, which we hold until gpui presents them, so the CPU copy goes away. A native `NSView` was the other candidate. Compositing wins on pane animations, overlays, snapshots and previews, and because it avoids three separate window-hosting implementations. Its costs are input method editors, drag and drop, accessibility and video power, and each is scheduled below.
5. **Chrome's interface surfaces become data, Dia's way.** `notolibra/browser/ui/` has one file per upstream factory: permission prompt, JavaScript dialogs, context menu, file chooser, autofill popup, install prompt and so on. A surface we haven't built yet is a stub that declines.
6. **Media.** Use `proprietary_codecs=true` with an FFmpeg that has **no H.264 or AAC decoder** (`ffmpeg_branding="Chromium"`, or Vivaldi's trick of deleting those two decoders from the Chrome configuration), `media_use_openh264=false`, and FFmpeg built as a separate library for the LGPL.
   - **Video** needs no new code: Chromium already decodes H.264 and HEVC with VideoToolbox on macOS.
   - **AAC** needs one change. Chromium's AudioToolbox decoder handles only xHE-AAC, so we extend it to ordinary AAC.
   - **Vivaldi's macOS AAC code is a fork of FFmpeg's**, under the LGPL. We read it but don't take it.
7. **Licensing is a counsel question.** Via LA's AVC (H.264) licence charges nothing for the first 100,000 units a year. Its AAC licence has no free tier ($0.98 a unit, plus a $15,000 or $1,000 initial fee). Access Advance lists "All HEVC Software" at $1.111 a copy. Neither Apple nor Microsoft says anywhere whether apps that decode through the OS need their own licence.
8. **Builds.** The Mac builds macOS; Apple's licence rules out building macOS on Linux. The Fedora desktop has 8 cores and 31 GB, which is enough for Linux development builds. Two kinds of build need a bigger or Windows machine:
   - official Windows builds, where Chromium budgets 45 GB of memory for each ThinLTO link;
   - packaging the Windows toolchain, which has to be done on a Windows machine before Linux can cross-build Windows at all.
9. **Updates.** Follow Extended Stable (every 8 weeks) and take security releases in between, about weekly.
10. **Effort.** Replacing CEF on macOS takes about 6–9 months. Windows and Linux add 4–7 months, and extensions with the Web Store another 3–5. After that, keeping current costs 25–40% of the time.

### Phase 0 started (October 18, 2026)

The first checkout and build ran overnight on the Mac, at `156.0.8078.36`; [phase-0-log.md](phase-0-log.md) has the measurements and the morning checklist. What it changed here:
- **No Xcode.app is needed for development builds.** The Command Line Tools 26.6 carry the tag's exact SDK (26.5, `25F70`). `content_shell` built in 89 minutes at `-j 10` and plays H.264, HEVC and AAC through macOS.
- **§3.2:** Chromium asserts that `proprietary_codecs` needs Chrome-branded FFmpeg, so the build uses the fallback (Vivaldi's arrangement, written fresh). Demux-only AAC also needs a small `ffmpeg_common.cc` patch.
- **§4.5, §5.1:** `safe_browsing_mode = 0` needs ungoogled's patches before `gn gen` resolves; it stays at the default for now.
- **§5.4:** `autoninja` builds with Siso at this tag, not Ninja.
- **§2.4–§2.6, part 2:** a first NotolibraEngine.framework (on `//content`, not yet `//chrome`) runs inside a gpui window. The UI thread is attached to gpui's run loop with no polling (iOS's attach mode ported, about 120 lines in `base/`). Pages reach a GPUI Fast pane as IOSurfaces with no copy, and JS dialogs and permission prompts arrive as data. Live Twitch plays. The extension checks wait for the `//chrome` window.

### Phases 1–3 started (October 18, 2026)

Daytime work after Macklin's "lets go ahead and replace CEF with this as our web browser"; [phase-1-log.md](phase-1-log.md) has the details. What it changed here:
- **Phase 1:** the app's browser pane ran on CEF or NotolibraEngine (`NOTOLIBRA_BROWSER_ENGINE`), behind one interface, until CEF was removed the same day (below). The engine is loaded with `dlopen` through hand-written bindings (`engine-sys` of §2.1; the safe `engine` crate is the app's `browser_engine` module for now, and there is no fake engine yet).
- **§2.5, the off-screen view:** instead of porting CEF's view (which brings its own compositor and about 580 lines of Viz patches), the engine keeps Chromium's `RenderWidgetHostViewMac` and takes over its NSView interface (`remote_cocoa::mojom::RenderWidgetHostNSView`) with a small patch: cursors, `<select>` and input methods become data. Frames stay Viz's captured IOSurfaces at 120 fps.
- **§2.6 and §4.6:** the v1 surfaces are data and drawn by gpui (dialogs, permissions, `<select>`, context menus, file choosers, HTTP sign-in, certificate errors, downloads, new windows, favicons). Network blocking is a `URLLoaderFactory` proxy on the IO thread, not a throttle (browser-side throttles see only navigations); scriptlets, element hiding and Dark Reader are document-start scripts sent with each frame's commit over Mojo, run in the main world as now.
- **Phase 2:** persistent profile storage, the engine's own keychain item, and the sandbox are on. Every existing browser check passes on the new engine.
- **Phase 3's gate (making it the default):** wheel scrolling reaches 120 Hz (CEF 60) and typing and memory are on par, but first paint is 2–4 times slower in the development engine build, where Blink's DOM work is 6.7 times slower; a `release_test` build decides it.

### CEF replaced (October 18, 2026)

Macklin: "you can go ahead and remove CEF and replace with our own chromium", accepting the development engine's slower first paint. **NotolibraEngine is the native app's only browser engine as of October 18, 2026.** CEF, cef-rs, CEF's helper app, the `NSApplication` protocols CEF needed, its renderer-side scriptlet and Dark Reader code, the CPU frame copy and `NOTOLIBRA_BROWSER_ENGINE` are deleted; the bundle crate has its own app-bundle code. [phase-1-log.md](phase-1-log.md) lists what went, the checks after removal and the measurements. What it changed here:
- **§2.1, §2.2:** there is no fallback engine. An app without the framework starts with empty browser panes.
- **§2.5:** the view bridge on Chromium's Mac view is confirmed as the off-screen view.
- **§4.6, keychain:** unsigned development builds use Chromium's mock keychain (no prompt after each rebuild); builds signed with a Team ID use the engine's own item. `NOTOLIBRA_ENGINE_KEYCHAIN=real|mock` overrides.
- **Phase 3's gate** is passed by decision rather than measurement; the optimized `release_test` build, measured afterwards, brings first paint to within about 50–80 ms of CEF on warm loads (Wikipedia 300, 132, 168 ms against CEF's 384, 100, 100; rust-lang.org 516, 64, 64 against 460, 40, 36), with 120 Hz scrolling, typing on par and less memory (929 against 1,050 MB). The remaining DOM gap (150 against 104 ms) is what Chrome's official configuration adds (PGO, ThinLTO). Two fixes made non-component builds work: the helper loads the framework with `dlopen` after PartitionAlloc's early zone registration (§2.3), and a patch gives binaries an rpath to the shared FFmpeg library (`nonbundled-ffmpeg-rpath`).

---

## 1. Goal and scope

### The first shipping version (v1, macOS)

It must do everything today's CEF pane does ([native/README.md](../../../native/README.md#how-it-fits-together)), on our own engine:
- **Panes.** Pages render in workspace panes. They move between panes and freeze to their last frame while anything moves, as `BrowserPane::freeze` does now.
- **Input.** Pointer, wheel, keys, ⌘ edit commands and cursors work. gpui draws the scrollbar.
- **No white flash.** A new page is revealed only once it has painted.
- **UI drawn by gpui.**
  - JavaScript dialogs;
  - `<select>` popups;
  - **new in v1:** permission prompts, context menus, file pickers, HTTP sign-in, certificate errors and external-protocol prompts;
  - **new in v1:** downloads, which today don't exist in the pane.
- **Ad blocking, built in and on by default.** It covers network blocking, element hiding, uBlock Origin's scriptlets and redirect files, the blocked count, and the per-site switch.
- **Dark mode for web pages.** Dark Reader is on by default, with its popover and settings.
- **New in v1:**
  - **H.264, AAC and HEVC** in `<video>`, Media Source Extensions (MSE) and WebCodecs, so Twitch plays;
  - **the sandbox on** (today's CEF pane runs with `no_sandbox`);
  - **a keychain item of our own** (today's pane uses `--use-mock-keychain`).
- **Shipping:**
  - the engine is downloaded as a signed, notarized component, not bundled;
  - security updates ship about weekly.

### Later phases

| Item | Phase | Why later |
| --- | --- | --- |
| Windows, then Linux (X11 and Wayland) | 4 | macOS proves the architecture first. Off-screen compositing makes the ports mostly frame transport and input. |
| Chrome extensions and the Chrome Web Store | 5 | The largest UI surface. The Web Store terms need a legal check ([README](README.md#findings-that-apply-to-both)). |
| Passwords and autofill (Chrome's managers, drawn by gpui), and import from other browsers | 6 | Seams exist (own-chromium.md §2.2). Chrome-profile import is ours to write, as Dia did. |
| Widevine | 7 | Needs Google's licence agreement before any engineering ([own-chromium.md §5](own-chromium.md#5-google-service-constraints-for-a-third-party-build)). |
| Side panel, picture-in-picture window, print preview, WebAuthn and payments dialogs | as needed | Dia still lets Chrome draw several of these ([chromium-changes.md](../teardowns/dia/chromium-changes.md#summary)). |

### Not in scope

- Chrome sync: it is closed to Chromium derivatives. Sync stays Notolibra's own.
- Google's Safe Browsing: its free API is non-commercial. We would need Web Risk or nothing; that is a separate decision.
- Google sign-in.
- Chrome's own settings, history, bookmarks and new-tab pages. Notolibra draws these, or makes them notes.

---

## 2. Architecture

### 2.1 Layers

```
Notolibra app (Rust + gpui)                          this repo, native/
  browser applet: panes, toolbar, dialogs, menus, popovers (gpui)
  crate `engine`      safe Rust API, events into gpui's executor, a fake engine for tests
  crate `engine-sys`  bindgen output of ne_engine.h (checked in)
──────────────────────────── C ABI, versioned ────────────────────────────
NotolibraEngine.framework (downloaded)              separate repo, built from Chromium
  notolibra/api/      ne_engine.h + its C++ implementation (Objective-C++ on macOS)
  notolibra/browser/  NotolibraBrowserWindow, main parts, profiles, downloads, ...
  notolibra/browser/ui/   one file per Chrome interface factory (Dia's arc/browser/ui/)
  notolibra/browser/osr/  our RenderWidgetHostView and WebContentsView (from CEF's, BSD-3)
  notolibra/renderer/ ad-block agent, scriptlets, Dark Reader host, paint and scroll reports
  notolibra/components/ad_block/   adblock-rust, vendored the Chromium way
  //chrome, //content, //media ... pristine Chromium plus chromium_src overrides and small patches
  Helpers/ Notolibra Engine Helper (Renderer, GPU, Plugin, Alerts) + Chromium's Aperitif variants
```

### 2.2 The embedding API

**Shape.** We copy ArcCore's object graph ([native-shell.md §1.1](../teardowns/dia/native-shell.md#11-the-facade-is-an-obj-c-arc-api-o)), with C handles in place of Objective-C classes:

| ArcCore | Ours | v1? |
| --- | --- | --- |
| `ArcBrowserApplication`: `initialize(config)`, `run()`, `tryToTerminate`, `createBrowserContext` | `ne_app`: `ne_app_init(config)`, `ne_app_attach_run_loop()`, `ne_app_try_terminate()` (cancel, now or later), `ne_profile_open(path)` | yes |
| `ArcBrowserContext`: preferences, history, downloads, effects, extensions | `ne_profile`: prefs, downloads, site settings, ad-block and dark-mode state; history and bookmarks later | partly |
| `ArcBrowser`, one per window | `ne_window`, one per gpui window. It is a real `Browser` of type normal behind our `NotolibraBrowserWindow`. | yes |
| `ArcWebContents`: navigation, zoom, find, capture, `executeJavascript(script, reason:)` | `ne_tab`: load, back, forward, reload, stop, zoom, find, capture, `ne_tab_eval(script, reason)`, visibility, discard | yes |
| `createPaneHostView`, `attachToPaneHostView` | `ne_tab_set_presenter(tab, presenter)`: frames and input, see [§2.5](#25-how-a-tab-reaches-a-pane) | yes |
| `ArcWebContentsUIDelegate`, about 60 callbacks | `ne_ui_delegate`: requests as tagged value structs, each with an id; the app answers with `ne_ui_respond(id, …)` | the v1 list in [§2.6](#26-chromes-interface-surfaces-as-data) |
| `ArcBrowserContextExtensions`, toolbar actions | `ne_extensions`: list, actions, popups, install prompt | phase 5 |
| `ArcFeature` flags, `ArcBrowserContextEffects` | `ne_features` and per-host effects; Dark Reader and the ad blocker use these | yes |

**The rules that make it cheap to keep.** These come from ArcCore's discipline and from what the CEF boundary taught us:
- **No Chromium type crosses the boundary.** It carries opaque handles, UTF-8 strings, plain structs and callbacks.
- **Every call is on the main thread** (ArcCore marks its whole API `NS_SWIFT_UI_ACTOR`). Results come back through completions.
- **Calls are asynchronous wherever Chromium is.** Then the browser process could later move out of the app process without changing the API ([§2.3](#23-process-model)).
- **The API is versioned.** The app checks `ne_api_version()` before using a downloaded engine. A struct starts with its own size, so fields can be added without breaking older callers. CEF's [API versioning](https://github.com/chromiumembedded/cef/blob/14c5a089e8452874cb1a556dc3fde26ed2d87723/docs/api_versioning.md) is the model.
- **The framework exports only `ne_*` symbols.** It uses an export list, as ArcCore exports 259 symbols ([chromium-changes.md](../teardowns/dia/chromium-changes.md)). Chromium's own Rust, with its own standard library, stays hidden from the app's Rust [inferred].
- **The same header on every OS.** Only `presenter` and the window handles differ by platform.
- **A fake engine in Rust implements the `engine` crate's trait.** The browser applet's interface and its hidden checks then run without Chromium. This is Dia's `MockBrowser` and the "every platform service has a fake" rule in [cross-platform-core.md](../../cross-platform-core.md#rules-that-keep-per-os-maintenance-small).

**Why a C ABI and not Objective-C++.** The consumer is Rust, not Swift. A C header works the same on every OS, and bindgen reads it directly. Objective-C++ appears only inside the macOS implementation. This matches the brief ("C/Objective-C++; C++ on Windows and Linux") with one header on top [inferred].

**Size.** own-chromium.md estimates 3–5k lines of C++ for the boundary and 5–10k of Rust, within 20–35k lines of C++ in total [inferred].

### 2.3 Process model

- **Chromium's usual processes.** The browser process plus renderer, GPU, network, utility and audio processes, launched from helper apps inside the framework: Renderer, GPU, Plugin and Alerts, plus Chromium's own Aperitif variants ([native-shell.md §2](../teardowns/dia/native-shell.md#2-process-model)). The renderer helper gets `allow-jit`, from Chromium's [`helper-renderer-entitlements.plist`](https://github.com/chromium/chromium/blob/155.0.8059.85/chrome/app/helper-renderer-entitlements.plist) [source].
- **The browser process is the Notolibra app process.** That is how ArcCore and today's CEF pane both work. It keeps calls direct, keeps frames in one address space, and keeps the API simple.
- **The other option is a separate engine host process,** with gpui talking to it over IPC. It would protect the note editor from crashes in Chromium's browser process. It would also keep Chromium's UI-thread work off gpui's main thread. That matters because CEF's pump already shows up in pane frame times ([native/README.md](../../../native/README.md#pane-workspace), "with a page on screen"). The costs:
  - a second IPC layer;
  - IOSurface handles passed between processes;
  - one more process to sign and update.
- **Decision.** Run in-process for v1, with the API kept asynchronous ([§2.2](#22-the-embedding-api)). Phase 0 measures editor latency while a page plays video. Move the browser process out only if the editor misses its ceilings (input-to-frame p95 under 33 ms, no event over 50 ms) because of Chromium's UI thread, or if browser-process crashes prove common [inferred].

### 2.4 Run loop and `NSApplication` (the `CrAppProtocol` question)

What Chromium requires, from source:
- **`CrAppProtocol` is a single method,** `-isHandlingSendEvent` ([message_pump_apple.h L51-L58](https://github.com/chromium/chromium/blob/155.0.8059.85/base/message_loop/message_pump_apple.h#L51-L58)). If `NSApp` adopts it, Chromium uses `MessagePumpCrApplication`; otherwise `MessagePumpNSApplication` (L395-L411). [source]
- **macOS has no attach mode.** Attaching a pump to a run loop that someone else is already running (`Attach`/`Detach`) is compiled only for iOS (L84-L88, `MessagePumpUIApplication`). [source]
- **What macOS does instead.** `MessagePumpNSApplication::DoRun` calls `[NSApp run]` if the app isn't running yet. If it is, it spins its own `nextEventMatchingMask:` loop ([message_pump_apple.mm L775-L804](https://github.com/chromium/chromium/blob/155.0.8059.85/base/message_loop/message_pump_apple.mm#L775-L804)). [source]
- **`//chrome` assumes it owns the application,** in two places:
  - `ChromeMainDelegate` calls `RegisterBrowserCrApp()` ([chrome_main_delegate.cc L1864](https://github.com/chromium/chromium/blob/155.0.8059.85/chrome/app/chrome_main_delegate.cc#L1864)), which `CHECK`s that `NSApp` is a `BrowserCrApplication` ([chrome_browser_application_mac.mm L39-L45](https://github.com/chromium/chromium/blob/155.0.8059.85/chrome/browser/chrome_browser_application_mac.mm#L39-L45));
  - `ChromeBrowserMainPartsMac::PreCreateThreads` `CHECK`s that `NSApp.delegate` is nil, installs Chrome's `AppController` and builds Chrome's main menu ([chrome_browser_main_mac.mm L151-L166](https://github.com/chromium/chromium/blob/155.0.8059.85/chrome/browser/chrome_browser_main_mac.mm#L151-L166)). [source]
- **gpui owns the run loop too.** It registers its own `GPUIApplication`, sets its own delegate, and calls `[NSApp run]` ([cef.md](cef.md#host-side-preconditions-from-source)). Today's prototype adds Chromium's protocol methods to `GPUIApplication` at startup (`src/mac_app.rs`) and drives CEF with an external pump: on request, after the delay CEF asks for, and at least every 1/30 s. [source, native/README.md]

The plan:
1. **Our `ChromeMainDelegate` and `ChromeBrowserMainPartsMac` overrides** skip `RegisterBrowserCrApp()`, `AppController` and Chrome's main menu. They are `chromium_src` overrides of those two files, or one-line hooks in them. gpui keeps the application object, its delegate and the menu bar.
2. **Keep adding `isHandlingSendEvent`/`setHandlingSendEvent:` to `GPUIApplication` at startup,** as the prototype does now. Its `sendEvent:` sets the flag. This needs no gpui fork.
3. **Port iOS's attach mode to macOS.** `ne_app_attach_run_loop()` installs the UI-thread pump's CFRunLoop sources on the main run loop that gpui is already running, the way `MessagePumpUIApplication::Attach` does on iOS. Chromium's tasks then run as run-loop sources, with no polling and no re-entrant pump calls from gpui's layout. That re-entrancy is what made "waiting for the frame inside layout" rubber-band under CEF (native/README.md). Nested `RunLoop`s still use `DoRun`'s inner loop. This is a `base/` patch of perhaps 100–200 lines [inferred]. It is the first thing Phase 0 tests.
4. **Fallback:** a CEF-style external pump. `RunUntilIdle` is driven from gpui when Chromium schedules work, as today. It is proven but jittery.
5. **Windows and Linux.** Chromium's UI pump there is a Win32 message loop, or a glib/epoll loop on Linux. gpui runs its own loop on each. Start with the external pump, which CEF supports on both. Attach later if it measures badly [inferred].

**Initialization order.** gpui starts first. In its finish-launching callback the app calls `ne_app_init`, which runs `ContentMainRunner` and `BrowserMainRunner::Initialize()` on the main thread, then `ne_app_attach_run_loop()`. At quit, `ne_app_try_terminate()` lets Chromium close tabs and run `beforeunload`, then `BrowserMainRunner::Shutdown()`, before gpui exits. ArcCore's `tryToTerminate` returns cancel, now or later for the same reason ([native-shell.md](../teardowns/dia/native-shell.md#12-headers-grouped-by-concern)) [inferred].

### 2.5 How a tab reaches a pane

Two candidates:
- **A native `NSView` child.** The tab's `WebContentsView` `NSView` is added inside a GPUI Fast composition surface, as `content_shell` does ([shell_platform_delegate_mac.mm](https://github.com/chromium/chromium/blob/155.0.8059.85/content/shell/browser/shell_platform_delegate_mac.mm)) and as Dia does with `attachToPaneHostView`.
- **Off-screen compositing.** Chromium renders without a window, Viz's frames arrive as shared GPU surfaces (an IOSurface on macOS), and gpui composites them. This is what the CEF pane does today.

| | Native `NSView` child | Off-screen compositing |
| --- | --- | --- |
| **Pane animations** (springs, maximize, toggles, drag) | The view can't follow gpui's per-frame transforms or clipping. Every motion needs a snapshot swap, which is Dia's `PaneTransitionSnapshotView` and the freeze we already do. | The page is a texture. gpui can draw it at any rectangle, clip and corner radius on the same frame, and freezing just stops taking new frames. |
| **Overlays over pages** (menus, dialogs, popovers, drag previews, the floating timer) | Works on macOS through GPUI Fast's ordered surfaces (native views sit between content and overlays). On other OSes it depends on DirectComposition, Wayland subsurfaces and X11 child windows, which have no transparency without a compositor ([README](README.md#findings-that-apply-to-both)). | Ordinary gpui drawing on every OS. |
| **Snapshots, previews, overviews, pages in 3D views** | Each needs `CopyFromSurface` or a capturer, asynchronously. | Every frame is already a texture. This is why the prototype moved to off-screen rendering (cross-platform-core.md). |
| **Windows and Linux hosting** | Aura in a foreign window. own-chromium.md rates it the biggest unknown; Wayland needs subsurfaces. | The same view on every OS. CEF's frame capture already hands out IOSurface, DXGI and dma-buf handles ([video_consumer_osr.cc](https://github.com/chromiumembedded/cef/blob/14c5a089e8452874cb1a556dc3fde26ed2d87723/libcef/browser/osr/video_consumer_osr.cc#L34-L72), Windows/Apple/Linux branches) [source]. |
| **Resize** | Chromium's own CoreAnimation transaction sync. | Today's one-frame wiggle, which Dia and Helium show too. With our own pump we can try holding gpui's frame for the page's new-size frame ([§6 Phase 2](#phase-2-feature-parity-with-the-cef-pane-macos)). |
| **Input, input method editors, drag and drop** | Native, for free. | Forwarded by hand. Pointer and keys are done today. Input method editors (`ImeSetComposition`/`ImeCommitText`) and drag and drop are still to do. |
| **Accessibility** | Native. VoiceOver reads the page. | Chromium's `ui::AXTree` has to be bridged into gpui's accessibility. Today's CEF pane has none either, so this is parity, not a regression. |
| **Video power** | macOS can scan video IOSurfaces straight out as overlays. | Each frame is composited by gpui, which costs GPU time and battery during video. Measure it in Phase 0. |
| **Protected video (Widevine)** | Normal. | Unverified. It may need the native path for protected streams (phase 7). |

**Recommendation: off-screen compositing on every OS, with nothing native in v1.** Three reasons:
1. **Pane animations.** They are a deliberate product choice (native/README.md "Motion"), and only off-screen compositing lets a page take part in them.
2. **Overlays and snapshots.** These become plain gpui work with nothing platform-specific.
3. **One hosting implementation instead of three.** Window hosting is the riskiest per-OS part of option D, and this removes it.

The costs are known and bounded, and they are already the state of today's pane. A native view stays as a measured fallback, cheap on macOS, but only if Phase 0's video power or latency checks fail [inferred].

**How it is built.**
- **Our view classes.** `notolibra/browser/osr/` holds a `RenderWidgetHostViewBase` subclass and a `WebContentsView`, adapted with notices from CEF's BSD-3 [`render_widget_host_view_osr.cc`](https://github.com/chromiumembedded/cef/blob/14c5a089e8452874cb1a556dc3fde26ed2d87723/libcef/browser/osr/render_widget_host_view_osr.cc) (1,944 lines) and `web_contents_view_osr.cc`. CEF's [BSD licence](https://github.com/chromiumembedded/cef/blob/14c5a089e8452874cb1a556dc3fde26ed2d87723/LICENSE.txt) permits this; we record the upstream revision.
- **Frames.** They come from `RenderWidgetHostView::CreateVideoCapturer()` with ARGB format and `BufferFormatPreference::kPreferMappableSharedImage`, as CEF does (video_consumer_osr.cc L34-L72) [source]. Unlike CEF, we keep the capturer's buffer until gpui has presented it, then release it. That removes today's roughly 1 ms CPU copy into our own IOSurfaces ([native/README.md](../../../native/README.md#how-it-fits-together)) [inferred].
- **Presenting.** The IOSurface goes to GPUI Fast's composition surface (an `ExternalGpu` surface, or a layer's contents), pinned top-left as today.
- **Input.** Through `RenderWidgetHost::ForwardMouseEvent`, `ForwardWheelEvent` and `ForwardKeyboardEvent` [source: [render_widget_host.h](https://github.com/chromium/chromium/blob/155.0.8059.85/content/public/browser/render_widget_host.h)]. gpui's `WindowComposition::on_input` already routes pointer events.
- **`<select>` as data on macOS.** macOS builds use external popup menus (`use_external_popup_menu = is_android || (is_apple && use_blink)`, [features.gni L10](https://github.com/chromium/chromium/blob/155.0.8059.85/content/public/common/features.gni#L10)). The page's `<select>` therefore arrives as a list of items through `ShowPopupMenu` ([render_view_host_delegate_view.h L137-L151](https://github.com/chromium/chromium/blob/155.0.8059.85/content/browser/renderer_host/render_view_host_delegate_view.h#L137-L151)). gpui draws it as a menu and answers `DidAcceptIndices` or `DidCancel` [source]. On Windows and Linux the popup is a renderer-drawn widget. Show its frames as today, or try turning on external popup menus there too [inferred].
- **Later, on macOS only.** Chromium's GPU process already draws pages as CoreAnimation layer trees shared through a `CAContext`. Hosting that layer (`CALayerHost`) inside a GPUI Fast surface would avoid capture altogether. It's worth a look if capture latency or video power disappoints [inferred].

### 2.6 Chrome's interface surfaces as data

**The pattern is Dia's.** Its `arc/browser/ui/` has one file per Chrome interface factory, named after the upstream Views file it replaces ([chromium-changes.md](../teardowns/dia/chromium-changes.md#dias-own-code-the-arc-tree)). Ours is `notolibra/browser/ui/`. Each file does three things:
1. implements the upstream abstract interface, or the free factory function;
2. turns the request into a value struct and sends it through `ne_ui_delegate`;
3. turns the app's answer back into the upstream callback.

**Swapping in our implementations.** The upstream factory definition lives in a Views `.cc`. We either exclude that file from the build and compile ours (a build-file patch, as Dia leaves Chrome's Views files out), or override it through `chromium_src`. Anything not yet implemented is a stub that declines and logs, so Chrome's own Views dialog never appears.

**The browser window.** `NotolibraBrowserWindow` implements `BrowserWindow`, which has about 90 methods, and `BrowserWindowInterface`. It starts from Chromium's own second implementation, `WebUIBrowserWindow` (about 4,800 lines, 54 stubs at main [own-chromium.md §2.1](own-chromium.md#21-the-big-one-browserwindow)). It is selected in [`browser_window_factory.cc` L30-L39](https://github.com/chromium/chromium/blob/155.0.8059.85/chrome/browser/ui/views/frame/browser_window_factory.cc#L30-L39), which already branches to `WebUIBrowserWindow`: we add one branch [source].

**Tab order.** A gpui window owns one normal `Browser`, and its tab strip mirrors the window's browser tabs. The gpui workspace decides their order, as Dia's Swift sidebar owns tab groups.

Surfaces, their seams and their phase:

| Surface | Seam (own-chromium.md §2.2 unless linked) | Phase |
| --- | --- | --- |
| JavaScript alert, confirm, prompt, beforeunload | `content::JavaScriptDialogManager` through `WebContentsDelegate` | 1 |
| Permission prompts (camera, microphone, location, notifications, clipboard…) | `CreatePermissionPrompt()` plus `PermissionPrompt::Delegate` | 1 |
| Page context menu | `RenderViewContextMenu`'s `ui::SimpleMenuModel`, serialised (ArcCore's `ArcMenuModel`); one patch where the toolkit menu is made | 1 |
| File pickers | `ui::SelectFileDialog` factory; a gpui-styled panel. Chromium's own `NSOpenPanel` is acceptable for v1 | 1 |
| `<select>` | `ShowPopupMenu` (above) | 1 |
| HTTP sign-in, client certificates, certificate errors, external protocols, hung renderer | `LoginHandler::Create`, per-dialog factories, `WebContentsDelegate` | 1 |
| Downloads | `DownloadCoreService` plus our downloads model. The `BrowserWindow` download bubble methods are stubs | 1 |
| Find in page, zoom, fullscreen, pointer lock | `WebContents::Find`, the zoom controller, `ExclusiveAccessContext` from `BrowserWindow` | 1 |
| New windows and popups | `WebContentsDelegate::AddNewContents` → a new pane tab | 1 |
| Screen-share picker, colour chooser, print | `DesktopMediaPicker::Create`, `ColorChooser`, print: Chrome's dialogs at first | later |
| Extension action popups, toolbar actions, extensions menu | `ExtensionsContainer` (9 methods), `ExtensionActionDelegate::TriggerPopup`. The popup's `WebContents` uses our off-screen view inside a gpui popover | 5 |
| Extension install and uninstall prompts | `ExtensionInstallPrompt::GetDefaultShowDialogCallback` | 5 |
| Autofill suggestions | `AutofillPopupView::Create` | 6 |
| Password and autofill save bubbles | `PasswordsModelDelegate`, `AutofillBubbleHandler`; a few show and close calls are hard-wired to Views | 6 |
| Side panel, picture-in-picture window, WebAuthn, payments | Views-bound today | as needed |

**Remove what we replace.** Dia dropped about three-quarters of Chrome's Views interface (`chromium-changes.md`). That shrinks the binary and the rebase surface. Our v1 still compiles Views, since on macOS `//chrome` is built with `toolkit_views`. Phase 3 onward excludes the Views directories we replace (tab strip, toolbar, omnibox, frame, location bar, app menu…) one build-file patch at a time [inferred].

---

## 3. Media

### 3.1 What upstream already provides

- **`proprietary_codecs` is off unless the build is Chrome-branded** or for Cast ([build/config/features.gni L31-L32](https://github.com/chromium/chromium/blob/155.0.8059.85/build/config/features.gni#L31-L32)). That is why prebuilt CEF has no H.264. [source]
- **What `proprietary_codecs` turns on** ([media/media_options.gni](https://github.com/chromium/chromium/blob/155.0.8059.85/media/media_options.gni)) [source]:
  - the HLS demuxer (L121-L122);
  - the HEVC parser and hardware decoder on Windows, Apple, Android and Linux (L124-L129);
  - HEVC demuxing (L151-L157);
  - the MPEG-2 TS parser for MSE (L159-L161);
  - OpenH264, Cisco's H.264 library, which Chromium builds from source and uses for software H.264 encoding (L56-L61).
- **What Chrome branding adds to FFmpeg.** The branding comes from `ffmpeg_branding`, which defaults to `"Chrome"` only for Chrome-branded builds ([ffmpeg_options.gni L10-L25](https://chromium.googlesource.com/chromium/third_party/ffmpeg/+/ba5e7eaea38b6a54157870e0085b2e8c75aa6bcb/ffmpeg_options.gni)). Compared with Chromium branding (`chromium/config/{Chrome,Chromium}/mac/arm64/`), it adds exactly five components: [source]
  - the `h264` decoder;
  - the `aac` decoder;
  - the `h264` and `aac` parsers;
  - the `aac` demuxer.
  - Both brandings build the `mov` (MP4) demuxer.
  - **Neither has an HEVC decoder.** HEVC is always decoded by the platform.
- **VideoToolbox already decodes H.264, HEVC, VP9 and AV1** ([video_toolbox_video_decoder.cc](https://github.com/chromium/chromium/blob/155.0.8059.85/media/gpu/mac/video_toolbox_video_decoder.cc)). It runs in the GPU process ([gpu_mojo_media_client_mac.cc L25-L52](https://github.com/chromium/chromium/blob/155.0.8059.85/media/mojo/services/gpu_mojo_media_client_mac.cc#L25-L52)). [source]
  - **H.264** needs a hardware decoder (`VTIsHardwareDecodeSupported`, L44-L46). Profiles run from Baseline to High. The smallest size is 64×64 on arm64 and 16×16 on Intel (L466-L485).
  - **HEVC** is enabled by the `kPlatformHEVCDecoderSupport` feature, which is on by default ([media_switches.cc L1210](https://github.com/chromium/chromium/blob/155.0.8059.85/media/base/media_switches.cc#L1210)). It may fall back to macOS's software decoder ("because we allow the OS software decoder", L520-L541).
- **The AudioToolbox decoder already exists, but only for xHE-AAC.** `CanUseAudioToolbox()` accepts only the xHE-AAC profile, plus AC-3 and E-AC-3 on builds that enable them ([audio_toolbox_audio_decoder.cc L34-L46](https://github.com/chromium/chromium/blob/155.0.8059.85/media/filters/mac/audio_toolbox_audio_decoder.cc#L34-L46)). The GPU process advertises only xHE-AAC (gpu_mojo_media_client_mac.cc L33-L35). Ordinary AAC (LC, HE-AAC) goes to FFmpeg. [source]
- **The decoder order.** Software decoders come first, FFmpeg's among them; the GPU process's platform decoders come after ([default_decoder_factory.cc L86-L115](https://github.com/chromium/chromium/blob/155.0.8059.85/media/renderers/default_decoder_factory.cc#L86-L115)). [source]
- **Codec reporting.** With `proprietary_codecs`, `canPlayType` and `isTypeSupported` report H.264 as supported unconditionally ([supported_types.cc L449-L450](https://github.com/chromium/chromium/blob/155.0.8059.85/media/base/supported_types.cc#L449-L450)). AAC other than xHE-AAC is reported supported without checking for a decoder (L296-L306). [source]
- **Windows.** `MediaFoundationAudioDecoder` likewise maps only xHE-AAC to Media Foundation's AAC decoder ([media_foundation_audio_decoder.cc L103-L106](https://github.com/chromium/chromium/blob/155.0.8059.85/media/filters/win/media_foundation_audio_decoder.cc#L103-L106)). Video is decoded by hardware through D3D11/D3D12 (`media/gpu/windows/d3d_*_accelerator`). [source]
- **Linux.** VA-API hardware decoding is built on x64 and arm64 with X11 or Wayland ([media/gpu/args.gni L16-L19](https://github.com/chromium/chromium/blob/155.0.8059.85/media/gpu/args.gni#L16-L19)). It is on by default when built (`kAcceleratedVideoDecodeLinux`, [media_switches.cc L1477-L1483](https://github.com/chromium/chromium/blob/155.0.8059.85/media/base/media_switches.cc#L1477-L1483)). [source]
- **WebRTC's software H.264 follows `media_use_openh264` inside Chromium.** The file warns: "CHECK THE OPENH264, FFMPEG AND H.264 LICENSES/PATENTS BEFORE BUILDING" ([webrtc.gni L158-L175](https://webrtc.googlesource.com/src/+/5bd86a2f17a35dfc986b87d058f511e45805bd1d/webrtc.gni#158)). [source]

### 3.2 GN arguments for media

In every configuration, on every OS:

```gn
proprietary_codecs = true             # MP4/MSE H.264, AAC and HEVC demuxing and parsing
ffmpeg_branding = "Chromium"          # FFmpeg gets no H.264 or AAC decoder; the OS decodes them
is_component_ffmpeg = true            # FFmpeg as its own shared library (LGPL; see 3.7)
media_use_openh264 = false            # no OpenH264 compiled in, so no H.264 encoder of our own (also turns off rtc_use_h264)
enable_platform_hevc = true           # the default once proprietary_codecs is on; stated explicitly
enable_hevc_parser_and_hw_decoder = true
enable_mse_mpeg2ts_stream_parser = true   # as ungoogled-chromium-macos sets it
enable_widevine = false               # until the Widevine licence (phase 7)
```

- **Why `is_component_ffmpeg`.** Electron builds FFmpeg this way in release builds ([release.gn](https://github.com/electron/electron/blob/bcc5c510df7abedb85fd11843e3607e9115c0566/build/args/release.gn)), for those "who have an LGPL requirement to ship ffmpeg as a dynamically linked library". [source]
- **The other browsers ship FFmpeg's decoders.** ungoogled-chromium-macos, Helium-macos and Brave all set `proprietary_codecs = true` and `ffmpeg_branding = "Chrome"` (pins above). [source]
- **The doubt about this pair.** `proprietary_codecs = true` with `ffmpeg_branding = "Chromium"` is an unusual combination, and it isn't what Vivaldi does. Without Chrome branding, FFmpeg also lacks its `h264` and `aac` parsers and its `aac` demuxer. Plain `src=` MP4 files can need those parsers, and `.aac` (ADTS) files need the demuxer [inferred].
- **The decision, made in Phase 0.** The media check plays MSE streams, `src=` MP4 with H.264 and AAC, ADTS `.aac` and HLS.
  - If any of them fails, switch to **Vivaldi's arrangement**: `ffmpeg_branding = "Chrome"`, with `ff_h264_decoder` and `ff_aac_decoder` removed from the generated `codec_list.c` at build time. That keeps the parsers and demuxers.
  - Vivaldi's `platform_media/ffmpeg/BUILD.gn` asserts Chrome branding and edits that list ([mirror](https://github.com/KaKi87/vivaldi-source/tree/596f2dd90686f2271e16daa74c46ee4a5b348a7e/vivaldi-source/platform_media)) [source].
  - That edit changes FFmpeg's build configuration, so we publish it under the LGPL [inferred].

### 3.3 macOS: decoding through VideoToolbox and AudioToolbox

| Codec | Plan | Work |
| --- | --- | --- |
| H.264 | Chromium's `VideoToolboxVideoDecoder`, unchanged. | One patch for video smaller than 64×64 or without hardware support: allow VideoToolbox's software decoding for H.264 too, as Chromium already does for HEVC. Vivaldi patches VideoToolbox into software mode the same way (`docs/video_decoders.md` in its tree). Perhaps 20–50 lines [inferred]. |
| HEVC | Chromium's `VideoToolboxVideoDecoder`, unchanged (hardware or macOS software). | None. |
| AAC (LC, HE-AAC v1/v2) | Extend Chromium's `AudioToolboxAudioDecoder` (BSD-3) beyond xHE-AAC. | Four changes:<br>• `CanUseAudioToolbox()` accepts AAC;<br>• the converter's input format is `kAudioFormatMPEG4AAC`, configured from the AudioSpecificConfig "magic cookie" already passed for xHE-AAC (L274-L277, L417-L428);<br>• `GetPlatformSupportedAudioDecoderConfigs()` lists the AAC profiles;<br>• `IsDecoderAACSupported()` consults the platform decoder cache, so `canPlayType` is honest.<br>About 100–200 lines plus tests [inferred]. |
| xHE-AAC, AC-3, E-AC-3 | xHE-AAC as upstream. AC-3 and E-AC-3 stay off, as upstream leaves them on desktop. | None. |

- **Where it runs.** Both decoders run in the GPU process behind Mojo, as upstream's do. The renderer needs no new sandbox exceptions [source for placement; sandbox inferred].
- **The AAC patch is ours and BSD-3,** on top of Chromium's file. Vivaldi's macOS AAC path is a fork of FFmpeg's `libavcodec/audiotoolboxdec.c` under LGPL-2.1+, so we read it but don't take it. Dia ships the same files (`third_party/platform_media/ffmpeg/{audiotoolboxdec,ffviv_audio_kit}.c`, [chromium-changes.md](../teardowns/dia/chromium-changes.md#dias-own-code-the-arc-tree)).

### 3.4 What remains in FFmpeg

With Chromium branding, FFmpeg keeps [source: `chromium/config/Chromium/mac/arm64/` at the FFmpeg pin]:
- **decoders:** FLAC, MP3, Vorbis, the PCM family and libopus;
- **demuxers:** Matroska/WebM, MOV/MP4, MP3, Ogg, WAV and FLAC;
- **parsers:** FLAC, MPEG audio, Opus, Vorbis and VP9.

Everything else sits outside FFmpeg:
- **VP8 and VP9** go through libvpx, and **AV1** through dav1d.
- **MSE's MP4 parsing** is Chromium's own `media/formats/mp4`.
- **Symphonia,** a Rust audio decoder, is built but used only behind experiment flags (media_options.gni L35-L38, default_decoder_factory.cc L86-L94). It doesn't change the plan. [source]

### 3.5 Vivaldi's `platform_media`: what it adds, its licence, and what we may reuse

The facts were read October 18, 2026 from Vivaldi 8.2.4133 through the unofficial mirror. Vivaldi publishes only tarballs ([vivaldi.com/source](https://vivaldi.com/source/), 2.3 GB for 8.2.4133), so file-level reading went through the mirror.
- **What it is now** [source]:
  - **macOS:** `codec_list.c` is edited at build time so FFmpeg's H.264 decoder is gone and `ff_aac_decoder` becomes `ff_aac_at_decoder`, through the forked `audiotoolboxdec.c`. VideoToolbox is patched to also run in software mode.
  - **Windows:** `WMFVideoDecoder` handles H.264 through Media Foundation's `CMSH264DecoderMFT`, and `wmfaacdec.c` handles AAC through Media Foundation's decoder.
  - **Linux:** a `libffmpeg.so` with open codecs only. A user can swap in a distribution's `libffmpeg.so` that has proprietary codecs; `/opt/vivaldi/update-ffmpeg` fetches one.
  - **Size:** about 22 files and roughly 3,100 lines are still built.
  - **History:** the older Opera-era pipeline (`IPCDemuxer`, AVFoundation and Media Foundation readers in the GPU process) is no longer used. Its last update was in Vivaldi 5.5.
- **Licences, file by file** [source, from file headers]:

  | Files | Header | Verdict for a closed-source product |
  | --- | --- | --- |
  | `platform_media/OPERA_LICENSE.txt`, the Opera-origin C++ (`decoders/win/wmf_video_decoder.cc`, `sandbox/win/platform_media_init.cc`, the old IPC pipeline) | Opera Software ASA 2013, BSD-3-Clause; Vivaldi additions | **Reusable with notices** (BSD-3) |
  | `ffmpeg/ffviv_audio_kit.c`, `wmfaacdec.c`, `ffviv_log.cc` | "Copyright … Vivaldi Technologies AS. All rights reserved", no licence text. The top-level `LICENSE` is BSD-3 (Vivaldi 2015). They include FFmpeg-internal headers and build inside the FFmpeg target. | **Unclear: ask counsel.** They may count as LGPL work derived from FFmpeg [inferred] |
  | `ffmpeg/audiotoolboxdec.c`, `aac_stub_decoder.c` | Fork of FFmpeg, LGPL-2.1+ | **Reference only** |

- **Reuse.** On macOS we need nothing from it: Chromium's own BSD-3 decoders cover video, and our AudioToolbox patch covers AAC. On Windows, the Opera-origin `WMFVideoDecoder` (BSD-3) is a candidate for H.264 software decoding ([§3.6](#36-windows-and-linux)). Its Vivaldi-only headers need the counsel check above.

### 3.6 Windows and Linux

**Windows (phase 4):**
- **H.264 and HEVC:** Chromium's D3D11/D3D12 hardware decoders, unchanged.
- **H.264 without hardware support** (virtual machines, blocklisted GPUs): Media Foundation's software H.264 decoder. Either adapt Opera and Vivaldi's BSD-3 `WMFVideoDecoder`, or write a small `MediaFoundationVideoDecoder` of our own [inferred].
- **AAC:** extend `MediaFoundationAudioDecoder` to ordinary AAC, the same change as on macOS.
- **HEVC on Windows:** it needs Microsoft's HEVC Video Extensions ($0.99 in the Store) on many systems [official, [Store listing](https://apps.microsoft.com/detail/9nmzlz57r3t7)]. Without them, report HEVC as unsupported rather than failing.
- **Windows N editions** have no Media Foundation codecs until the Media Feature Pack is installed ([Microsoft support](https://support.microsoft.com/en-us/help/4016817)) [official]. Detect this and tell the user.

**Linux (phase 4)** has no OS codec interface, so:
- **Hardware H.264 and HEVC:** VA-API.
- **Software H.264 and AAC:** the system's FFmpeg (libavcodec), loaded at run time if present.
  - Firefox does this; MDN notes HEVC on Linux arrives "via the system ffmpeg" ([MDN video codecs guide](https://github.com/mdn/content)) [official].
  - Chromium's own `use_system_ffmpeg` binds to the system's headers at build time ([build/linux/unbundle/ffmpeg.gn](https://github.com/chromium/chromium/blob/155.0.8059.85/build/linux/unbundle/ffmpeg.gn)) [source]. That doesn't suit a component downloaded onto any distribution.
  - So: a small loader that `dlopen`s `libavcodec` by major version and wraps audio and video decoding. Firefox's loader is MPL-2.0: we read it, and if we copy any of its files those files stay MPL-2.0.
  - Without system FFmpeg, report H.264 and AAC as unsupported unless VA-API covers the video.
- **Cisco's OpenH264** isn't the answer for playback: it is an H.264 library only, with no AAC. Its royalty cover applies only to Cisco's own binary, downloaded separately ([§3.7](#37-patents-and-licences)).

### 3.7 Patents and licences

These are facts from the licensors' own pages, read October 18, 2026. **None of this is a legal conclusion, and counsel must review the plan before the first release with codecs.**

- **H.264/AVC: Via LA.** Via Licensing and MPEG LA combined in May 2023 ([Via LA](https://www.via-la.com/?p=6363)). [official]
  - **Codec units.** The [AVC licence page](https://via-la.com/licensing-programs/avc-h-264/) (updated September 28, 2026) charges for "Products sold to End Users and OEMs for PCs (except for products that are part of a personal computer's operating system)".
  - **Rates:** units 1–100,000 a year are $0.00 ("Available to one legal entity in an affiliated group"), then $0.20 each, then $0.10 above 5 million, capped at $9.75M a year.
  - **Operating systems** have their own schedule, which covers "End Users … for personal and consumer (including internal business) purposes".
  - **Streaming.** Fees fall on services such as OTT and FAST (free, ad-supported) channels.
  - **Free software.** The page says nothing about software given away, and doesn't repeat the old royalty-free terms for free internet video.
  - **The licence itself decides.** The page says "the actual License agreement provides the only definitive and reliable statement".
- **AAC: Via LA** ([AAC page](https://www.via-la.com/licensing-programs/aac/)). [official]
  - **Who needs it:** "An AAC patent license is needed by manufacturers or developers of end-user encoder and/or decoder products".
  - **Rates:** fees run from $0.98 a unit for the first 500,000, falling to $0.10. The page shows no free tier and no cap. There is a one-time fee of $15,000, or $1,000 for companies with 15 or fewer employees and under $1M revenue.
  - **What isn't charged:** distributing bit-streams.
  - **PC software:** "PC Software pricing" is available on approval, without published rates.
  - **Expiry:** the page says nothing about patents expiring.
  - **Vivaldi agrees AAC is the dearer one.** Its staff wrote that "the cost of the AAC license is actually higher than the cost for H.264" ([forum](https://forum.vivaldi.net/topic/12626/why-no-h-264-built-in); a staff post, not a policy page).
- **HEVC.** [official]
  - **Via LA no longer runs an HEVC pool.** "As of December 15, 2025, Access Advance has acquired this HEVC/VVC program", now run as VCL Advance ([page](https://www.via-la.com/licensing-programs/hevc-vvc/)). Its rates: the first 100,000 units free, then $0.30 or $0.20 by region, up to $30M a year.
  - **Access Advance's own pool:** "All HEVC Software" pays $1.111 a copy in Region 1 and $0.555 in Region 2 ([rates](https://accessadvance.com/hevc-advance-patent-pool-detailed-royalty-rates/), as of July 1, 2026). Its FAQ says "in general, HEVC software downloaded by users requires a license. However, there are some situations wherein a license is not needed" ([FAQ](https://accessadvance.com/faq/)).
  - **Not every patent holder is in a pool.** Both pools say participation is voluntary for patent holders.
- **Decoding through the OS.**
  - **Apple.** macOS's own licence (§14.D) licenses its AVC functionality "only for the personal and non-commercial use of a consumer". The developer agreements contain no codec terms. **Apple doesn't say anywhere whether an app that decodes through VideoToolbox or AVFoundation needs its own licence.** [official]
  - **Microsoft** doesn't say either, for Media Foundation. [official]
  - **Firefox's view.** MDN says Firefox's AVC support "is dependent upon the operating system's built-in or preinstalled codecs … to avoid patent concerns". [official]
- **Cisco OpenH264** ([FAQ](https://www.openh264.org/faq.html), [binary licence](https://www.openh264.org/BINARY_LICENSE.txt)). Cisco pays the MPEG LA/Via LA AVC royalty only for its binary module. The binary must be "separately downloaded to an end user's device, and not integrated into or combined with third party software prior to being downloaded". The user must be able to switch it on and off, and the app must show "OpenH264 Video Codec provided by Cisco Systems, Inc.". A copy built from source, as Chromium builds it, has no such cover. That is why `media_use_openh264 = false`. [official]
- **FFmpeg's licence.** Chromium's copy of FFmpeg is listed as "bsd-2-clause, bsd-3-clause, isc, lgpl-2.1, mit" ([README.chromium](https://chromium.googlesource.com/chromium/third_party/ffmpeg/+/ba5e7eaea38b6a54157870e0085b2e8c75aa6bcb/README.chromium)) [source]. Shipping it as its own `libffmpeg.dylib`, unmodified or with published changes, is the usual way to meet LGPL-2.1 in a closed product, and it is what Electron does [inferred; counsel to confirm].

**What the plan does about it, and what counsel decides:**
1. We ship no H.264, AAC or HEVC decoder or encoder of our own. FFmpeg has none, OpenH264 is off, and macOS (later Windows) does all decoding. That is the Firefox and Vivaldi position.
2. We do ship Chromium's MP4, H.264 and HEVC bitstream parsing, and our AudioToolbox and Media Foundation glue. **Counsel:** is a product that parses but doesn't decode a licensable "unit" or "HEVC Software" under the AVC, AAC or HEVC terms?
3. **Counsel:** whether macOS's "personal and non-commercial" AVC grant covers our users' playback through VideoToolbox.
4. **Counsel:** if a licence is needed after all: AVC's free 100,000 units a year likely cover us; AAC's per-unit fee and initial fee apply from the first unit; HEVC's terms depend on how "HEVC Software" applies.
5. **Counsel:** LGPL compliance for `libffmpeg`, and whether Vivaldi's ambiguous files are usable if we ever want them on Windows.

---

## 4. Repository and patch layout

### 4.1 Where the tree lives

The Chromium checkout and our engine repository stay **outside this repository**. They are hundreds of thousands of files and tens of gigabytes, and AGENTS.md's disk rules apply to them.
- **This repository keeps only:**
  - the Rust crates (`engine-sys`, `engine`, and the fake engine) under `native/`, when that work starts;
  - the header snapshot `ne_engine.h` that bindgen reads, with the API version;
  - `native/ENGINE_VERSION`, naming the engine build the app expects.
- **The engine repository** (`notolibra-engine`, private) is checked out at `src/notolibra` inside a Chromium checkout, as Brave's `brave-core` sits at `src/brave`. It holds everything of ours.
- **Checkouts:**
  - Mac: `~/chromium/` on the internal disk, or an external NVMe drive if space runs short ([§5.3](#53-rules-for-this-mac)).
  - Fedora: `~/chromium/`, with 391 GB free on October 17, 2026.
  - **Never** under this repository or under `docs/research/teardowns/*/data/`.

### 4.2 Our directories

```
notolibra-engine/                 (= src/notolibra)
  CHROMIUM_VERSION                the Chromium tag we build, e.g. 156.0.8078.x
  api/                            ne_engine.h and its implementation
  app/                            main delegate, helper mains, framework export list, Info.plists, entitlements
  browser/                        NotolibraBrowserWindow, main parts, profiles, downloads, site settings
  browser/ui/                     one file per Chrome interface factory
  browser/osr/                    our RenderWidgetHostView and WebContentsView (adapted from CEF, with notices)
  renderer/                       ContentRendererClient additions: ad-block agent, scriptlets, Dark Reader host
  components/ad_block/            adblock-rust (MPL-2.0, unmodified) and our C++ around it
  media/                          our media patches as new files where possible
  mojom/                          notolibra.mojom.* (render-frame agent, Dark Reader host, page reports)
  chromium_src/                   overrides, mirroring Chromium's paths
  patches/                        quilt series of the patches we can't avoid
  third_party/rust/               crates vendored with Chromium's gnrt
  build/args/{dev,release_test,official}.gn
  scripts/                        sync, apply, refresh, build, package, sign, notarize, upload
  THIRD_PARTY_NOTICES             CEF, Opera/Vivaldi (if used), ungoogled-chromium, Inox, adblock-rust, Dark Reader
```

Chromium already has Rust build rules ([rust_static_library.gni](https://github.com/chromium/chromium/blob/155.0.8059.85/build/rust/rust_static_library.gni)), `cxx` and a vendoring tool ([tools/crates/gnrt](https://github.com/chromium/chromium/blob/155.0.8059.85/tools/crates/gnrt/README.md)) [source]. adblock-rust can therefore live inside the renderer and browser processes, as Brave links it [inferred].

### 4.3 Overrides, then patches

Brave's order ([own-chromium.md §3](own-chromium.md#how-brave-keeps-its-patch-set-maintainable)):
1. **New files in `src/notolibra`.** This is nearly everything.
2. **`chromium_src` overrides.** Brave describes the rule ([patching doc](https://github.com/brave/brave-core/blob/40baf8d82851b7e05af89204e5e1f9d3995be745/docs/patching_and_chromium_src.md)):
   - `#include "chrome/browser/x.h"` picks up `src/brave/chromium_src/chrome/browser/x.h` if it exists;
   - compiling `x.cc` compiles the override instead.
   
   The override usually `#define`s a name and then `#include`s the original, which makes a method `virtual`, renames a function, or adds a hook. Brave's warning applies: never copy whole upstream files [source]. Ours needs two parts [inferred]:
   - a GN config that puts `//notolibra/chromium_src` ahead of `//` in the include path;
   - a small compiler wrapper that swaps in an override `.cc`.
   
   The wrapper chains to ccache. Brave's own tooling is MPL-2.0, so it is read for reference and ours is written fresh.
3. **Patches,** and only trivial ones: one-line factory branches, build-file exclusions and `friend` lines. The expected count is 50–150 hunks (own-chromium.md).

### 4.4 Patch tooling

- **A quilt-style `patches/series`**, ungoogled-chromium's discipline ([developing.md](https://github.com/ungoogled-software/ungoogled-chromium/blob/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238/docs/developing.md)):
  - one patch per concern;
  - after a version bump, `quilt push -a --refresh`, fixing failures one at a time.
- **Patch files named after the file they change,** as Brave names them (`chrome-browser-ui-...-foo.cc.patch`). Then a conflict points at one upstream file.
- **`scripts/sync`** sets `CHROMIUM_VERSION`, fetches that tag (`gclient sync --no-history -r src@<tag>`), applies the series and reports any patch that failed to apply. It runs ungoogled's checks: every listed file exists, and every patch applies cleanly.
- **`scripts/refresh`** regenerates patches from the working tree after a fix.
- **Every patch carries its reason and an upstream bug link,** if one exists.
- **The tooling is our own code.** ungoogled-chromium's `utils/` scripts are BSD-3 and could be adapted with notices.

### 4.5 ungoogled-chromium patches to take

All are from `c7b4b99`. Its licence is BSD-3 ([README](https://github.com/ungoogled-software/ungoogled-chromium/blob/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238/README.md#license)). Inherited patches carry their origin's licence; Inox's repository is BSD-2-Clause and Bromite's is GPL-3.0 (GitHub licence API, October 18, 2026).

| Patch | Size | Origin and licence | Take? |
| --- | --- | --- | --- |
| `core/ungoogled-chromium/disable-crash-reporter.patch` | 3 files, 49 lines | ungoogled, BSD-3 | Yes, until our crash reporting has its own endpoint |
| `core/ungoogled-chromium/disable-gcm.patch` | 2 files, 185 lines | ungoogled, BSD-3 | Yes. Push messaging would need Google's GCM |
| `core/ungoogled-chromium/disable-domain-reliability.patch` | 6 files, 721 lines | ungoogled, BSD-3 | Yes |
| `core/ungoogled-chromium/disable-network-time-tracker.patch` | 1 file, 17 lines | ungoogled, BSD-3 | Yes |
| `core/ungoogled-chromium/disable-mei-preload.patch` | 2 files, 35 lines | ungoogled, BSD-3 | Yes (drops a prebuilt binary) |
| `core/ungoogled-chromium/disable-privacy-sandbox.patch` | 2 files, 28 lines | ungoogled, BSD-3 | Yes |
| `core/inox-patchset/0015-disable-update-pings.patch` | 1 file, 11 lines | Inox, BSD-2-Clause | Yes |
| `core/inox-patchset/0021-disable-rlz.patch` | 2 files, 30 lines | Inox, BSD-2-Clause | Yes |
| `core/inox-patchset/0001-fix-building-without-safebrowsing.patch` and ungoogled's 132-file follow-up | 9 and 132 files | Inox and ungoogled | Only if we build with `safe_browsing_mode=0`, which is likely. The follow-up is large and churns, so measure it first |
| `core/bromite/disable-fetching-field-trials.patch` | 2 files, 76 lines | Bromite, **GPL-3.0** | **No: reference only.** Write our own (variations server off) |
| `core/ungoogled-chromium/disable-google-host-detection.patch` | 9 files, 813 lines | ungoogled, BSD-3 | Read it, then decide; parts touch Google hosts we keep |
| `disable-webstore-urls`, `disable-gaia`, domain substitution, binary pruning | | ungoogled | **No.** They break the Web Store and extension updates (README) |

We also take its `flags.gn` values where they fit ([flags.gn](https://github.com/ungoogled-software/ungoogled-chromium/blob/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238/flags.gn)): empty Google API keys, `safe_browsing_mode=0`, `enable_reporting=false`, `enable_remoting=false`, `enable_mdns=false`, `enable_service_discovery=false`, `enable_hangout_services_extension=false` and `disable_fieldtrial_testing_config=true`. **Helium's patches are GPL-3.0 and stay reference only.**

### 4.6 Porting today's CEF-specific features

| Feature today ([native/README.md](../../../native/README.md#how-it-fits-together)) | In our build | Gains |
| --- | --- | --- |
| **Network ad blocking:** adblock-rust in CEF's resource request handler on the network thread | adblock-rust in the browser process behind a `URLLoaderThrottle` from `ContentBrowserClient::CreateURLLoaderThrottles`, or a factory proxy in `WillCreateURLLoaderFactory` ([content_browser_client.h](https://github.com/chromium/chromium/blob/155.0.8059.85/content/public/browser/content_browser_client.h)) [source]. The throttle is preferred. CEF's factory proxy is what causes its extension `Origin: null` bug (cef.md C7) [inferred]. | Redirect files are served from the throttle. Top-level pages are still never blocked. |
| **Element hiding:** a script at load start, plus generic rules sent from gpui through console messages | `notolibra/renderer/ad_block_agent`, a `RenderFrameObserver`, inserts the site's CSS with `WebDocument::InsertStyleSheet` in `DidCreateDocumentElement`, before first paint [source for the seams]. Class and id reports travel over a `notolibra.mojom` interface instead of console messages. | Hiding CSS lands before the page's first paint, which is a "Not yet" item today. |
| **Scriptlets:** QuickJS-converted uBlock Origin scriptlets, run from CEF's `OnContextCreated` in the main world | The same engine file (`scriptlets.dat`), run in `DidCreateScriptContext` ([render_frame_observer.h](https://github.com/chromium/chromium/blob/155.0.8059.85/content/public/renderer/render_frame_observer.h)). Isolated-world scriptlets use `WebLocalFrame::ExecuteScriptInIsolatedWorld` [source]. The QuickJS conversion stays in the app. | uBlock Origin's isolated-world scriptlets become possible (a "Not yet" item). |
| **Dark Reader:** the API build evaluated in the main world in each renderer, with a wrapper hiding `define`, `exports` and `chrome`; cross-origin style sheets fetched through console messages | Run Dark Reader as its extension does, as a content script in an isolated world, through the same `ExecuteScriptInIsolatedWorld` [inferred]. Cross-origin fetches go over a `notolibra.mojom.DarkReaderHost` interface, keeping today's rules (public `https` only, no private addresses, style sheets and images only, size and redirect limits). | Drops the wrapper hack and the detector's proxy pitfall [inferred]. |
| **Page reveal:** `PAINT_SCRIPT` reports first contentful paint by console message, with a 1.5 s fallback | Browser side: `WebContentsObserver::DidFirstVisuallyNonEmptyPaint`, with the pane's background from `OnBackgroundColorChanged` ([web_contents_observer.h](https://github.com/chromium/chromium/blob/155.0.8059.85/content/public/browser/web_contents_observer.h)) [source]. Or keep the first-contentful-paint observer over Mojo if the two disagree. The fallback stays. | No injected script for reveal. |
| **Freeze during motion:** `BrowserPane::freeze` paints the last frame | The retained capture buffer: no copy, just stop releasing new frames until the motion ends. | No copy at freeze. |
| **gpui scrollbar:** `SCROLL_SCRIPT` hides page scrollbars and reports position by console message | `WebPreferences::hide_scrollbars` ([web_preferences.h](https://github.com/chromium/chromium/blob/155.0.8059.85/third_party/blink/public/common/web_preferences/web_preferences.h)) [source]. Positions come from the frame metadata our view receives, or a Mojo report. | No injection race of the kind that once showed both scrollbars. |
| **Dialogs and `<select>`:** CEF's dialog handler and `OnPopupShow` | [§2.6](#26-chromes-interface-surfaces-as-data) and [§2.5](#25-how-a-tab-reaches-a-pane) | `<select>` becomes data on macOS |
| **Keychain:** `--use-mock-keychain` | Name our own item (cef.md C6: `components/os_crypt`, about 50 lines). | Cookies are encrypted again. |
| **Helper processes:** a Rust helper binary (`src/bin/helper.rs`) | Chromium's helper apps. Renderer-side Rust (adblock) is compiled into Chromium. | The sandbox comes back on. |

---

## 5. Build and release

### 5.1 Build configurations

The three configurations below share these arguments, plus the media arguments of [§3.2](#32-gn-arguments-for-media):

```gn
target_cpu = "arm64"            # macOS v1 ships Apple silicon only (Dia's floor is macOS 14, arm64)
is_chrome_branded = false
enable_nacl = false
safe_browsing_mode = 0
google_api_key = ""
google_default_client_id = ""
google_default_client_secret = ""
use_official_google_api_keys = false
enable_reporting = false
enable_remoting = false
enable_mdns = false
enable_service_discovery = false
enable_hangout_services_extension = false
disable_fieldtrial_testing_config = true
```

| Name | For | Arguments on top | Notes |
| --- | --- | --- | --- |
| `dev` | Day-to-day work and hidden checks | `is_debug=false`, `is_component_build=true`, `symbol_level=1`, `blink_symbol_level=0`, `v8_symbol_level=0`, `dcheck_always_on=true`, `cc_wrapper="env CCACHE_SLOPPINESS=time_macros ccache"` | Component builds make incremental builds "much faster" ([mac_build_instructions.md](https://github.com/chromium/chromium/blob/155.0.8059.85/docs/mac_build_instructions.md#faster-builds)) [official]. Apple's linker (`use_lld=false`) is faster for local arm64 builds, per the same doc. |
| `release_test` | Performance and media checks, close to what ships | `is_debug=false`, `is_component_build=false`, `symbol_level=1`, `dcheck_always_on=false` | Built overnight. |
| `official` | Shipping | `is_official_build=true`, `is_component_build=false`, `symbol_level=1` (dSYMs archived for crash symbols, not shipped), `chrome_pgo_phase=0` to start | Uses ThinLTO, Chromium's default for official builds. Turning on PGO with Chromium's published profiles is worth trying later. Electron does it. |

There is no standing Debug output directory. A `debug` directory is made for one investigation and deleted afterwards, since a Debug tree needs up to 150 GB on macOS (cef.md, CEF's build docs).

### 5.2 Machines, build times, disk and memory

| | M3 Max (16 cores: 12 performance, 4 efficiency; 128 GB) | Fedora desktop (8 cores, 31 GB, RTX 3090) |
| --- | --- | --- |
| Builds | macOS, all configurations | Linux `dev` and `release_test`; Windows cross-builds for compile checks |
| Can't build | | macOS. Apple's Xcode agreement says its software "is authorized only for execution on an Apple-branded product running macOS" ([xcode.pdf](https://www.apple.com/legal/sla/docs/xcode.pdf), EA2002) [official], and Chromium documents no Linux-to-Mac build [source]. Official Windows builds are also out ([below](#memory-and-linking)). |
| First checkout | `fetch --no-history chromium` ([L80](https://github.com/chromium/chromium/blob/155.0.8059.85/docs/mac_build_instructions.md#L80)): about 35–50 GB of source and tools [inferred]. A git cache with history adds about 30 GB [official]; skip it on the Mac. | The same, plus `target_os = ['win']` for the Windows toolchain |
| Output directory | `dev` about 25–40 GB, `release_test` 15–25 GB, `official` 10–20 GB plus dSYMs [inferred] | Linux `dev` about 25–40 GB, Windows cross about 30 GB [inferred] |
| Clean build of `chrome` plus our layer | `dev` about 2–3 h at 16 jobs, 3–4 h at 12 jobs overnight. `official` with ThinLTO about 4–6 h [inferred] | `dev` about 6–10 h at 8 jobs [inferred] |
| Incremental build after one change in `notolibra/` | 1–5 min (component build) [inferred] | 3–10 min [inferred] |
| Rebuild after a milestone rebase | Most of a clean build. Overnight. | Overnight, or longer |

**Where these figures come from.** Chromium's docs give no wall-clock times ([own-chromium.md §4](own-chromium.md#4-build-requirements-per-platform)). The anchors I have:
- CEF's docs: "about 4 hours on a 16-core machine" with 16 GB or more, and 150 GB for a Debug build on macOS (cef.md).
- Chromium's Linux docs: at least 100 GB free, more than 16 GB of memory recommended ([L12-L18](https://github.com/chromium/chromium/blob/155.0.8059.85/docs/linux/build_instructions.md#L12-L18)), and a Fedora section ([L658](https://github.com/chromium/chromium/blob/155.0.8059.85/docs/linux/build_instructions.md#L658)) [official].
- ungoogled-chromium's free-runner CI, which chains 17–21 jobs of several hours each.

Phase 0 records the real figures here.

#### Memory and linking

Chromium's `concurrent_links` budgets memory for each link [source, [concurrent_links.gni L17-L43](https://github.com/chromium/chromium/blob/155.0.8059.85/build/toolchain/concurrent_links.gni#L17-L43)]:

| Build | Memory per link |
| --- | --- |
| ThinLTO on Windows | 45 GB |
| ThinLTO on Linux | 30 GB ("OOM quite frequently for linux") |
| ThinLTO elsewhere, macOS included | 20 GB |
| Every ThinLTO build | plus 10 GB held in reserve |

What that means [inferred]:
- **The Mac** can link an `official` build: one link at a time, with the user's apps still in memory.
- **The Fedora machine (31 GB)** can't safely link an official Linux ThinLTO build, and can't link an official Windows build at all. Its non-LTO `dev` links fit.
- **Official Windows builds need another machine.** That means a Windows (or Linux) builder with 64 GB or more, rented or bought. The same is likely true of official Linux builds.

#### Windows cross-builds

Building Windows on Linux needs a zip of Visual Studio and the Windows SDK, packaged on a Windows machine with `package_from_installed.py` ([win_cross.md L66](https://github.com/chromium/chromium/blob/155.0.8059.85/docs/win_cross.md#L66)). In cross-builds "Crashpad cannot report crashes" (L24) [official]. So the plan needs:
- a Windows machine, real or a cloud virtual machine, each time Chromium's toolchain changes;
- native Windows builds for releases.

### 5.3 Rules for this Mac

These follow AGENTS.md's disk rules and the build-concurrency rule for this machine (at most 3 heavy builds at once, `CARGO_BUILD_JOBS=4` for cargo).
- **A Chromium build counts as all three heavy builds.** No agent runs a cargo build while it runs, and it never runs alongside a teardown or training job.
- **Daytime:** incremental `dev` builds only. Run them with `autoninja -j 6` under `taskpolicy -c utility` (a QoS clamp `taskpolicy(8)` documents), so the user's apps keep the performance cores. Use `concurrent_links=1`.
- **Overnight, with no agents building:** clean and rebase builds at `-j 12`, which leaves 4 cores, and `concurrent_links=1` for official links. Start from a script that checks the conditions first and logs to a zstd file.
- **Memory:** about 1–2 GB per compile job [inferred], so 12 jobs need 12–24 GB plus one link (20 GB, plus 10 GB in reserve for ThinLTO). That is under 60 GB with apps open. `taskpolicy -m` can cap each process.
- **Disk floor.** At least 50 GiB must stay free. Free space was 204 GiB at the time of the brief and 355 GiB while this plan was written, so check `df` before every checkout or clean build.
- **Disk budget.** Checkout plus `dev` plus `release_test` plus a 30 GB ccache comes to about 110–150 GB [inferred].
  - Starting at 204 GiB free, this leaves about 55–95 GiB: above the floor, but without room for a Debug tree or a second checkout.
  - If free space drops below 120 GiB before starting, put the tree on an external NVMe drive instead.
  - Delete `official` output after each release has been archived.
- **Logs:** build and test logs over a few MB are written as `.zst`. Inputs are referred to by hash, not copied.
- **Never visible windows.** Every engine check runs the hidden, off-screen way the prototype's checks do, and never with `SECOND_BRAIN_TEST_VISIBLE=1`.

### 5.4 Caching

- **macOS: Ninja with ccache** (`use_siso=false`). Siso, Chromium's newer build tool, is the default only when `build/config/siso/.sisoenv` exists ([siso.gni](https://github.com/chromium/chromium/blob/155.0.8059.85/build/toolchain/siso.gni)). ccache is documented through `cc_wrapper` ([ccache_mac.md L25](https://github.com/chromium/chromium/blob/155.0.8059.85/docs/ccache_mac.md#L25)). Reclient "does not support Mac builds" for outsiders ([L190](https://github.com/chromium/chromium/blob/155.0.8059.85/docs/mac_build_instructions.md#L190)). [official]
  - Cap ccache at 30 GB (`ccache -M 30G`).
  - Rebases still rebuild most files, because a milestone changes most headers.
- **Linux and Windows cross-builds: Siso with our own REAPI cache** (REAPI is the remote-build protocol), later. The Linux docs cover "non Google RBE" backends ([L282](https://github.com/chromium/chromium/blob/155.0.8059.85/docs/linux/build_instructions.md#L282)) [official]. A cache-only server on the Fedora machine (for example bazel-remote) could serve Fedora and a cloud builder. Whether Siso can use a cache without remote execution isn't documented, so start with ccache there too [inferred].

### 5.5 Update cadence

- **Channels.** Chrome Stable ships every two weeks; Extended Stable every eight, aimed at embedders ([README](README.md#findings-that-apply-to-both)) [official].
- **Extended's source is public.** On October 18, 2026, chromiumdash's Mac Extended channel lists 152.0.7977.169 (October 15) and 156.0.8078.36 (October 14). 152 got eleven point releases between September 3 and October 15, and both tags are on Chromium's public tree [source]. That answers the README's "Still unverified" question of whether Extended has public source.
- **Plan:**
  - **Milestones:** follow each Extended milestone, rebasing every eight weeks. Start Phase 0 on 156, which chromiumdash already lists for Extended, rather than on 152, which it is about to replace [inferred].
  - **Security releases:** take every Extended point release, about weekly. Mostly that is changing `CHROMIUM_VERSION`, `scripts/sync`, an overnight build, the checks and a release.
  - **Emergencies:** for an exploited-in-the-wild fix, ship within 48 hours. If Extended lags, cherry-pick the Stable fix [inferred].
- **Budget** (own-chromium.md): 3–7 working days per milestone rebase at first, then 2–4; a few hours per security release once automated. That is **25–40% of the time**, indefinitely.

### 5.6 Continuous integration

| When | Where | What |
| --- | --- | --- |
| Every change to `notolibra-engine` | Mac (`dev`) | Build plus the hidden engine checks ([§6](#6-phases-with-gates)) |
| Nightly, from phase 2 | Fedora (Linux `dev`) | Compile only, then from phase 4 the checks on Xvfb or headless Wayland, so portability doesn't rot (cross-platform-core rule 4) |
| Nightly, from phase 3 | Fedora (Windows cross) | Compile only |
| Release | Mac (`official`), then a Windows builder in phase 4 | Build, sign, notarize, package, upload |

The app repository's CI uses the fake engine and doesn't need a Chromium build. Hosted CI runners are too small for Chromium: ungoogled's free runners chain 17–21 jobs ([own-chromium.md §4](own-chromium.md#4-build-requirements-per-platform)). So the engine builds on our own machines.

### 5.7 Shipping the engine as a downloaded component

**Contents (macOS):**
- `NotolibraEngine.framework`, with its helper apps inside;
- `libffmpeg.dylib`;
- the `.pak` resources;
- a manifest with version, API version, minimum app version and SHA-256 of every file.

ArcCore is 331 MB inside Dia (cross-platform-core.md), so expect 150–200 MB compressed [inferred].

**Signing (macOS):**
- Every helper, dylib and the framework is signed with our Developer ID, hardened runtime and Chromium's entitlements. The renderer helper gets `allow-jit`, from `helper-renderer-entitlements.plist`.
- One Team ID for the app and the engine, so library validation passes without `disable-library-validation` [inferred].
- The whole component is notarized and stapled. The app downloads it, checks our Ed25519 signature on the manifest, unpacks it into `~/Library/Application Support/Notolibra/Engine/<version>/`, and then loads it with `dlopen`.

**Updates:**
- The app checks the update channel daily and at launch.
- A new engine version installs next to the running one. Switching to it needs the browser panes to restart, so the app asks.
- Chromium's BSD-3 Zucchini ([components/zucchini](https://github.com/chromium/chromium/blob/155.0.8059.85/components/zucchini/README.md)) can make binary diffs for weekly security releases later [source for the tool; inferred for the use].
- Old versions are deleted after a successful switch.

**Windows and Linux:**
- **Windows:** the same layout, signed with Authenticode. A cloud signing service suits cross-built and CI builds [inferred].
- **Linux:** a tarball signed with our key. Chromium's sandbox needs unprivileged user namespaces, or the setuid `chrome_sandbox` helper ([CEF's sandbox notes](https://github.com/chromiumembedded/cef/blob/14c5a089e8452874cb1a556dc3fde26ed2d87723/docs/sandbox_setup.md)).

---

## 6. Phases with gates

**About the estimates.** They are calendar time for one developer working with AI agents, at Chromium's build speeds [inferred]. Agents help with:
- `BrowserWindow` stubs;
- interface files in `notolibra/browser/ui/`;
- rebase fixes;
- the hidden checks and their scripts.

Agents can't help with multi-hour builds, or with debugging inside Chromium. The build rule also means only one Chromium build runs at a time. So assume about a third faster than working alone, no more. From phase 3, keeping current takes 25–40% of the time, and the later estimates already include that.

| Phase | Builds | Calendar | Running total |
| --- | --- | --- | --- |
| 0. Prototype on macOS | checkout, first builds, the five checks, media check | 6–8 weeks | 2 months |
| 1. Engine API and pane on macOS | `ne_engine.h`, the Rust crates, the off-screen view, input, v1 interface surfaces | 8–12 weeks | 4–5 months |
| 2. Feature parity with the CEF pane | ad blocking, Dark Reader, reveal, freeze, scrollbar, sandbox, keychain, crashes | 6–10 weeks | 5.5–7.5 months |
| 3. Replace CEF | component packaging, signing, update channel, release pipeline, CEF removed | 4–6 weeks, plus a 4-week overlap running both | **6–9 months** |
| 4. Windows, then Linux | frame transport, input, media and builders per OS | 4–7 months | 10–16 months |
| 5. Extensions and the Web Store | container, actions, popups, install prompts, `chrome.tabs`/`windows` | 3–5 months | 13–21 months |
| 6. Passwords, autofill, import | managers drawn by gpui, Chrome-profile and Safari import | 2–4 months | 15–25 months |
| 7. Widevine | after Google's licence | licence lead time, then 3–6 weeks | |

### Phase 0: prototype on macOS

**What is built:**
- the checkout on 156 Extended, plus `scripts/sync` with an empty series;
- the `dev` and `release_test` builds;
- `NotolibraBrowserWindow`, copied from `WebUIBrowserWindow` and stubbed;
- the main delegate and main parts overrides ([§2.4](#24-run-loop-and-nsapplication-the-crappprotocol-question));
- the macOS attach-mode pump;
- the off-screen view, adapted from CEF;
- a first `ne_engine.h` of about 20 calls, with a minimal Rust crate;
- the AAC patch;
- a scratch gpui host inside `native/` that loads the framework from a directory. It doesn't touch the CEF pane.

**The checks.** They update the README's five, and are run hidden and off-screen as today's checks are, logging PASS or FAIL:
1. **A page in a pane.** One tab's frames are composited into a gpui pane. The tab moves between two panes without reloading.
2. **Dialogs and prompts drawn by gpui.** A JavaScript `alert`/`confirm` and a geolocation permission prompt arrive as data; gpui draws them over the page and answers them.
3. **An extension popup.** An unpacked test extension's action popup `WebContents` renders through our off-screen view inside a gpui popover. Clicking inside it works.
4. **A Web Store install.** The real store page is loaded in a pane. Its install button raises our install prompt, drawn by gpui, and the extension installs and runs. This uses a test profile and a harmless extension; it is a check of the flow, not a product feature yet.
5. **Overlays and snapshots.** A gpui menu draws over the page, and the frozen last frame stands in for the page during a pane resize animation.
6. **Media (new).** In a hidden window with sound muted:
   - Twitch plays a live channel for 30 s with frames decoded and no error #4000;
   - the media log names `VideoToolboxVideoDecoder` and `AudioToolboxAudioDecoder`;
   - `nm` finds no `ff_h264_decoder` or `ff_aac_decoder` in `libffmpeg.dylib`;
   - `MediaSource.isTypeSupported` and `canPlayType` return a table that includes `avc1`, `mp4a.40.2` and `hvc1`;
   - local clips also play: `src=` MP4 with H.264 and AAC, ADTS `.aac`, HEVC MP4 and an HLS stream. These decide the FFmpeg question in [§3.2](#32-gn-arguments-for-media).
7. **Run loop and latency (new).**
   - Chromium is attached to gpui's run loop without polling;
   - the editor's latency workload keeps p95 under 33 ms with no event over 50 ms while the Twitch page plays beside it;
   - video power is compared with Safari playing the same stream, measured by the `top` power column, without `sudo`.

**Also recorded here:** clean and incremental build times, peak memory, disk used, and ccache hit rates.

**Exit:**
- **All seven pass:** option D is confirmed, and Phase 1 starts.
- **Run loop:** if attach mode fails, use the external pump and re-run check 7.
- **Off-screen view:** if latency or power fail because of it, try the native `NSView` on macOS against the same checks.
- **Checks 1–5 fail on embedding:** go to the fallback ([§7](#7-risks-and-open-questions)).

### Phase 1: engine API and pane on macOS

**What is built:**
- **`ne_engine.h` v1:** app, profile, window, tab, the UI delegate for the v1 surfaces in §2.6, downloads, find, zoom and features.
- **Rust:** the `engine-sys` and `engine` crates, and the fake engine.
- **The browser pane on the new engine,** behind a setting (`NOTOLIBRA_ENGINE=chromium`), with CEF still the default.
- **Frames and input:**
  - retained capture buffers, with no CPU copy;
  - keys and ⌘ edit commands;
  - input method editors;
  - `<select>` as data;
  - drag and drop into and out of pages;
  - new windows opening as pane tabs.

**How it's tested.** The existing pane checks run against both engines, all hidden:
- `NOTOLIBRA_INPUT_TEST`, `_SCROLL_TEST`, `_DRAG_TEST`, `_NAV_TEST`, `_WHEEL_TEST`, `_RESIZE_TEST`, `_PANES_TEST=all`;
- new `NOTOLIBRA_ENGINE_UI_TEST` checks: every v1 surface raised by a local test page and answered by gpui;
- an input method check: typing 日本 into a page field;
- the fake engine runs the pane's interface tests without Chromium.

**Exit:** every pane check that passes with CEF passes on the new engine, and the v1 surfaces work.

### Phase 2: feature parity with the CEF pane (macOS)

**What is built:**
- the ad blocker in Chromium, through throttles and renderer agents;
- scriptlets, including isolated-world ones;
- Dark Reader in an isolated world, with the Mojo fetch host;
- page reveal and the background colour from `WebContentsObserver`;
- the scrollbar through `hide_scrollbars` and reported positions;
- the sandbox on;
- our own keychain item;
- crash reporting: Crashpad with an upload endpoint, or local minidumps for now;
- an experiment holding gpui's frame for the page's new-size frame during resize;
- the first build-file patches that exclude Views directories we replaced;
- a nightly Linux compile on Fedora.

**How it's tested** (hidden, as today):
- `NOTOLIBRA_ADBLOCK_TEST`, which must print `scriptlet:before-page script:loaded pixel:blocked box:hidden wrapper:hidden late:hidden content:shown`, with element hiding now before first paint;
- `NOTOLIBRA_YOUTUBE_TEST`;
- `NOTOLIBRA_DARK_TEST`, all 17 checks, plus the `perf` timings compared with CEF's;
- the pane check's `page-reveal` step;
- a sandbox check: a renderer can't open a file outside its profile.

**Exit:** every CEF-pane feature in native/README.md works on the new engine, and first-paint costs are no worse than the CEF measurements.

### Phase 3: replace CEF

**What is built:**
- the `official` configuration;
- packaging the component, signing, notarizing and the Ed25519 manifest;
- the update channel and in-app download, with install next to the running version;
- the release script;
- Extended Stable tracking, with the first security releases shipped through the pipeline;
- the new engine becomes the default, then CEF and cef-rs are removed from `native/`;
- the Windows cross-compile joins the nightly builds.

**How it's tested:**
- every check on the `official` build;
- an install-update-rollback check with a local update server;
- Gatekeeper with a quarantined download.

**Exit:**
- four weeks of daily use with no CEF fallback needed;
- two security releases shipped within a week of Google's;
- one milestone rebase done inside the budget.

### Phase 4: Windows, then Linux

**What is built, per OS:**
- frame transport: DXGI shared handles into gpui's DirectX renderer; dma-buf into gpui on Wayland and X11;
- input and input method editors;
- the run-loop integration, starting with the external pump;
- media: Media Foundation AAC and H.264 software decoding, HEVC extension detection, VA-API, and the system FFmpeg loader;
- the Windows release builder, with Authenticode signing;
- the Linux sandbox setup.

**How it's tested:** the same hidden checks, on each OS's CI machine.

**Exit:** the Phase 2 exit, on each OS. Windows and Linux each take about half of the 4–7 months.

### Phase 5: extensions and the Web Store

**What is built:**
- `ExtensionsContainer`, `ExtensionActionDelegate` and the toolbar model;
- action popups in gpui popovers, badges and the extensions menu;
- install and uninstall prompts;
- `chrome.tabs` and `chrome.windows` behaving like a normal window;
- extension commands;
- the extension pages `chrome://extensions` needs.

Before release, counsel checks the Web Store terms (§4.4.2).

**How it's tested:**
- hidden checks with a set of real MV3 extensions: a password manager, uBlock Origin Lite, a content-script extension, and one with a popup;
- the Web Store install and update flow.

**Exit:** the set installs from the store, updates, and its popups and menus work.

### Phase 6: passwords, autofill, import

**What is built:**
- the password and autofill models drawn by gpui;
- the autofill suggestion popup;
- importers for Chrome profiles and Safari exports, which Dia also had to write;
- Firefox import, which Chromium already has.

**How it's tested:** hidden form pages, and import from fixture profiles.

### Phase 7: Widevine

**What is built:**
- after Google's licence: the CDM as a downloaded component (Dia and Brave both download it rather than ship it);
- whatever signing Widevine requires;
- a protected-video check, using a native view on macOS if off-screen capture of protected frames fails.

The signing requirement and how protected frames behave off-screen are unverified ([§7](#7-risks-and-open-questions)).

---

## 7. Risks and open questions

### What could sink it

1. **Keeping current, for one person.** The upkeep budget is 25–40% of the time, and security releases come about weekly. Weeks spent on other work make security fixes late.
   - **Signals to watch:** a milestone rebase that takes more than two weeks twice in a row, or security releases running more than a week behind Google's for a month.
   - **What then:** move to the fallback.
2. **The run loop and the in-process browser.** Chromium's UI thread may hurt the editor's latency, or browser-process crashes may take the editor down. Phase 0 check 7 is the gate. The way out is the engine-host process of [§2.3](#23-process-model): weeks of work, not a rewrite.
3. **The costs of off-screen compositing.**
   - **Already ours today:** accessibility (no VoiceOver for pages until we bridge `AXTree`), input method editors, drag and drop.
   - **New:** video power, protected media.
   - Any of them could force a native view on macOS for some cases.
4. **Media.**
   - Chromium branding with `proprietary_codecs` is an unusual combination, with Vivaldi's arrangement as the fallback.
   - VideoToolbox's 64×64 floor.
   - The AAC patch must be carried at every rebase.
   - Linux has no OS decoders, and Windows N editions and HEVC extensions vary.
5. **Licensing.** Counsel may decide that parsing alone, or the AAC pool's terms, need a licence. AAC has no free tier, and HEVC software is $1.111 a copy. The plan only avoids shipping decoders; it doesn't remove the question.
6. **Build infrastructure.**
   - Official Windows builds need a 64 GB-plus machine and a Windows toolchain package.
   - The Mac's disk sits near its floor during rebases.
   - A rebase blocks the Mac overnight, and nothing else heavy can run then.
7. **Churn in Chromium.**
   - `BrowserWindow` changes about every 8 days (own-chromium.md §3).
   - `WebUIBrowserWindow` is under heavy construction.
   - Chromium's own Views removal or refactors could move our seams.
8. **Google's terms:** the Web Store (phase 5), the Widevine licence (phase 7) and Safe Browsing (omitted).

### The fallback

- **CEF option C** ([cef.md](cef.md#what-our-cef-patch-would-have-to-do)): Chrome style plus our patch. On macOS it is a child `NSWindow`, with no in-view embedding, and the patch lives inside Chrome's Views code. Choose it only if extensions are still required.
- **Keep stock CEF in Alloy style,** today's pane. There are two ways:
  - **Without codecs:** zero build cost, but Twitch stays broken.
  - **With codecs:** run CEF's own build with `proprietary_codecs` and the same FFmpeg choices. That costs a Chromium build, though far less than option D, and loses the fast iteration that was the reason for choosing CEF.

If option D fails in Phase 0, measure the fallback against the same seven checks before choosing.

### What to check first, in order

1. **Real build time, disk and memory on the Mac** (`dev`, then `release_test`). This calibrates every estimate here.
2. **Attach-mode pump plus `//chrome` startup without `BrowserCrApplication` and `AppController`.** If `//chrome` can't start without owning the application, nothing else matters.
3. **Off-screen view with retained capture buffers.** Frame latency, power during video, and editor latency beside a playing page.
4. **The media check,** which decides the FFmpeg branding.
5. **An extension popup and a Web Store install.** These confirm the extension seams before we depend on them.
6. **Counsel:** the five questions in [§3.7](#37-patents-and-licences), and Vivaldi's ambiguous file headers if Windows needs them.

### Still unverified

- **Build figures:** every build time, disk and memory figure for these two machines.
- **Media:**
  - whether `ffmpeg_branding="Chromium"` with `proprietary_codecs=true` builds cleanly and plays `src=` MP4 and ADTS;
  - whether VideoToolbox's software mode works for H.264 below 64×64;
  - whether the decoder selector moves past FFmpeg to the platform AAC decoder as expected.
- **The run loop:**
  - that iOS's attach mode can be ported to macOS in about 100–200 lines;
  - that `//chrome` starts with gpui's application object and delegate.
- **Rust:** whether Chromium's Rust standard library and the app's can coexist in one process with hidden symbols.
- **Frames:**
  - whether holding capture buffers until gpui presents them stalls Viz's capturer;
  - capture latency compared with CEF's.
- **Protected video:** how Widevine behaves with off-screen capture, and what signing Widevine requires.
- **Siso:** whether it can use a cache without remote execution.
- **Licensing:**
  - whether Vivaldi's top-level BSD-3 `LICENSE` covers its "All rights reserved" files;
  - the AAC pool's PC-software rates, and its patent expiry dates;
  - whether Access Advance's 2016 statement on software decoding (that it would not seek royalties on application software decoding "fully executed in software on a general purpose CPU") still applies. It appears only in a press-wire copy (via the patent research), not on Access Advance's current site;
  - any developer-facing statement from Apple or Microsoft on codec licences for apps that use OS decoders.

---

## 8. Glossary

| Term | Meaning |
| --- | --- |
| `//chrome`, `//content` | Chromium's two big layers. `//content` is the multi-process web platform (pages, navigation, renderers), the layer `content_shell` and Electron embed. `//chrome` is Chrome's browser on top: extensions, passwords, autofill, sync, its interface. |
| Aperitif | Chromium's macOS helper variants that start the sandbox and allocator before the big framework loads. Upstream, not Dia's. |
| Aura | Chromium's window system on Windows, Linux and ChromeOS. It is what makes foreign-window hosting hard there. |
| AudioToolbox, VideoToolbox | macOS frameworks for audio and video encoding and decoding, with hardware decoders behind VideoToolbox. |
| Blink | Chromium's rendering engine, which runs in renderer processes. |
| `Browser`, `BrowserWindow`, `BrowserWindowInterface` | `Browser` is Chrome's model of a window: tab strip, commands. `BrowserWindow` is the interface its UI implements (about 90 methods; normally Views' `BrowserView`). `BrowserWindowInterface` is the newer, narrower view of a window. |
| `CAContext`, `CALayerHost` | CoreAnimation's way to show one process's layers in another process. Chromium's GPU process uses it on macOS. |
| CDM | Content Decryption Module: the DRM plugin for Encrypted Media Extensions. Widevine is Google's. |
| `chromium_src` | Brave's override directory. A file there at the same path as an upstream file is included or compiled instead of it. |
| Component build | A build with many small shared libraries; fast to relink, slower to start. Used for development only. |
| `CrAppProtocol` | The Objective-C protocol (`-isHandlingSendEvent`) that Chromium's macOS pump wants on `NSApp`. |
| depot_tools, `gclient`, `fetch` | Google's tools for checking out Chromium and its many dependencies at matching revisions (`DEPS`). |
| Extended Stable | A Chrome channel that moves to a new milestone every 8 weeks, with security fixes in between. It is aimed at enterprises and embedders. |
| `FrameSinkVideoCapturer` | Viz's capturer, which copies a page's composited frames into shared GPU buffers. Tab capture and CEF's off-screen rendering use it. |
| GN, Ninja, Siso | GN generates build files from `BUILD.gn` and `args.gn`. Ninja runs them; Siso is Google's newer runner, with remote execution. |
| IOSurface, DXGI shared handle, dma-buf | Ways to share a GPU buffer between processes or APIs on macOS, Windows and Linux. |
| Media Foundation, D3D11 video | Windows' media framework, and Direct3D's hardware video decoding. |
| Mojo | Chromium's interprocess communication system; interfaces are defined in `.mojom` files. |
| MSE | Media Source Extensions: pages feed media segments to `<video>` from JavaScript. Twitch and YouTube use it. |
| Off-screen rendering (OSR) | Rendering a page without a native window and handing its frames to the embedder to draw. |
| Ozone | Chromium's platform layer for Linux windowing (X11, Wayland). |
| PGO, ThinLTO | Profile-guided optimisation and Clang's parallel link-time optimisation. Both are used in official builds; they are slow and need a lot of memory to link. |
| `proprietary_codecs`, `ffmpeg_branding` | GN switches. The first enables patent-encumbered formats (H.264, AAC, HEVC parsing and demuxing). The second picks which FFmpeg configuration is built; "Chrome" adds the H.264 and AAC decoders. |
| Quilt | A tool that applies, refreshes and reorders an ordered series of patches. |
| REAPI, Reclient | The Bazel remote-execution protocol, and Google's client for it. Reclient is unavailable for Mac builds outside Google. |
| `RenderWidgetHostView` | The browser-side view of one rendered widget (a page or popup). Off-screen rendering replaces the platform one. |
| Seatbelt | macOS's sandbox (`sandbox_init`, `.sb` profiles), which Chromium uses for its helpers. |
| Shared image | Viz's handle for a GPU buffer shared across processes, backed by an IOSurface, DXGI or dma-buf. |
| VA-API | Linux's hardware video-decoding API. |
| Views | Chromium's own interface toolkit, used for Chrome's windows, bubbles and dialogs. |
| Viz | Chromium's compositor service in the GPU process. It aggregates frames from renderers and the browser and draws them. |
| `WebContents`, `WebContentsDelegate` | `WebContents` is one page with its navigation history; the delegate is how the embedder answers its requests (new windows, dialogs, fullscreen). |
| Widevine | Google's DRM. Shipping it needs Google's licence agreement. |
| `WebUIBrowserWindow` | Chromium's own second `BrowserWindow`, drawn in WebUI. It is our template. |

---

## Sources checked

- **Chromium tag `155.0.8059.85`:**
  - `media/media_options.gni`, `build/config/features.gni`;
  - `media/gpu/mac/video_toolbox_video_decoder.cc`, `media/filters/mac/audio_toolbox_audio_decoder.cc`, `media/mojo/services/gpu_mojo_media_client_mac.cc`, `media/mojo/services/gpu_mojo_media_client_win.cc`, `media/filters/win/media_foundation_audio_decoder.cc`;
  - `media/base/supported_types.cc`, `media/renderers/default_decoder_factory.cc`, `media/base/media_switches.cc`, `media/gpu/args.gni`;
  - `base/message_loop/message_pump_apple.{h,mm}`;
  - `chrome/app/chrome_main_delegate.cc`, `chrome/browser/chrome_browser_application_mac.mm`, `chrome/browser/chrome_browser_main_mac.mm`, `chrome/browser/ui/views/frame/browser_window_factory.cc`;
  - `content/browser/renderer_host/render_view_host_delegate_view.h`, `content/public/common/features.gni`;
  - `content/public/browser/{content_browser_client,web_contents_observer,render_widget_host,render_widget_host_view}.h`, `content/public/renderer/{content_renderer_client,render_frame_observer,render_frame}.h`;
  - `third_party/blink/public/web/{web_local_frame,web_document}.h`, `third_party/blink/public/common/web_preferences/web_preferences.h`;
  - `build/toolchain/{siso,concurrent_links}.gni`, `build/config/mac/mac_sdk.gni` (SDK 26.5, deployment target 13.0), `build/rust/rust_static_library.gni`, `tools/crates/gnrt/README.md`, `build/linux/unbundle/ffmpeg.gn`;
  - `docs/{mac_build_instructions,ccache_mac,win_cross,siso_tips}.md`, `docs/linux/build_instructions.md`, `components/zucchini/README.md`.
- **Chromium FFmpeg `ba5e7eae`:** `ffmpeg_options.gni`, `README.chromium`, and `chromium/config/{Chrome,Chromium}/mac/arm64/libavcodec/{codec_list,parser_list}.c` and `libavformat/demuxer_list.c`.
- **WebRTC `5bd86a2f`:** `webrtc.gni`.
- **CEF `14c5a089`:** `libcef/browser/osr/` (file list and sizes, `video_consumer_osr.cc`), `LICENSE.txt`.
- **ungoogled-chromium `c7b4b99`:** `patches/series`, the patches in §4.5 (sizes and headers), `flags.gn`, `README.md`. Licences of `bromite/bromite` (GPL-3.0) and `gcarq/inox-patchset` (BSD-2-Clause) through GitHub's licence API.
- **brave-core** `40baf8d` (the patching doc) and `04f511d` (GN defaults); **Electron** `bcc5c510` (`build/args/{all,release}.gn`); **Helium-macos** `20986a63`; **ungoogled-chromium-macos** `b1238bb7`.
- **Vivaldi 8.2.4133** through the unofficial mirror at `596f2dd9`: `platform_media/` (README, docs, `ffmpeg/BUILD.gn`, file headers, `OPERA_LICENSE.txt`) and the top-level `LICENSE`.
- **chromiumdash:** Mac Stable and Extended releases.
- **Apple:** the Xcode and Apple SDKs Agreement (EA2002) and the macOS Tahoe 26 licence (§14.D, local copy).
- **Licensors and vendors:** the Via LA AVC, AAC and HEVC/VVC pages; Access Advance's licensing scope, rates and FAQ; openh264.org's FAQ and binary licence; Mozilla's 2013 OpenH264 post and MDN's video codecs guide; Microsoft's HEVC Video Extensions listing, its H.264 and AAC decoder pages, and its N-edition support pages; Vivaldi's blog, help and forum pages. All read October 18, 2026.
- **Earlier work in this repository:** [own-chromium.md](own-chromium.md), [cef.md](cef.md), the [Dia teardown](../teardowns/dia/README.md), [cross-platform-core.md](../../cross-platform-core.md) and [native/README.md](../../../native/README.md).
