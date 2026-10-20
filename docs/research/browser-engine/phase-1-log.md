# Phases 1–3 log: NotolibraEngine in the app

October 18, 2026, daytime, after Macklin's go-ahead: "lets go ahead and replace CEF with this as our web browser". This continues [phase-0-log.md](phase-0-log.md) against [plan.md](plan.md#6-phases-with-gates) Phases 1–3. Everything ran on the M3 Max, hidden, beside two other agents' builds; nothing was signed, uploaded or pushed outside this Mac.

## Summary

1. **CEF is replaced as of October 18, 2026.** Macklin, in the afternoon: "you can go ahead and remove CEF and replace with our own chromium". NotolibraEngine is the app's only browser engine and CEF's code is deleted ([Stage 5](#stage-5-cef-removed)). Before that, the pane ran on either engine (`NOTOLIBRA_BROWSER_ENGINE=cef|notolibra`, CEF the default): One interface (`native/crates/app/src/browser_engine.rs`) carries pages, frames, input, dialogs, menus and the browser features; CEF's code became one backend (`cef_host.rs`) and NotolibraEngine is the other (`engine_notolibra.rs`, with `crates/engine_sys` over `ne_engine.h`, loaded with `dlopen`). The bundle crate packages the engine framework.
2. **Every existing browser check passes on NotolibraEngine,** with the same results as CEF or better: 61 pane checks, 17 dark-mode checks, the ad-block page (now with its tracking pixel blocked), input, scroll, drag, navigation, resize, wheel, YouTube. A new check of the engine's interface surfaces passes 26 of 26, and Twitch plays.
3. **The engine gained the plan's v1 surfaces:** cursors, `<select>` as data and input methods (through a bridge on Chromium's own Mac view, below), file choosers, HTTP sign-in, certificate errors, downloads, new windows, context menus, favicons, persistent profile storage, a keychain item of its own, and the sandbox.
4. **The app's features run inside the engine's processes:** network blocking in front of every page's loader factory, and scriptlets, element hiding and Dark Reader as document-start scripts sent with each frame's commit.
5. **Made the default by decision, not measurement.** Wheel scrolling reaches 120 Hz (CEF: 60), typing beside a page and memory are on par, but first paint is 2–4 times slower, because the engine is a development component build with DCHECKs on: Blink's DOM work is 6.7 times slower than CEF's while JavaScript is equal. Macklin accepted that for the switch; the optimized `release_test` engine build follows ([Stage 5](#stage-5-cef-removed)).

## Stage 1: one interface, two engines

- **Interface** (`browser_engine.rs`): `Page` (load, history, scripts per frame, frames, size, focus, mouse, wheel, keys, edit commands, input methods, close), `PageState` (shared with the pane and polled every 4 ms, as before), `PendingDialog`, `PageRequestKind` (menus, prompts, sign-in, certificates, files, downloads) and the console-message protocol the app's scripts use. `start` picks the engine before gpui runs (CEF must run its subprocess dispatch there); `initialize` starts it inside gpui's launch callback.
- **CEF backend:** today's code, moved behind `Page` without behaviour changes. Its checks give the same results as the bundle built before the change: the pane suite 61 passed; dark mode 16 of 17 before the check fix below; the ad-block page `pixel:loaded` in both (EasyPrivacy no longer lists that pixel URL for CEF's path).
- **`engine_sys`:** hand-written bindings; `cargo test -p engine_sys` compiles a C program against the header and compares every struct's size and field offsets.
- **Bundle:** `cargo run -p bundle` also copies `NotolibraEngine.framework` and, for a component build, the 531 component libraries into `Contents/Frameworks` as APFS clones. The framework's rpaths (`@loader_path/../../..`, the helper's seven levels up) land exactly there.
- **Found on the way:** a bundled host makes Chromium look for `Notolibra Engine Helper (Renderer).app` and its siblings; the engine now names one helper for every child type (`GetChildProcessPath`).

## Stage 2: engine parity (engine repository)

**The off-screen view.** The plan proposed porting CEF's off-screen `RenderWidgetHostView`. Reading CEF's code at the plan's pin showed that its macOS view brings its own `ui::Compositor` with external begin frames and about 580 lines of Viz patches (`viz_osr_2575`, `viz_capture_3826`, `osr_fling_2745`), which is also where CEF's frame pacing comes from. Phase 0 had instead kept Chromium's own `RenderWidgetHostViewMac` (its compositor, display link and input conversion) and took frames from Viz's capturer; what it lacked were cursors, `<select>` and input methods, all of which the Mac view sends to its NSView through one C++ interface, `remote_cocoa::mojom::RenderWidgetHostNSView` (the seam Chromium uses for NSViews in app shims). So the engine puts a bridge on that interface (`engine/view_bridge.mm`, enabled by a four-line patch, `embedder-ns-view`):
- cursors, `<select>` lists (with their `PopupMenuRunner`), tooltips and text input state become data for the app;
- AppKit's dictionary overlay and share picker are dropped (they would be windows);
- everything else passes to the in-process NSView;
- input methods go the other way, to the view's own `ImeSetComposition`/`ImeCommitText`;
- focus is reported as AppKit would for a view in the key window (`OnWindowIsKeyChanged`, `OnFirstResponderChanged`); calling the widget's `Focus()` directly had left `document.hasFocus()` false, which made Blink ignore compositions.

This keeps 120 fps frames and needs no Viz patches. **Decision for the lead:** this replaces the CEF-derived view in the plan; it records why.

**Delegates** (`ne_engine.h` additions, each with a request kind or callback; the header documents each answer):

| Surface | Seam | App side |
| --- | --- | --- |
| JavaScript dialogs | `JavaScriptDialogManager` (Phase 0) | gpui dialogs, answered through gpui (the Phase 0 synthetic-click caveat is fixed: checks click through gpui's dispatch, as the app's other checks do) |
| Permission prompts | `PermissionControllerDelegate` (Phase 0) | Allow/Block dialog, remembered for the session |
| `<select>` | view bridge `DisplayPopupMenu` | gpui menu at the element; the page keeps focus |
| Context menu | `WebContentsDelegate::HandleContextMenu`; the engine lists and carries out its commands | gpui menu at the point |
| File choosers | `RunFileChooser` | the system panel; checks answer from `NOTOLIBRA_TEST_FILE_CHOOSER` |
| HTTP sign-in | `ContentBrowserClient::CreateLoginDelegate` | dialog with user name and password |
| Certificate errors | `AllowCertificateError` plus a session `SSLHostStateDelegate` | Back to safety, or Continue unless HSTS |
| Downloads | `DownloadManagerDelegate`, progress through `on_download_updated`, `ne_download_cancel` | saved into Downloads, numbered |
| New windows, popups | `AddNewContents` offers the page as an adoptable tab | declined; the URL loads in the pane, as with CEF |
| Find, zoom | `ne_tab_find`, `ne_tab_set_zoom`/`get_zoom` | on the page interface and checked; no find bar or zoom control in the pane yet |
| Favicons | `DidUpdateFaviconURL` plus `DownloadImage`, PNG | kept in the page state |

**Profile:** cookies, cache, local storage and network state under `<user_data>/Default` (Chrome's file names), session cookies persisted. A two-run check found the cookie and local storage again in the second run. The app's profile root is `<support>/engine`, beside CEF's `<support>/cef`.

**Keychain:** OSCryptAsync with Chromium's `KeychainKeyProvider`, under the engine's own item ("Notolibra Engine Safe Storage", account "Notolibra Engine"); the names became settable through `ALLOW_RUNTIME_CONFIGURABLE_KEY_STORAGE` (patch `embedder-keychain`). With no item named (every verification run), the engine uses Chromium's mock keychain; the hidden checks never touched the login keychain, and the prototype's checks were switched to the mock too.

**Sandbox:** the helper applies the Seatbelt policy the browser sends (`SeatbeltExecServer`), as content_shell's helper does; `--no-sandbox` is gone. The check finds every renderer launched with `--seatbelt-client`. A framework outside the host app's bundle (`out/Dev` for the prototype, or the plan's downloaded component) needs the sandbox's bundle path to be the framework's folder (patch `embedder-sandbox-path`); without it the prototype's helpers couldn't load their framework.

**Fixed on the way:** a crash at quit (the download manager called its delegate after the delegate was gone).

## Stage 3: the app's features in the engine

- **Network blocking:** every subresource and subframe request passes a `URLLoaderFactory` proxy installed in `ContentBrowserClient::WillCreateURLLoaderFactory` and bound on the IO thread (`engine/request_filter.cc`). It asks the app's filter (`ne_app_set_request_filter`, called on the IO thread), then passes the request on unchanged, fails it with `ERR_BLOCKED_BY_CLIENT`, or answers it with uBlock Origin's stand-in. The plan named a `URLLoaderThrottle`; browser-side throttles see only navigations, so the proxy is the seam (as Chrome's own interceptors use `URLLoaderFactoryBuilder`). It never modifies a request it passes on, which was the cause of CEF's `Origin: null` bug.
- **Scriptlets, element hiding, Dark Reader:** at `ReadyToCommitNavigation` the app returns each frame's document-start script (`ne_app_set_document_start`), sent over a channel-associated `notolibra.mojom.FrameAgent`, so it arrives before the commit. The renderer's `FrameAgent` runs it as the document's main-world context is created, before the page's scripts; about:blank children get their parent's. The renderer reads nothing from disk, which the sandbox requires; CEF's helper read the scriptlet engine and Dark Reader's state from files. Element hiding now lands before first paint (a "Not yet" item for CEF).
- **Page reveal and freezing:** unchanged logic on the engine's held IOSurfaces; `page-reveal` and `toggle-motion` pass.
- **Dark Reader's fetches** are answered in the frame whose console message asked (the engine reports it).
- **Check fix:** `NOTOLIBRA_DARK_TEST`'s "filters, live" case failed on both engines (also on the bundle built before this work): 70% brightness with sepia dims the text to about 0.48 lightness, below the case's 0.5. It now checks for dark backgrounds with text well above them; 17 of 17 pass on both engines.

## Checks on both engines, October 18, 2026 (before CEF was removed)

All hidden (`NOTOLIBRA_BACKGROUND=1`), scratch vault and support folder, test bundle in `/tmp`.

| Check | CEF | NotolibraEngine |
| --- | --- | --- |
| `NOTOLIBRA_CAPTURE` (page and a gpui alert) | pass | pass |
| `NOTOLIBRA_INPUT_TEST` | `typed:hello` | `typed:hello` |
| `NOTOLIBRA_SCROLL_TEST` | thumb drag 5,296 | the same |
| `NOTOLIBRA_DRAG_TEST` | divider 838 → 898 | the same |
| `NOTOLIBRA_NAV_TEST` | no scrollbar on 6 of 6 | the same |
| `NOTOLIBRA_RESIZE_TEST` | 5 pictures | 5 pictures |
| `NOTOLIBRA_PANES_TEST=all` | 61 passed | 61 passed |
| `NOTOLIBRA_DARK_TEST=1` | 17 passed | 17 passed |
| `NOTOLIBRA_ADBLOCK_TEST=1` | pixel loaded | the expected line, pixel blocked |
| `NOTOLIBRA_YOUTUBE_TEST=1` | no ads with blocking on | no ad slots with blocking on, plays |
| `NOTOLIBRA_ENGINE_UI_TEST=1` | n/a | 26 passed (23 in 4 runs in a row before find and zoom were added; 26 in the 2 runs since) |
| `NOTOLIBRA_ENGINE_UI_TEST=twitch` | no video | 11.2 s, 617 frames, 1280×720 |
| Engine repo: `test/engine/run_smoke` | | 13 passed, sandboxed |
| Engine repo: `proto/run_checks` | | 9 passed, sandboxed, dialogs clicked through gpui |

## Measurements (Stage 4)

Development builds, hidden window, load average 7–11. CEF 154 is an optimized release; NotolibraEngine is a component build with `dcheck_always_on`.

| | CEF | NotolibraEngine |
| --- | --- | --- |
| Wheel scrolling, Wikipedia: frame interval | p50 16.6, p95 17.6–17.7 ms (60 Hz) | p50 8.3, p95 9.9–10.4 ms (120 Hz) |
| Frame handling per frame | about 1 ms CPU copy | 0.03 ms, no copy |
| Typing, 24,871-word note beside the page (444 keys) | p50 11.3, p95 13.8, max 19.6 ms | p50 11.1, p95 13.4, max 20.0 ms |
| Scrolling that note | p50 0.8, p95 0.9 ms | the same |
| First contentful paint, Wikipedia: cold, warm, warm | 384, 100, 100 ms | 908, 312, 324 ms |
| First contentful paint, rust-lang.org | 460, 40, 36 ms | 940, 148, 144 ms |
| Memory, all processes (resident), Wikipedia | 1,050 MB, 8 processes | 992 MB, 5 processes |
| Twitch | doesn't play | plays |

**Why first paint is slower.** A page that runs a 20-million-step loop and then adds 20,000 elements: the loop takes 86 ms on NotolibraEngine against 88 on CEF, and the DOM work 690 ms against 104. The same development build's own headless Chromium takes 380 ms for the DOM work. Blink's DCHECKs and the component build's cross-library calls explain most of it. The rest isn't separated yet: that run had no GPU compositing, and both engines run Dark Reader on the test page. The gate ("performance at least as good as CEF") is judged on a `release_test` build.

## Patches added (series now 23 active, 1 disabled; `patches.py check`: 0 problems)

| Concern | Files | Why |
| --- | --- | --- |
| `embedder-ns-view` | `render_widget_host_view_mac.{h,mm}`, `content/browser/BUILD.gn` | `SetEmbedderNSView`, and `for_content_tests` visible to `//notolibra/*` (no second copy of `//content/browser` in component builds) |
| `embedder-keychain` | `components/os_crypt/common/BUILD.gn` | the engine names its own keychain item |
| `embedder-sandbox-path` | `content/browser/sandbox_parameters_mac.mm` | a framework outside the host bundle is readable by sandboxed children |

Engine commits: `4e0345a` to `97d5bf1` on `main` (`97d5bf1`: rpaths to the framework's folder in every build, so non-component builds find `libffmpeg.dylib`; `f219769`: README), backed up to `~/notolibra-engine.git`.

## Stage 5: CEF removed

October 18, 2026, afternoon, after Macklin's "you can go ahead and remove CEF and replace with our own chromium". The native sources were saved first, CEF code included, to `~/notolibra-browser-backup/2026-10-18-before-cef-removal/native-src.tar`.

**Deleted:**
- **Files:** `native/crates/app/src/cef_host.rs` (CEF's start-up, message pump, clients and `CefPage`); `native/crates/app/src/bin/helper.rs` (CEF's helper app; the engine's helper is inside its framework); `native/crates/app/src/mac_app.rs` (the `CrAppProtocol`, `CrAppControlProtocol` and `CefAppProtocol` methods added to gpui's `NSApplication`, which only CEF needed); `native/crates/app/src/scriptlets.rs` (the renderer side that read a saved scriptlet engine); `native/.cef` (the downloaded CEF distribution, 462 MB).
- **Code:** in `ad_block.rs`, `child_switches` and writing `scriptlets.dat` and `scriptlet-resources.json` (the scriptlet engine is now built in memory only); in `dark_mode.rs` and `dark_reader.rs`, `child_switches`, the renderers' state file (`dark-reader-state.json`, `--notolibra-dark-reader-state`) and `renderer_state`; in `osr.rs`, the CPU copy into IOSurfaces of our own, CEF's `AcceleratedPaintInfo` handling, the `<select>` popup layer, CEF's modifier flags and the pump statistics; in `browser_engine.rs`, `Backend`, `start` (CEF's subprocess dispatch before gpui) and `NOTOLIBRA_BROWSER_ENGINE`; in `main.rs`, the CEF modules and start call; in `capture.rs`, the wheel check's pump statistics.
- **Cargo:** the `cef` workspace dependency and the app's; the helper's `[[bin]]` and `package.metadata.cef.bundle`; the bundle crate's use of cef-rs's build utilities. `crates/bundle` now writes the app bundle itself: the same Info.plist keys, the JIT entitlement, and the engine's framework and libraries.
- **Elsewhere:** `/.cef/` in `native/.gitignore`; the `cef` crate and CEF's `credits.html` in `native/THIRD_PARTY_NOTICES.md`; the variables `NOTOLIBRA_BROWSER_ENGINE` and `NOTOLIBRA_CEF_SWITCHES`.

**Kept, or moved:** `site_of` moved from `scriptlets.rs` to `ad_block.rs`. The browser profile root (`dirs_cache_root`) is now `…/Notolibra Native Prototype/engine`; CEF's profile, `…/cef`, is left as it was, except that its `ad-block-allowed-sites.txt` is copied once to the support folder, where the exceptions now live. A failed engine start no longer quits the app: it logs, and browser panes stay empty. `NOTOLIBRA_CAPTURE` keeps implying the hidden, unfocused, Dock-less run (the lead's change to `main.rs`).

**Left alone:** the terminal applet removes `CEF_*` variables from the shell's environment along with Chromium's and Electron's (another agent's code; harmless).

**Checks that only existed for CEF:** no whole check. The wheel check no longer prints pump statistics (there is no pump), and its "frame copy" line is now "frame show".

**Checks after the removal** (test bundle in `/tmp` with the development engine, hidden runs with scratch vaults and support folders):

| Check | Result |
| --- | --- |
| `NOTOLIBRA_CAPTURE` (page and a gpui alert) | pass |
| `NOTOLIBRA_INPUT_TEST` | `typed:hello` |
| `NOTOLIBRA_SCROLL_TEST` | thumb drag 5,296 |
| `NOTOLIBRA_DRAG_TEST` | divider 838 → 898 |
| `NOTOLIBRA_NAV_TEST` | no scrollbar on 6 of 6 |
| `NOTOLIBRA_RESIZE_TEST` | 5 pictures |
| `NOTOLIBRA_WHEEL_TEST` | p50 8.3, p95 10.4–11.3 ms (120 Hz) |
| `NOTOLIBRA_PANES_TEST=all` | 61 passed |
| `NOTOLIBRA_DARK_TEST=1` | 17 passed |
| `NOTOLIBRA_ADBLOCK_TEST=1` | the expected line, pixel blocked |
| `NOTOLIBRA_YOUTUBE_TEST=1` | no ad slots with blocking on, plays |
| `NOTOLIBRA_ENGINE_UI_TEST=1` | 26 passed |
| `NOTOLIBRA_ENGINE_UI_TEST=twitch` | 11.4 s, 631 frames, 1280×720 |
| `NOTOLIBRA_EXPLORER_TEST=1` | 38 passed |
| `NOTOLIBRA_LAUNCHER_TEST=1` | 42 passed |
| `NOTOLIBRA_TOOLS_TEST=1` | 59 passed |
| `NOTOLIBRA_PDF_TEST=all` | 34 passed |
| `NOTOLIBRA_EPUB_TEST=all` | 54 passed |
| `NOTOLIBRA_CODE_TEST=1` | 38 passed |
| `NOTOLIBRA_TERMINAL_TEST=1` | 23 passed |
| `NOTOLIBRA_ORGANIZE_TEST=1` | 48 passed |
| `NOTOLIBRA_SETTINGS_TEST=1` | every step as expected (⌘, with the page focused opens Settings) |
| `NOTOLIBRA_EDITOR_LATENCY=1` beside a page | typing p50 8.7, p95 12.6, max 16.9 ms; scrolling p50 1.0 ms; saving and external edits correct |
| `cargo test --workspace` | 832 passed, 7 ignored (`engine_sys`'s header layout test among them) |

The first launcher and EPUB runs failed 1 and 3 steps on a bundle built before other agents' newer launcher and EPUB sources; rebuilt from the current sources, both pass. The browser checks and the pane suite were run again on that rebuilt bundle with the same results.

**Measurements after the removal:** the development engine is the same build as in the table above, so its numbers stand (wheel p95 11.3 ms in one run under a concurrent Chromium build). the optimized engine, `release_test` (`is_component_build = false`, `dcheck_always_on = false`, `symbol_level = 1`), was built after the removal (107 + 54 minutes at `-j 6`, 8.8 GB in `out/ReleaseTest`) and packaged into the test bundle. Every browser check above passed on it again (pane suite 62 with another agent's new step, dark 17, engine UI 26, Twitch 11.6 s and 687 frames, YouTube, ad block, input, scroll, drag, navigation, resize, wheel), with no `RefCell` or duplicate-class messages. Measured the same afternoon at load average 9–12:

| | CEF (before removal) | Development engine | `release_test` engine |
| --- | --- | --- | --- |
| Wheel scrolling, Wikipedia: frame interval | p50 16.6, p95 17.6–17.7 ms (60 Hz) | p50 8.3, p95 9.9–11.3 ms | p50 8.3–8.4, p95 11.1–14.3 ms (96–102 fps over the run) |
| Typing beside the page (444 keys) | p50 11.3, p95 13.8, max 19.6 ms | p50 11.1, p95 13.4, max 20.0 ms | p50 10.4, p95 12.9, max 21.2 ms |
| Scrolling the note | p50 0.8, p95 0.9 ms | the same | p50 0.9, p95 1.3 ms |
| First contentful paint, Wikipedia: cold, warm, warm | 384, 100, 100 ms | 908, 312, 324 ms | 300, 132, 168 ms |
| First contentful paint, rust-lang.org | 460, 40, 36 ms | 940, 148, 144 ms | 516, 64, 64 ms |
| Memory, all processes (resident) | 1,050 MB, 8 processes | 992 MB, 5 processes | 929 MB, 5 processes |
| Bench: 2·10⁷-step loop / 20,000 elements | 88 / 104 ms | 86 / 690 ms | 88 / 150 ms |

**Fixed to make the optimized build run:**
- `v8_context_snapshot_generator` couldn't load `libffmpeg.dylib` (no rpath in non-component builds): new patch `nonbundled-ffmpeg-rpath` (series now 24 active).
- Every child process aborted in `EarlyMallocZoneRegistration` ("The PartitionAlloc default zone has unexpectedly already been registered"): the helper linked the framework, whose allocator shim registers its zone as it loads. The helper now loads the framework with `dlopen` after the early registration, as content_shell and Chrome do (engine `ece8afd`; the development build and the engine smoke test pass with it too).

**Found on the way, fixed in the app:**
- `RefCell already borrowed`, logged once per verification run: the hidden checks move their window off-screen inside a gpui update, AppKit reports the move synchronously, and gpui dropped it because App was borrowed. A third patch to the vendored `gpui-fast` (`on_moved`) applies the move once App is free. Normal runs never hit it.
- The dark-mode check (62 times a run), the ad-block check and the Twitch check drew frames for their pictures inside a window update, so gpui skipped those frames with the same message. They now draw outside it (`capture::mac::ns_window_of`). Log records from gpui's own `log_err` now end with their source location, which is how these were found.
- `Class ANGLESwapCGLLayer is implemented in both libgl_init.dylib and libblink_modules.dylib`, per process: a development (component) build artifact. Upstream links ANGLE's static library into both component libraries (Blink's WebGL depends on `libGLESv2_thin_static`); the bundle doesn't package anything twice, and the optimized build links ANGLE once and logs nothing.

**Next:**
1. New windows adopted as tabs, find and zoom in the pane, tooltips and favicons drawn, drag and drop, accessibility.
2. The engine as a downloaded, signed component (Phase 3 of the plan); with a Team ID, the real Keychain becomes the default.

## Stage 5 as proposed: what goes with CEF

Proposed for the lead to confirm before anything was deleted (all of it went, as listed under [Stage 5](#stage-5-cef-removed)):
- `native/crates/app/src/cef_host.rs`: CEF's initialization, pump, clients and `CefPage`, all CEF-only.
- `native/crates/app/src/bin/helper.rs` and its `[[bin]]` and `package.metadata.cef` entries: CEF's helper; the engine's helper is inside its framework.
- `native/crates/app/src/mac_app.rs`: adds CEF's application protocols; the engine adds its own.
- `native/crates/app/src/scriptlets.rs`: the renderer side that reads the saved scriptlet engine from disk; `site_of` moves to `ad_block`.
- In `ad_block.rs`: `child_switches` and writing `scriptlets.dat`/`scriptlet-resources.json` (the in-memory engine stays); in `dark_mode.rs`/`dark_reader.rs`: `child_switches`, the renderers' state file and `renderer_state`.
- In `osr.rs`: the CPU copy into our own IOSurfaces, CEF's `AcceleratedPaintInfo` handling, its popup layer and its modifier flags; `cursor_style` for CEF's cursor types.
- In `browser_engine.rs`: the `Backend::Cef` branches and `NOTOLIBRA_BROWSER_ENGINE`.
- Cargo: the `cef` workspace dependency and the app's; the bundle crate's `cef` build utilities, so `crates/bundle` gets its own app-bundle code (Info.plist, signing); `native/.cef` (the downloaded CEF distribution).
- `native/THIRD_PARTY_NOTICES.md`: the `cef` crate and CEF's `credits.html`.

## Decisions for Macklin (applied October 18, 2026)

Taken with the defaults when CEF was removed, and recorded in native/README.md ("Browser engine"):
- **The view:** the view bridge on Chromium's Mac view stays, in place of porting CEF's off-screen view (Stage 2 above).
- **Keychain prompts in development builds:** unsigned and ad-hoc-signed builds use Chromium's mock keychain by default, so macOS doesn't ask after every rebuild; builds signed with a Team ID use the engine's item. `NOTOLIBRA_ENGINE_KEYCHAIN=real|mock` overrides either way (`NOTOLIBRA_ENGINE_MOCK_KEYCHAIN=1` still forces mock). Verification runs always use the mock keychain.
- **When to switch the default:** now, accepting slower first paint in exchange for 120 Hz scrolling, Twitch and the new surfaces.

## After the switch: edge to edge, fullscreen and site styles (October 18, 2026, evening)

Macklin's follow-ups once Twitch played in his app:
- **No strips beside the page** ("can we just eliminate those gaps entirely"): the page fills its pane. The pane divider's grab area keeps the pointer over the page's first 2 pt through input insets on the native surface (a fourth `gpui-fast` patch); the scrollbar's column shows only while the page's root scrolls and nothing is fullscreen ("it only needs the gap when there is something to scroll, and the browser is not fullscreen mode"), debounced so the page resizes once; a resized page's undrawn area shows the document's own background as its script reports it, never a sampled frame pixel (the old fill took Twitch's video colour). `NOTOLIBRA_EDGES_TEST`: 14 passed, with the window's edge pixels equal to the page's own on a light page and on Twitch.
- **Element fullscreen** never resolved: the tab now answers Chromium's fullscreen requests for its own view, as content_shell does for its window, and Escape leaves (engine `384c997`; both `out/Dev` and `out/ReleaseTest` rebuilt).
- **Letterboxing in the theme's colour** ("we should eliminate these bars, and if not possible, make it match theme bg color"): the bars are the players' own boxes, so site styles (`site_styles.rs`, a data file of per-site CSS) colour them with the theme's note surface, injected first among each frame's document-start scripts, live with theme changes, behind an app-wide setting on by default. Pixels between the player's edges and the picture, Twitch and YouTube fullscreen in a 1300 pt tall pane: `#000000` before, `#1a1b26` after (Tokyo Night's note surface), the picture untouched. Two pitfalls: an exception in an earlier document-start part kept the sheet out (site styles now go first), and Dark Reader darkened the sheet's colour to `#15161e` (the sheet now carries Dark Reader's own class).
- **Display sleep:** from 16:07 the display slept, so gpui drew no frames by itself and the window server's pictures were blank; the capture flow now asks for frames while it waits for the first page, and the letterbox check samples the page's own frame. The dark-mode check's first-frame steps and two pane-toggle steps fail while the display sleeps, on the earlier binary too.

## Hover latency (October 18, 2026, evening)

Macklin: "there is noticeable input lag, i.e., on hovers for the chromium". Measured first, hidden, with a new check, `NOTOLIBRA_HOVER_TEST=1` (`native/crates/app/src/hover_check.rs`; native/README.md, Browser engine → Hover latency): real AppKit mouse-moved events over a local page of `:hover` boxes, from rest (200 ms apart) and sweeping at 120 Hz, with each stage timed on one clock: AppKit's dispatch, the renderer's `mousemove` and frame, the engine's frame (`ne_frame.capture_time_us`, now `base::TimeTicks`), the first frame showing the hover in the app (its pixels read as it's shown), Core Animation's commit (a run-loop observer after Core Animation's own), and the cursor reported, set and painted.

**Causes found:**
1. **The cursor went through gpui's frame:** page state, the pane's 4 ms poll, then gpui's next frame and AppKit's cursor rects: p50 11.3–11.7 ms, p95 15.5–16.6 ms after the move, while the engine had it at 0.5–1 ms. The app now sets it at once while the pointer is over the page and the window is key or main (`engine_notolibra::set_cursor_now`); gpui's frame then sets the same style.
2. **Frames a display pass late:** Viz's capturer saw a frame only as the display drew it (`OnSurfaceAggregatedDamage`), then requested a copy, which marks the surface damaged so the display draws again on its next begin frame and copies then: a second draw and a GPU copy per page frame, and 2.6–2.7 ms (p50) from the first draw to the app.

**Not causes (checked):** no queueing or coalescing on our side (dispatch 0.1–0.2 ms, every move reaches the page); frames aren't capped or requested on a timer (120 Hz, only on change; one frame in 30 s on an idle page); Core Animation commits within 0.1 ms of a frame arriving; the renderer dispatches moves with its next frame (rAF-aligned input, p50 3–5 ms while moving, at once from rest), as Chrome does. Startup tracing (`--trace-config-file`) writes nothing in this embedding, so stages were timed in the app and the engine instead.

**Engine change** (`702b202`, on `main`, pushed to `~/notolibra-engine.git`; `out/Dev` and `out/ReleaseTest` rebuilt, ReleaseTest last): pages show the compositor's own output. The engine turns off remote Core Animation and renders in sRGB, so the GPU process hands each display frame to the browser as one IOSurface through `SetCALayerParams`; the view bridge passes it to `Tab::OnCompositorFrame`, and the app shows it with no copy, as before. Viz's display allows no Core Animation overlays without remote layers, so a frame is always one surface. Two patches:
- `embedder-compositor-frames` (new, `skia_output_device_buffer_queue.cc`): the root `BufferQueue` rotates its buffers without asking whether one is still shown, and macOS had three; with five (pending swaps stay at two, so no frame waits longer) the app can trail three frames behind before a buffer it shows is drawn into again. `ne_engine.h` now says so: hold the newest few, copy what must last (a frozen pane's picture is already a copy).
- `embedder-ns-view`: a bridge attached after a view's first swap (a cross-process navigation) is handed the view's last frame.

`--notolibra-frame-source=capture` keeps the capturer for comparison. Series: 25 patches, `patches.py check` 0 problems.

**Numbers** (hidden, optimized engine, load average 10–11; p50 and p95 in ms, range over runs):

| | Before (`384c997`) | Capturer on `702b202` | After |
| --- | --- | --- | --- |
| Hover frame in the app, from rest | 4.3–5.4 / 12.4–13.5 | 3.7–3.8 / 12.9–14.1 | 1.9–3.8 / 10.1–15.5 |
| Hover frame in the app, moving | 8.0–9.8 / 13.4–13.7 | 6.5–7.6 / 10.7–12.6 | 4.6–7.3 / 9.7–12.6 |
| Cursor applied, from rest | 11.3–11.7 / 15.5–16.6 | | 0.5–1.2 / 0.7–2.2 |
| Twitch front page, GPU process CPU | | 26%, 18% of a core | 20%, 11% |
| Idle Wikipedia, all processes | | 4–6% of a core, 895–914 MB | 5–6%, 897–908 MB |

Runs: before 2, capturer 3, after 9. The p95 from rest is the wait for the display's next draw and barely moves; Chrome's frames wait for it too. The engine's frame now reaches the app's layer in 0.00–0.01 ms per move (p95), once the app stopped reading every frame's edge pixel as it arrived (`osr`: the background sample is read when asked): a buffer the GPU was still drawing made that read wait, p95 0.8–1.3 ms, up to 2.7. The window server's composition after the commit (the next refresh) isn't visible to a hidden run; Chrome's frames wait for it too. Pages' frames are now in the app at the point Chrome's GPU process commits them to Core Animation, plus the hop to the browser's main thread.

**Checks after the change** (optimized engine, test bundle in `/tmp/notolibra-hover-bundle`): input `typed:hello`; thumb drag to 5,273 (Wikipedia's article is a little shorter than in the morning, the same with the capturer); divider 838 → 898; no page scrollbar on 6 of 6; wheel 120 Hz (p50 8.32–8.36, p95 10.3–13.8 ms over 5 runs, against p95 11.4–13.1 with the capturer on the same build: no change); frame show 0.02–0.03 ms; ad block the expected line, pixel blocked; resize 5 pictures; engine UI 26 passed; Twitch 11.6 s, 660 frames; edges 14 passed; pane suite 75 passed; dark mode 17 passed; site styles on YouTube 6 of 6. Site styles on Twitch failed 3 of 6 with either frame source on the same build, identically: the channel it picked had a modal open over a paused stream (`ReactModal__Body--open`; the modal's grey in the middle sample), not a frame problem. The engine's smoke test (both builds) and the prototype's checks (`proto/run_checks`, 120 fps) pass; `cargo test --workspace` 895 passed, 7 ignored, and `engine_sys`'s header layout test passes.

**Not done:** presenting through Core Animation from the GPU process (remote layers, a `CALayerHost` per page) would save the hop to the main thread and let video use overlays, but frames would no longer be surfaces the app holds (snapshots, previews); a visible-window measurement including the window server, which hidden runs can't see.

## Player controls and cross-site frames (October 18, 2026, night)

Macklin: "im clicking this settings cog over and over in twitch and its not doing anything" (sodapoppin's live channel, the player filling the pane, the cursor on the cog). Reproduced hidden with a new check, `NOTOLIBRA_PLAYER_TEST=twitch|youtube` (`native/crates/app/src/player_check.rs`): the browser pane maximized, real AppKit clicks through gpui and the composition surface, an injected listener logging every pointer, mouse and focus event the page sees, and each menu judged by whether it is opaque and on top where it is drawn, not only present in the DOM.

**Twitch's settings menu (a site bug).** Every click arrived at the cog's centre with the right sequence (`pointerdown`, `mousedown`, `pointerup`, `mouseup`, `click`; `detail` 1, 2, 3 for rapid clicks, plus `dblclick`) and toggled the menu, which opened at opacity 0 in theatre mode and fullscreen. Not coordinates, scale, insets, our overlays, the reveal snapshot or compositing: the menu's Popper wrapper had `opacity: 0`. Twitch's signed-out "Sign up" footer (`#twilight-sticky-footer-root`, 57 pt) shortens the page's main area; in theatre mode and fullscreen the player covers the viewport, footer included, and its controls bar lies over the footer, so Popper's `hide` modifier counts the cog as clipped by the main area. Stock Chrome 155, headless at 1356 × 825 with CDP input, does exactly the same, and shows the menu once the footer is hidden. Macklin is most likely signed out in the app: the engine's profile is new since CEF's removal, and only the ad-block exceptions were copied from CEF's (not checked, to leave his profile alone). Fix: a new always-on set of site fixes (`site_styles`, `assets/site-styles/fixes.css`, independent of the letterboxing setting) takes the footer out of the layout in theatre mode and fullscreen only, where the player covers it anyway. Before (`NOTOLIBRA_SITE_FIXES=off`): 10 of 16, the cog, rapid-click and quality checks failing in theatre mode and fullscreen (opacity 0.00); after: 16 of 16.

**Cross-site frames got no input (an engine bug).** Checking YouTube's gear found it: the embedded player (an iframe from another site, in its own renderer process) saw no pointer events at all, only focus changes. `Tab::SendInput` forwarded every event to the main frame's `RenderWidgetHost`, whose renderer only sees the frame's element; Chrome's Mac view instead routes AppKit's events through `RenderWidgetHostInputEventRouter`, hit-testing to the widget under the pointer, and sends keys to the focused widget. Engine `c32b52c` (pushed to `~/notolibra-engine.git`; `out/Dev` and `out/ReleaseTest` rebuilt, ReleaseTest last) hands pointer and wheel events to `RenderWidgetHostViewMac::RouteOrProcessMouseEvent` / `RouteOrProcessWheelEvent` and keys to `ForwardKeyboardEvent` between `BeginKeyboardEvent` and `EndKeyboardEvent`; the view's `MouseWheelPhaseHandler` replaces the tab's own phase synthesis for mouse wheels. This also affected Twitch's extension overlays, sign-in and payment frames and every embedded player. `NOTOLIBRA_ENGINE_UI_TEST=1` gained a cross-site frame (cursor, click, typing, wheel: 4 failing before, passing after) and a range input dragged over one: 32 of 32. Where a page's own content lies over a cross-site frame (Twitch's controls over its extensions' frame), the browser asks the page's renderer what is under the pointer, so on a busy page a drag can land a few hundred milliseconds late, as in Chrome; the volume step waits for the value to settle. (Measured with temporary logging in the router, since removed: every event reached the engine and the router, in order.)

**Other controls:** quality submenus, the volume slider dragged with real AppKit drags paced at 16 ms, theatre on, fullscreen on and off by their buttons: all pass on Twitch; YouTube's embedded player (its newer interface: settings in a bottom sheet, no volume slider or theatre mode; stock Chrome gets the same) 10 of 10 after the engine fix, its gear doing nothing before. YouTube's watch page answered every hidden run with Google's "unusual traffic" page that evening, so the check defaults to the embedded player in a local page.

**Checks after the change** (optimized engine `c32b52c`, test bundle in `/tmp/notolibra-cog-bundle`, `--mute-audio`): input `typed:hello`; thumb drag to 5,273; divider 838 → 898; wheel 120 Hz (p50 8.33, p95 10.27 ms; the page scrolled 1,120 px); hover from rest and moving as before (moving: frame in the app p50 5.8, p95 9.4 ms); edges 14 of 14; engine UI 32 of 32; Twitch plays (11.6 s, 689 frames); player check Twitch 16 of 16, YouTube 10 of 10. Site styles on Twitch 4 of 6: a "Chat Rules" card the channel drew over the bottom bar's sample point (the picture shows it), live-content variance like the modal earlier; on YouTube, Google's unusual-traffic page. `cargo test --workspace`: 930 passed, 6 ignored.

## Hidden runs and system drags (October 18–19, 2026, night)

A hidden pane check (`page-tabdrag`, the case "after a selection drag in the page") put a page thumbnail in the bottom-left corner of Macklin's screen, over his windows. Hidden isn't invisible for what the OS draws itself.

**Cause.** The case presses at the page's centre and moves; on the default page (Wikipedia) that lands on a link, so the renderer starts a page drag and `WebContentsViewMac::StartDragging` starts an `NSDraggingSession`. The window server draws its image in a layer-500 window spanning the display, owned by the test process; the page's view is never in a window, so the image starts at the screen's origin, and with no button really held the session lingered for the rest of the step (about 5 s). Reproduced hidden by polling `CGWindowListCopyWindowInfo` for the process's on-screen windows (an outside observer saw the same window). On a local text-only page nothing showed: Blink on macOS drags selected text only after a 150 ms hold, which the case doesn't make.

**Also found:** the "off-screen" test window wasn't. AppKit keeps a titled window's top edge on a screen, so the window placed at -30000, -30000 sat at -1360, 1085, its top-left 40×32 pt in the screen's bottom-left corner in every hidden run.

**Engine change** (`6e2027a`, on `main`, pushed to `~/notolibra-engine.git`; `out/Dev` and `out/ReleaseTest` rebuilt, ReleaseTest last): `BrowserClient::IsDragAllowedByPolicy`, content's hook before the session starts, refuses unless the left button is really held (`NSEvent.pressedMouseButtons`) over an app window that is visible, on a screen, not occluded or transparent and taking mouse events (`engine/system_drag.mm`). A refused drag ends as a cancelled one: the source widget gets `DragSourceEndedAt` with no operation at the tab's last pointer position (the page sees `dragend` with `dropEffect` "none"), then `SystemDragEnded` from `WebContentsViewMac`, its own path for drags it can't start. No Chromium patch, no new API: the engine decides from the app's windows, so it holds for any off-screen or hidden window, not only checks.

**App changes:** the vendored gpui refuses external drags the same way (`can_start_external_drag`; the app has no external drag payloads yet); hidden runs' window class returns frames unconstrained, so the window is wholly off-screen, and the window check's zoom and fill steps move it onto the screen transparent and click-through; the pane check cancels the page's `dragstart` and clears its selection before each press; and a guard, `capture::screen_guard`, polls the window server for the process's windows on a display (any layer, alpha above 0) through every hidden run, logs `screen: FAIL` for each, and gives checks a `watch()`/`finish()` assertion around drag-like steps (native/README.md, Background verification).

**Before and after** (the same app with the guard; `page-tabdrag` on Wikipedia): with `c32b52c`, 8 failed, each listing the layer-500 window; with `6e2027a`, 25 of 25, the engine logging two refusals. Before the window fix every watched step also listed the window's corner.

**Checks after the change** (`6e2027a`'s Dev engine, test bundle in `/tmp/notolibra-dragguard-bundle`; engine UI, 39 of 39, and `page-tabdrag`, 25 of 25, again on the optimized engine): `NOTOLIBRA_PANES_TEST=all` 117 of 117 (29 of them "nothing on screen"); engine UI 39 of 39, including a new step that drags selected text and a link (refused, the page sees `start`, `end-none` twice, then takes a click); window 23 of 23; edges 15 of 15; `NOTOLIBRA_DRAG_TEST` divider 838 → 898 with nothing on screen; input `typed:hello`; explorer 39 of 39; browsing 35 of 35; no `screen: FAIL` in any run; `cargo test --workspace` all pass. (One engine UI run on the Dev engine failed "Escape closes the ⋯ menu", a step added meanwhile by other work; it passed on the next run.)

**Not checked:** a real drag out of a page in a visible window. Its image also starts from the view's missing window; checks never show a window and can't hold the button.

## No white frame between pages (October 19, 2026, night)

Macklin: "when searching something in a search bar for the browser before showing the search page it briefly flashed a white blank screen -- this should never happen and BGs should always match the theme". Measured first, hidden, with a new check, `NOTOLIBRA_FLASH_TEST=1` (`native/crates/app/src/flash_check.rs`; native/README.md, Background verification): real navigations through the address bar's Enter, page-clicked links and the toolbar's back, forward and reload, over local pages on three sites (process swaps), with every frame the engine delivered and every frame the pane showed sampled as it arrived (`osr::flash`), never pictures of the screen. Each test page draws a two-colour marker, so a frame says which page it shows; a frame fails if a fifth of it is near white unless it shows a page that is white by its own design, and a blank frame fails unless it is the theme's surface. Six passes: dark mode on, off and off for the sites, in Second Brain and Tokyo Night, plus a live search on DuckDuckGo and a live theme change on an open `about:blank`.

**Which frames were white, and why** (before: the app without the fixes on engine `6e2027a`, optimized build):
1. **The new view's compositor, before the new renderer drew.** RenderDocument (on by default) gives every cross-document main-frame navigation a new `RenderWidgetHostViewMac` with a compositor of its own; its first frames came before the renderer's, in its background colour, which is the new document's reported colour before it paints (white, or `#121212` for `color-scheme: dark`). Chrome would show the previous page there as fallback content; this pipeline delivered the background. Macklin's search, a dark page to DuckDuckGo's results: committed 279 ms after Enter, a 100% white frame 42 ms later, on screen for 588 ms until the themed results' first frame (an earlier run: 51 ms after the commit). Every slow page showed it for its whole wait (2.5 s).
2. **Pages that paint late.** Blink's paint holding gives up after 500 ms and commits the empty document: white for a page its script builds, and for one animating a spinner meanwhile, 301 white frames in 2.5 s with dark mode off.
3. **Content's error page and `about:blank`** are empty white documents (error pages also got the app's document-start scripts: `IsErrorPage()` is only true once committed, so the engine's check never matched).
4. **A killed renderer's reload delivered no frames at all**: the widget kept the bridge of its dead view (`EnsureViewBridge` saw a bridge for the widget and stopped).

Not causes (checked): Dark Reader is injected at document start in every process (cross-site and redirected pages were dark from their first frame with dark mode on); our frame source doesn't break paint holding for same-site fast pages, which never flashed.

**Engine change** (`9a8a684` and `4fa7ace`, on `main`, pushed to `~/notolibra-engine.git`; `out/Dev` and `out/ReleaseTest` rebuilt, ReleaseTest last; no Chromium patch): paint holding across navigations in `Tab` (engine README → Paint holding and the surface colour): from `ReadyToCommitNavigation` to the new document's `OnFirstContentfulPaintInPrimaryMainFrame`, no frame is delivered and the frame on screen is delivered again as a CPU copy the compositor can't draw into. The hold ends on the first display frame drawn after a frame of the new renderer activated (`RenderFrameMetadataProvider`) and no earlier than 25 ms before the paint's presentation time (frames reach the view up to 16 ms before it at 120 Hz, measured), or, 300 ms after a page finished loading without contentful paint, on its first frame that isn't blank (one colour over every second pixel), or after 5 s. Three first versions were wrong, each found by the check: one ended holds on "loaded and not white": the new view's compositor draws the previous page as fallback content, so that ended them too early, and the late page's white came after; and the paint's notification can come before its frame (a `#121212` blank delivered in Tokyo Night); an 8 × 6 grid called a page with only an empty `<input>` blank, holding it 5 s (the input check failed); and a page that finished loading just before its paint ended its hold on a spinner-only frame (now 300 ms of grace). The app's surface colour (`ne_tab_set_surface_color`) is the views' background, the app's `about:blank` background and the background of a new error page the browser builds and sends with the commit; stale bridges are dropped after a crash.

**App changes:** the theme's note surface goes to every tab (`browser_engine::set_surface_color` from `dark_mode::sync_colors`, live); `on_first_paint` marks the page painted; a new pane's page shows only once it has a frame; and a safety net parks a blank white frame delivered between a commit and the engine's first-paint report (`engine_notolibra::on_frame`).

**Before and after** (the same final check; before on the app without the fixes and engine `6e2027a`): before, 62 of 104 passed, and 1,235 of the 1,951 frames delivered were white or blank (late style sheet, late body, script-built page and spinner pages, error pages, `about:blank` and its theme change, the reload after a kill, and the live search); after (engine `4fa7ace`, optimized build), 110 of 110 (with a PDF step: it downloads, and the page stays), none of the 1,336 frames delivered white or blank.

**Checks after the change** (test bundle in `/tmp/notolibra-flash-bundle`, optimized engine, muted): `NOTOLIBRA_DARK_TEST=1` 17 of 17 (its first step now asks the hidden window for frames: without that it failed 4 steps that night on the fixed and the unfixed build alike, the window getting no display refresh to lay the page out); engine UI 39 of 39; `NOTOLIBRA_PANES_TEST=all` 149 of 149; edges 15 of 15; Zen 52 of 52; site styles 6 of 6 on YouTube and on Twitch; input `typed:hello` (the check now clicks once the page shows: a pane now reveals its first page only with a frame, which in hidden runs came 2.2 s after the load, and before, an empty surface was revealed and took the click); scroll thumb drag to 5,273; navigation no page scrollbar on 6 of 6; wheel p50 8.32, p95 10.34 ms; hover moving p50 5.0, p95 9.3 ms to the app; no `screen: FAIL` in any run; `cargo test --workspace` 1,198 passed, 12 ignored, and `engine_sys`'s header layout test passes.

**Not covered:** a page blank white for more than 5 s after its commit shows white then; a crashed renderer leaves its last frame until a reload (no sad-tab page yet); PDFs download (no viewer).

## PDFs, downloads and crashed pages (October 19, 2026, night)

Two gaps: PDFs on the web downloaded instead of displaying (the engine has no PDF viewer; an `<iframe>` of a PDF downloaded too, silently, into `~/Downloads`), and a page whose renderer crashed or was killed kept its last frame with no sign of it. The Electron app has no browser (its web links open the system browser), so there was no Electron behaviour to match; the design follows Chrome's.

**Engine change** (`8608e4b`, on `main`, pushed to `~/notolibra-engine.git`; `out/Dev` and `out/ReleaseTest` rebuilt, ReleaseTest last; no Chromium patch; engine README → PDFs and crashed renderers, Document-start parts):
- **PDFs:** with `ne_app_config.pdf_directory` set (an appended field; configs without it are still accepted), a navigation throttle (`engine/pdf.cc`, from `BrowserClient::CreateURLLoaderThrottles`, at the seam of Chrome's `PluginResponseInterceptorURLLoaderThrottle`, whose CSP handling it copies) replaces a PDF response's body (`application/pdf` or `text/pdf`, not an attachment) with an engine-made `text/html` document, so the navigation commits at the PDF's address with a history entry of its own. In the main frame the original body is drained into `<pdf_directory>/<tab>-<pdf>/<name>` and reported through `ne_ui_delegate.on_pdf` (`ne_pdf_event`: started, progress, finished, and committed right before the commit's load event); the document is kept out of the back-forward cache. In a subframe it is a card with "Open PDF" (`target=_top`) and nothing is saved. `Content-Disposition: attachment` still downloads.
- **Crashed renderers:** `ne_ui_delegate.on_renderer_gone` (crashed, killed, out of memory, launch failed; Chrome's sad-tab statuses, not for closing tabs).
- **Document-start parts:** the app's script may be several, separated by a `//` + U+001E line (a comment to older engines); the renderer runs each as its own script.

**App changes:** the browser pane covers its page (surface hidden) with the native PDF view (`PdfPane::new_web`: no vault, so no annotations or source-link captures; Copy, Download and Save to vault) or the download's progress, keeping the view until the next document paints when leaving it; `<embed>`/`<object>` PDFs become frames that get the card (`browser_engine::PDF_EMBED_SCRIPT`); every download, with the PDF view's Download, goes into an app-wide list behind a toolbar button that asks for attention while one runs or until seen (before, downloads saved with nothing on screen); a crashed main frame shows "This page crashed" (or "ran out of memory") with Reload in the engine error page's layout, until the next document paints; tabs that unloading discards never show it (their engine tab and view are closed). The PDF cache is `~/Library/Caches/Notolibra Native Prototype/web-pdf`, emptied at launch (hidden runs: their temporary folder).

**Found on the way:** the document-start script ran as one script, and Dark Reader's part ended in an unterminated call, so a part placed after it (the embed script, at first) was parsed as a call of its result and threw; any part's exception stopped every later part. Fixed at both ends (semicolons; separate scripts), and checked with a throwing part placed before the embed script. The engine UI check's "cursor over a link" fails with `NOTOLIBRA_URL` set to a `data:` page, on the bundle from before this work too; with its default first page it passes.

**Checks** (test bundle in `/tmp`, optimized engine `8608e4b` unless noted, hidden, muted): new `NOTOLIBRA_WEBPDF_TEST=1` 26 of 26 (also on the Dev engine): a PDF link opens in the PDF view with the address and title, the file in the cache and not the downloads folder; back and forward; Download and Save to vault; `inline` with its file name; `attachment` downloads and the page stays; a zip downloads and is listed; an `<iframe>`'s card, nothing saved, its Open PDF and back; `<embed>`/`<object>` cards and an `<object>`'s fallback kept; `chrome://kill` shows the crashed page with the frame hidden, Reload clicked through gpui recovers; closing the renderer as unloading does shows nothing. `NOTOLIBRA_FLASH_TEST=1` 115 of 115 (the PDF step now expects the PDF view, plus a step back from it; 1,350 frames delivered, none white or blank); engine UI 39 of 39; `NOTOLIBRA_PANES_TEST=all` 149 of 149; edges 15 of 15; Zen 52 of 52; dark mode 17 of 17; input `typed:hello`; no `screen: FAIL` in any run; `cargo test --workspace` 1,201 passed, 12 ignored, `engine_sys`'s header layout test among them.

**Not done:** embedded PDFs shown inline (a PDF view per frame inside the page's compositing); asking where to save downloads (they go to the downloads folder, as in Chrome).


### New tabs (October 20, 2026)

Macklin: "opening in a new tab in the browser just opens in the same tab -- it should actually open a new tab in the app".

**Engine change** (`01301ef`, on `main`, pushed to `~/notolibra-engine.git`; `out/ReleaseTest` rebuilt, `out/Dev` not): `Tab::OpenURLFromTab`, as content_shell's. ⌘-click, a middle click and shift-click reach content's delegate there, not `AddNewContents`, and the engine had no override, so they did nothing. A new-tab or new-window open now makes a page loaded with the request's referrer and body and offers it as `window.open`'s are (`NE_UI_NEW_TAB` with `new_tab`, disposition from the request); a current-tab open loads in place. No API change.

**App:** `NE_UI_NEW_TAB` is accepted (the page adopted) and goes to the opener's state as an `OpenedTab`; the pane passes it to the workspace (`BrowserPaneEvent::OpenTab`), which adds a browser tab right after the opener (shown for a foreground tab, behind it for a background one) and attaches the engine's page to it (`engine_notolibra::adopt_page`). The context menu's Open Link in New Tab and Open Image in New Tab go the same way without a page (the tab loads the address). Before, all of these loaded in the opener's pane.

**Checks** (test bundle in `/tmp`, this engine, hidden, muted): `NOTOLIBRA_ENGINE_UI_TEST=1` 52 of 52 (baseline 45 of 46, its one failure the flaky "cursor over a link"); `NOTOLIBRA_BROWSING_TEST=1` 40; `NOTOLIBRA_NAV_TEST=1` no page scrollbar on 6 pages; `NOTOLIBRA_WEBPDF_TEST=1` 25 of 26, its failure (an attachment PDF never reaching the downloads folder) the same on the old app and engine.

A first version of the check adopted the page into a pane of its own while the workspace had already adopted it, so the page was attached twice and closing one left the other with a freed tab (a crash in `Tab::SetFocus`). A page is adopted once, by the workspace.
