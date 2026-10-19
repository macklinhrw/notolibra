# Browser engine: CEF versus our own Chromium build

Researched October 17, 2026, for the browser component in the [cross-platform core proposal](../../cross-platform-core.md#the-browser-component). Research only: nothing was built or run, and no Chromium checkout was made. Two source reports carry the evidence, each pinned to exact revisions, with every claim labelled as read from source, stated officially or by a maintainer, or inferred:

| Report | Covers | Main pins |
| --- | --- | --- |
| [cef.md](cef.md) | CEF Chrome style: embedding, extensions, credentials, which UI the client can draw, distribution, maintenance, cef-rs, and what our patch would have to do | CEF branch 8037 at `14c5a089` (CEF 154.0.34, Chromium 154.0.8037.98); cef-rs `163744c8` |
| [own-chromium.md](own-chromium.md) | ungoogled-chromium as a base; the `//chrome` seams a custom interface must replace; churn; build requirements; Google service constraints; effort | Chromium `main` at `58454d73` (158.0.8111.0); ungoogled-chromium `c7b4b99`; brave-core `40baf8d` |

I checked the claims the conclusion rests on against the sources:
- CEF's macOS guard (`chrome_child_window.cc` L24-L31 at `14c5a089`) and CEF's branch policy.
- Chrome's two-week release cycle.
- gpui's macOS window structure.

## Direction chosen (October 17, 2026)

After reading this comparison, Macklin dropped Chrome extensions for the prototype: "lets make drop extensions the direction for prototype then in future we could expand into building our own chromium".

So the prototype uses **stock CEF in Alloy style**. That needs no patch and no Chromium build: Alloy embeds in panes on all three OSes, sends every dialog and prompt to us, and allows off-screen rendering. See [cross-platform-core.md](../../cross-platform-core.md#direction-stock-cef-in-alloy-style-own-chromium-later).

The analysis below still holds for the later expansion: once extensions are wanted, our own Chromium build (option D) is the recommended route.

## Direction changed (October 18, 2026)

The prebuilt CEF has no H.264, AAC or HEVC (`proprietary_codecs` is off; a page's `MediaSource.isTypeSupported` and `canPlayType` report only VP9 and AV1), so Twitch fails with error #4000. Turning the codecs on means compiling Chromium either way. Macklin: "If we were going to build CEF from scratch that breaks the benefits of fast iteration I wanted from CEF -- so the route of building our own chromium, using ideas from Arc/Dia as the basis, I would rather just do that directly". So option D starts now, with Dia's ArcCore as the model, and with media decoded by macOS where possible: Dia uses Vivaldi's `platform_media` approach (AudioToolbox for AAC; see [Dia's Chromium changes](../teardowns/dia/chromium-changes.md)), and Firefox relies on the system decoders and Cisco's OpenH264 rather than shipping its own H.264 decoder. The stock-CEF browser pane stays in the app until our build replaces it.

The implementation plan for option D is in [plan.md](plan.md).

## Answer

**Build our own Chromium, from pristine Chromium rather than ungoogled-chromium, behind our ArcCore-style API.** That's the right long-term choice for these requirements, gated by a macOS prototype. CEF with our patch is several times cheaper to build and maintain, but its design conflicts with two requirements:
- **Tabs in the same panes:** on macOS, Chrome style can only become a separate child window, not a view in the pane.
- **All Chromium UI drawn by gpui:** our patches would live inside Chrome's own interface code, where they would be rebased forever and could never go upstream.

The cost is real: on the researchers' estimates, months of initial work and a quarter to half of one person's time indefinitely. See [the recommendation](#recommendation).

**ungoogled-chromium is not a good base for either route.** Its core patches remove exactly what we need: they disable Web Store URLs, extension auto-update and Google sign-in, and its domain substitution rewrites the store and update hosts across 17,823 files. Take a handful of its privacy patches and its quilt discipline instead ([own-chromium.md §1](own-chromium.md#1-ungoogled-chromium)).

## The requirements, side by side

| Requirement | CEF Chrome style + our patch (option C) | Our own Chromium build (option D) |
| --- | --- | --- |
| Tabs in our panes, **macOS** | Disabled today: CEF forces Alloy style, without extensions, when given a parent view. The feasible patch, which the CEF maintainer suggested in 2022, puts Chrome's own `NSWindow` above a placeholder as a **child window**, because every Chromium Views widget on macOS is an `NSWindow`. | The tab's content `NSView` is added as a subview of our view, as `content_shell` does. **A real view in the pane.** |
| Tabs in our panes, **Windows / Linux X11** | Works today (`--use-native`; a Views widget parented as `WS_CHILD` or an X11 child). | We build Aura-in-foreign-window hosting ourselves. **High risk**, but CEF's Alloy native-parent code (BSD-3) shows how. |
| Tabs in our panes, **Wayland** | Unsupported; community PR #4233 (2,726-line Chromium patch) covers windowed mode, not Chrome style. | Sub-surface work of our own. |
| Extensions run (background, content scripts, MV3) | Yes. One open CEF bug (#4309) sends `Origin: null` from extension service workers and breaks 1Password. | Yes: it is Chrome's own extension system. |
| Extension popups, toolbar actions, extensions menu | **Missing.** They are built only by Chrome's `ToolbarView`, and the embedded browser has no toolbar. Needs the largest piece of our patch (C1, roughly 500–1,500 lines in Views extension code). | Clean seams: `ExtensionsContainer` (9 methods) and `ExtensionActionDelegate`. The popup's `WebContents` goes into a gpui popover. |
| Extension window semantics | The embedded browser is a `TYPE_POPUP` `Browser` ("Don't show most controls"), so `chrome.tabs` and `chrome.windows` see a popup window. | Normal windows: our `BrowserWindow` decides. |
| Web Store install | Unverified. No source says it works or fails. | Through Chromium's normal `webstorePrivate` flow, with our install prompt (one factory swap). |
| JS dialogs, permission prompts, context menus, file dialogs, auth, certificates, downloads | Client-drawn through CEF handlers today. | Client-drawn through delegates and factory swaps. |
| Password and autofill bubbles, autofill dropdown, install prompt, `<select>`, print preview | **Always drawn by Chrome**; CEF has no API for them. Our patch would intercept them (roughly 700–1,600 lines). | Factory seams (`AutofillPopupView::Create`, `AutofillBubbleHandler`, the install-prompt callback). Passwords' show and close calls are hard-wired to Views: a few patch sites. |
| Side panel | Unavailable (part of Chrome's `BrowserView`). | Views-dependent today; ours to build. |
| Passwords, autofill, history, profiles, import | Present in Chrome style. Import covers Firefox, Safari, Edge and bookmarks HTML. | Same services. No Chrome-profile importer exists in Chromium; ours to write. |
| macOS keychain item name | Fixed as "Chromium Safe Storage" without a patch (about 50 lines). | Ours to set. |
| Downloaded on demand | Yes: `framework_dir_path`, five helper apps, cef-rs `LibraryLoader`. CEF's stable API version lets one host load newer builds, but any API our patch adds is "Experimental" and tied to one build. | Yes; the component format, updater and signing are ours. |
| Initial work (researchers' estimates) | About 2,000–5,500 lines across CEF and Chromium, plus gpui integration | About 20,000–35,000 lines of C++ and 5,000–10,000 of Rust. About 3–4 months for a macOS slice (plus 2–3 months learning Chromium), then 6–10 months for Windows, Linux and the long tail. |
| Ongoing work | Rebase our patch onto each CEF branch (every ~4 weeks), or each Extended branch (every ~8 weeks). CEF's maintainers carry the rest: 117 Chromium patches, 14,679 lines. Our C1–C3 patches sit in Chrome's Views interface code, which churns heavily (`browser_view.cc`: 407 commits in 12 months). | Rebase every Extended Stable milestone (8 weeks, about 6–7 a year) plus weekly security picks. Estimated 25–40% of a solo developer's time indefinitely, or 40–60% tracking every two-week stable release. Our layer is mostly new files, and the narrow delegates barely move (2–10 commits a year). `BrowserWindow`'s ~90 methods change about every 8 days, mostly as stubs to add. |
| Build machines | Same as Chromium: 16 GB+ RAM (32 GB recommended), 150 GB per Debug tree on macOS/Windows, about 4 hours on 16 cores. Cross-compiling Windows from Linux is unsupported for CEF. | Same, at least 100 GB per checkout. Windows can be cross-built from Linux (without Crashpad reports); macOS must build on a Mac, and Google's remote execution doesn't serve Mac builds for outsiders. |

## Findings that apply to both

**gpui draws each window into one GPU surface.** On macOS, a gpui window is a single `GPUIView` with one `CAMetalLayer`, holding the whole scene: panes, menus, popovers and the floating timer ([`gpui_macos/src/window.rs`](https://github.com/zed-industries/zed/blob/56934ec0560bce8929025497411de7f5322fb6ca/crates/gpui_macos/src/window.rs) at `56934ec0`: the view is made layer-backed and added to the content view around L1187–L1202; its `CAMetalLayer` is released with the window around L1389).

So any embedded native browser view sits above all of gpui's drawing in its rectangle. Menus, the command palette, drag previews and the floating Pomodoro timer would disappear behind a browser pane. This is the airspace problem every native-view embedding has; Windows child `HWND`s and X11 child windows behave the same way.

**How Dia handles it.** Class and file names are read from Dia 1.53.0's main binary strings and Swift path list ([teardown data](../teardowns/dia/README.md#files)); what they do is inferred from the names:

| Problem | Dia | Names |
| --- | --- | --- |
| Pages in panes | Chromium's content view attaches to and detaches from a Swift-owned pane host view | ArcCore `createPaneHostView`, `attachToPaneHostView`, `detachFromPaneHostView` |
| Floating UI over pages | Native popovers and panel windows (small separate windows), plus overlay views | `NSPopover+SwiftUI`, `DialogPanelWindowController`, `FloatingInputPanelController`, `GlobalOverlayModifier`, `AssistantOverlayController` |
| Pane resize and animation | Snapshots during transitions; page width held fixed while the sidebar resizes | `PaneTransitionSnapshotView`, `PaneContentTransitionSnapshot`, `SidebarResizePaneTransition`, `PaneTransitionContentWidthLock`, `preservesPaneTransitionCornerRadius` |
| Dragging | A snapshot of the page as the drag preview | `ContentSnapshotDraggingPreviewController`, `ContentSnapshotDraggingPreviewView` |
| Drop targets over a page | An overlay view | `DragDestinationOverlayViewController` |
| Tab previews | Engine-generated thumbnails | `ArcWebContentsThumbnailsGenerator` |

**Update, October 17, 2026:** GPUI Fast's window composition already does this layering. It places native views between gpui's content and its overlays on macOS, Windows and Linux, and the native prototype draws gpui dialogs over a CEF page with it (see [cross-platform-core.md](../../cross-platform-core.md#prototype-status-october-17-2026)). The split below is kept as the fallback for stock gpui.

AppKit composites every view and popover as its own layer, so Dia gets layering over Chromium for free. gpui draws a window into one surface, so we have to add the layering. The plan follows Dia's split:

1. **Floating UI as pop-up windows.** Menus, popovers, the command palette and the floating timer open as small borderless gpui windows above the main one. This is Dia's `NSPopover` and panel pattern, and it is the ordinary pattern elsewhere too: Windows owned pop-up windows, Wayland's `xdg_popup` surface for menus, X11 override-redirect windows. gpui already supports several windows. What's needed is letting its menus and popovers open as separate windows. The pop-ups must not take keyboard focus from the main window (a non-activating panel on macOS) and must position correctly across monitors.
2. **Snapshots while anything moves.** Pane resize, drag, maximize and sidebar open/close show a still image of the page drawn by gpui, then restore the live view. This avoids the page lagging its pane by a frame or two.
3. **An overlay surface only for effects that must sit on the page,** such as a drop-target highlight during a drag. This is a second transparent layer above embedded views with click-through where empty. Dia uses an overlay view for the same thing. It is the least portable piece: fiddly on Windows, and X11 needs a compositor for transparency. So keep it to these few cases.
4. **Compositing the page into gpui's scene is a later option, not the plan.** Chromium renders off-screen and gpui draws the frame as a texture. That gives full consistency but means forwarding input, IME, drag-and-drop and accessibility by hand, and protected video generally can't be drawn this way. With CEF it would also rule out extensions, because off-screen rendering forces Alloy style; with our own build it stays possible. CEF's off-screen view (BSD-3) is the reference.

**Google's constraints are the same either way** ([own-chromium.md §5](own-chromium.md#5-google-service-constraints-for-a-third-party-build)):
- **Chrome Sync** has been closed to Chromium derivatives since March 15, 2021; sync is ours.
- **Safe Browsing's** free API is non-commercial only; the commercial product is Web Risk.
- **Widevine** needs a licence agreement (no fee), and Brave's agreement forbids redistributing the CDM binary.
- **Chrome Web Store** terms §4.4.2 forbid access "by any means other than through the interface that is provided by Google". Installing through the real store page in a tab is the safe reading; it needs a legal check before release.

**Chrome now ships every two weeks.** Since Chrome 153 (September 8, 2026), stable releases come every two weeks. Extended Stable stays at eight weeks and is aimed at "Chromium embedders" ([Chrome blog, March 3, 2026](https://developer.chrome.com/blog/chrome-two-week-release)). CEF follows: a branch for each even milestone (about every four weeks), with Extended branches every fourth milestone (about every eight weeks). Either way, a downloadable browser must ship security updates about weekly. That makes an automated build-and-release pipeline for three OSes a requirement from the first release.

## Recommendation

**Option D, our own Chromium build, is the long-term answer**, for three reasons that grow rather than shrink over time:
1. **Panes.** On macOS, CEF's only feasible Chrome-style embedding is a separate `NSWindow`, which brings key-window, focus, resize-lag, Spaces and overlay problems for every browser tab. A true in-view embedding inside CEF would mean a much larger Chromium change, which the maintainer warned "might cause undefined behavior". Our own build embeds the page's `NSView` directly, and can later composite pages into gpui.
2. **UI drawn by gpui.** With CEF, every Chrome surface we take over is a patch inside Chrome's Views code, where CEF itself has no hooks; it would never go upstream and would be rebased for as long as the product exists. With our own build, the same surfaces are delegates and factory swaps behind our own `BrowserWindow`, in new files that rarely conflict.
3. **Extension behaviour.** Our windows are normal Chrome windows to extensions, not popups. The extension toolbar, popups and menu use Chromium's own model classes.

CEF stays useful in two ways:
- **Its BSD-3 code is a reference and a source.** Alloy native-parent hosting on Windows and Linux and the off-screen view, plus CEF's patch tooling, can be adapted with notices. That suits AGENTS.md's licensing rule, since the licence permits reuse.
- **It's the fallback.** If the prototype shows our own Mac embedding is out of reach, C (Chrome's browser as a child window, with our pop-up windows above it) is the compromise. It has known limits, but it's working code.

**How to keep D affordable** (from both reports):
- Start from pristine Chromium with a Brave-style layout: changes in our own directories first, `chromium_src` overrides second, and only trivial patches to upstream files.
- Ride Extended Stable (8 weeks) and take security fixes in between; automate patch application, three-OS builds and release.
- Begin with macOS. Long-tail dialogs start as stubs that decline until we need them.
- Build on the Mac (217 GiB free; a Debug tree needs about 150 GB) or the Fedora machine for Linux and cross-built Windows.

**The prototype that decides it**, time-boxed, on macOS: `content_shell` plus a stub `BrowserWindow` (the `WebUIBrowserWindow` in Chromium's own tree is the template), with:
- one tab's `NSView` in a gpui pane;
- a JS dialog and a permission prompt drawn by gpui;
- an extension's action popup `WebContents` in a gpui pop-up window;
- a Web Store install with the prompt drawn by gpui;
- a gpui menu opened as a pop-up window over the browser pane, and a snapshot standing in for the page during a pane resize.

If all five work, D is confirmed. If the embedding or event-loop sharing fails, measure CEF's child-window option C against the same five checks before choosing.

## Precedents: Dia and Helium

Both ship their own Chromium builds, on the same milestone as each other in October 2026, but they spend their patches very differently:

| | Dia 1.53.0 | Helium ([`imputnet/helium`](https://github.com/imputnet/helium/tree/832faa7822566270e10c0d3262f702f9d0fea81f) at `832faa78`, October 16, 2026) |
| --- | --- | --- |
| Chromium | 155.0.8059.80 inside `ArcCore.framework` ([teardown](../teardowns/dia/README.md)) | 155.0.8059.84 (`chromium_version.txt`) |
| Base | Their own build | ungoogled-chromium's tooling and 70 of its patches |
| Patches | Source closed, but a [comparison with stock Chrome](../teardowns/dia/chromium-changes.md) shows its own `arc/` tree (about 110 logged source paths): one file per Chrome interface factory in `arc/browser/ui/`, a native ad blocker, importers and AI services; about three-quarters of Chrome's Views interface removed | 346 in `patches/series`: 257 Helium (`core`, `settings`, `ui`), 70 ungoogled-chromium, a few each from Inox, Brave, Iridium, Bromite and Debian, 2 upstream fixes |
| Interface | **Replaced.** Native Swift UI over an Objective-C++ embedding API (205 headers); Chromium's UI arrives as data | **Chrome's own interface, restyled.** `helium/ui/*` patches change layout constants and components; there is no embedding API |
| Extensions and Web Store | Supported (Web Store installs through ArcCore) | Supported. It keeps ungoogled's `disable-webstore-urls.patch` but adds `proxy-extension-downloads.patch` and `fixups-chrome-webstore-script.patch`, sending extension downloads through Helium's own self-hostable service (`helium-services`) |
| Licence | Proprietary | GPL-3.0, so its patches can't be used in a proprietary product. Ungoogled-chromium's own patches are BSD-3. |

**Lesson for option D [inferred]:** keeping a patched Chromium current is within reach of a small team when the browser keeps Chrome's own interface; Helium shows it. The expensive part is replacing the interface, which is Dia's approach and ours. Helium's extension proxy is also a working example of making the Web Store usable on top of ungoogled-chromium's patches, though that doesn't settle the Web Store terms question above.

## Still unverified

- Whether Web Store installs work in CEF Chrome style, and what `chrome.action.openPopup()` does there (prototype check on Windows).
- Whether Extended Stable has public source branches usable by embedders.
- Widevine licence terms and approval time for a small vendor; Web Risk pricing and fit.
- Real build times on Macklin's machines.
- Whether two run loops can share one `NSApplication`: gpui's `GPUIApplication` lacks CEF's `CefAppProtocol` selectors, and Chromium needs `CrAppProtocol` either way.
