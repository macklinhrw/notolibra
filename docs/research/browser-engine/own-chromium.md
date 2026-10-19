# Notolibra browser component as our own patched Chromium build with an ArcCore-style API

Date: October 17, 2026. Research only; no Chromium checkout was made.

## Pinned revisions

| Source | Pin |
| --- | --- |
| Chromium `main` (read via the official GitHub mirror `chromium/chromium`, same SHA as gitiles) | [`58454d73e25bfac1610e92556a37a1c0fc1fa89e`](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e) (committed 2026-10-17 17:41 UTC; `chrome/VERSION` = 158.0.8111.0) |
| ungoogled-chromium | [`c7b4b99`](https://github.com/ungoogled-software/ungoogled-chromium/tree/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238) (2026-10-15, Chromium 155.0.8059.84) |
| ungoogled-chromium-macos | [`b1238bb`](https://github.com/ungoogled-software/ungoogled-chromium-macos/tree/b1238bb72b02cd36219991d9029c1c65183ea295) |
| ungoogled-chromium-windows | [`9d0cd62`](https://github.com/ungoogled-software/ungoogled-chromium-windows/tree/9d0cd624438cd90148b38f34abcded048b6cd62c) |
| ungoogled-chromium-portablelinux | [`9e6902e`](https://github.com/ungoogled-software/ungoogled-chromium-portablelinux/tree/9e6902e95b2a01cc35548c101ff9c38d6c2ec90a) |
| ungoogled-chromium-wiki (FAQ) | [`13688a9`](https://github.com/ungoogled-software/ungoogled-chromium-wiki/tree/13688a9e246016f2566120e8532cf771c3681a90) |
| brave-core | [`40baf8d`](https://github.com/brave/brave-core/tree/40baf8d82851b7e05af89204e5e1f9d3995be745) (2026-10-17) |
| Dia ArcCore (from our teardown) | Chromium 155.0.8059.80 + "arc" Objective-C++ layer |

Labels used on every finding: **[source]** confirmed from source, **[official]** official statement (docs, policy page, maintainer statement), **[inferred]** my inference.

Deviations from the brief, stated up front:
- **Gitiles logs were unusable.** After about 25 requests `chromium.googlesource.com` redirected my IP to a Google "sorry" captcha page (HTTP 302 to `google.com/sorry`). I did not try to get around it. File reads at the pinned SHA had already succeeded. For churn counts (item 3) I used the commit-by-path API of the official GitHub mirror `chromium/chromium`. Its `main` HEAD is the same SHA as gitiles.
- **Path-filtered counts follow no renames.** A file that moved during the year undercounts its earlier history.
- **Primary sources I could not reach.** The Chrome Web Store clause and the Widevine terms are summarised from Google's own pages through a fetch tool, not read in full. The Safe Browsing Update API's separate terms-of-service page was not read. I quote clause numbers only where the tool returned them.

---

## 1. ungoogled-chromium

### What it changes

**[source]** The repo is a quilt patch set plus two source processors and a flags file ([design.md](https://github.com/ungoogled-software/ungoogled-chromium/blob/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238/docs/design.md)):
- **Patches.** `patches/series` lists 108 patches: `core/` (Google-service and binary removal, "must be kept up-to-date") and `extra/` (feature flags and privacy options, "not guaranteed to persist"). Platform repos add 23 (macOS), 27 (Windows) and 9 (portable Linux) more ([series](https://github.com/ungoogled-software/ungoogled-chromium/blob/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238/patches/series)). Most `core` patches are inherited from Inox, Iridium and Bromite.
- **Domain substitution.** `domain_regex.list` has 21 rules. `domain_substitution.list` names 17,823 files where Google and other domains are rewritten to non-existent `*.qjz9zk` hosts. `block-trk-and-subdomains.patch` then blocks any request to those hosts and shows an infobar. The doc itself says this is "a crude process, and may not be easily undone".
- **Binary pruning.** `pruning.list` removes 14,128 files, namely prebuilt executables, libraries and other machine code, so the tree is built from source.
- **GN flags** ([flags.gn](https://github.com/ungoogled-software/ungoogled-chromium/blob/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238/flags.gn)):
  - `safe_browsing_mode=0`
  - `google_api_key=""`, `google_default_client_id=""`, `google_default_client_secret=""`
  - `enable_widevine=true`
  - `enable_mdns=false`, `enable_remoting=false`, `enable_reporting=false`
  - The macOS and Windows repos add `ffmpeg_branding="Chrome"` and `proprietary_codecs=true`.

### Consequences for each requirement

| Area | What ungoogled-chromium does | Effect on Notolibra | Label |
| --- | --- | --- | --- |
| **Chrome Web Store installs** | `disable-webstore-urls.patch` removes Web Store hooks. It makes the webstore origin no longer require a dedicated process. It sets the migrator's update URL to `chrome://blank/`, and a content-verifier branch returns "not from store". `disable-gaia.patch` guts `GaiaAuthFetcher`. The FAQ says: "Yes, but not via the Chrome Webstore interface." Users fetch a CRX from `clients2.google.com/service/update2/crx?...` and install it through a flag, `file://`, or drag-and-drop. | **Directly opposes "Web Store installs".** We would have to revert or skip these patches. | [source] [patch](https://github.com/ungoogled-software/ungoogled-chromium/blob/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238/patches/core/ungoogled-chromium/disable-webstore-urls.patch), [FAQ](https://github.com/ungoogled-software/ungoogled-chromium-wiki/blob/13688a9e246016f2566120e8532cf771c3681a90/faq.md) |
| **Extension auto-update** | FAQ: "There is currently no built-in functionality for auto-updates"; it points to the third-party [chromium-web-store](https://github.com/NeverDecaf/chromium-web-store) extension. | A product browser needs Chromium's own updater, which the patch disables. | [official] |
| **Safe Browsing** | Disabled (`safe_browsing_mode=0` plus patches). FAQ: it "communicates with Google servers"; users are told to use uBlock Origin. | We start with no malware or phishing protection. See item 5. | [source]/[official] |
| **Sync** | `disable-gaia.patch` and empty OAuth client ID and secret. No Chrome sync. | Same as plain Chromium without Google's keys (item 5). Our own sync replaces it. | [source] |
| **Widevine** | The flag is on, but no CDM is shipped. The FAQ has users copy `WidevineCdm` from a Google Chrome `.deb` and add `--enable-widevine`. | For a product this is not viable. We would need a Widevine licence (item 5). | [official] |
| **Password manager** | Default off ("Offer to save passwords: Disabled", "Auto sign-in: Disabled") per [default_settings.md](https://github.com/ungoogled-software/ungoogled-chromium/blob/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238/docs/default_settings.md). Only the default changes, and local storage still works. | Fine; we set our own defaults. | [source] |
| **Autofill** | `0003-disable-autofill-download-manager.patch` stops server-side form predictions. Upstream's default Autofill server is `https://content-autofill.googleapis.com/` ([autofill_crowdsourcing_manager.cc](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/components/autofill/core/browser/crowdsourcing/autofill_crowdsourcing_manager.cc)). "Payment autofill: Disabled" by default. | Local address and card autofill still exists, but field-type accuracy loses the server hints. | [source] |
| **Other** | Update pings, RLZ, crash reporter, GCM, field-trial fetch, domain reliability, privacy sandbox, AI features and others are removed. | Most of this we want (no Google phone-home). | [source] |

### Patch count and rebase process

- **Cadence [source].** In the last 12 months the GitHub releases API shows 66 releases (point releases included). The git log shows one "Update to Chromium X" commit for nearly every upstream stable or security drop. Examples: 154.0.8037.57 (2026-09-16), 154.0.8037.92 (09-29), 154.0.8037.97 (10-02), 155.0.8059.39 (09-30), 155.0.8059.79 (10-13) and 155.0.8059.84 (10-15). The repo has about 103 commits since 2025-10-17.
- **Tooling [source].** The workflow is in [docs/developing.md](https://github.com/ungoogled-software/ungoogled-chromium/blob/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238/docs/developing.md):
  - `utils/downloads.py` fetches the source tarball.
  - `devutils/update_lists.py` regenerates the pruning and domain lists.
  - `quilt push -a --refresh` refreshes the patches; on failure, `quilt push -f`, edit, `quilt refresh`, repeat.
  - `devutils/validate_config.py`, `validate_patches.py` and `check_files_exist.py` then check the result.
- **Division of labour [source].** The org runs separate packaging repos per platform. The macOS repo's notarised builds run on Depot-sponsored runners. The README says they "reduce build times from days to hours".
- **Licence [source].** [BSD-3-Clause](https://github.com/ungoogled-software/ungoogled-chromium/blob/c7b4b99027bb6f9f33848fdbee8a319a3ba3b238/LICENSE). Some inherited patches carry Inox, Iridium or Bromite licences. The design doc links Inox's LICENSE, and the others should be audited before we copy.

### Is it a good base for us?

**[inferred] No as a base; yes as a source of a few patches and process.** Reasons:
1. Its goals (strip or neutralise Google services and add privacy flags) conflict with ours (Web Store, extensions that update, Widevine). Of its 108 patches, roughly 50 are optional `extra/` feature flags we do not need. Domain substitution touches 17,823 files and mangles `chrome.google.com` and `clients2.google.com`, the exact hosts we need for Web Store installs and extension updates.
2. Domain substitution also changes line contents across thousands of files. That makes our own patches rebase against a mutated tree rather than pristine upstream. Brave's rule is the opposite: keep upstream pristine and put changes in overrides ([item 3](#3-churn-and-how-brave-stays-maintainable)).
3. What to take:
   - the pruning idea and list, if we want a reproducible source-only build;
   - `disable-crash-reporter`, `disable-gcm`, `disable-domain-reliability`, `disable-update-pings`, `disable-rlz`, `disable-fetching-field-trials` and `disable-network-time-tracker`;
   - the `flags.gn` set;
   - the quilt discipline, and the per-platform packaging repos as templates.
4. Our patch set should be tiny and ours: Brave-style (`chromium_src` plus `patches/`), with our embedding layer as new files.

---

## 2. Embedding the `//chrome` layer in a custom host

**Overall [source]:** Chromium has no supported embedding API for `//chrome`. `content/` is the embedding layer and explicitly excludes "Extensions, SpellCheck, Autofill, Sync, Safe Browsing, Translate" ([content/README.md](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/content/README.md)). We need those, so we must live in `//chrome` and replace Chrome's Views UI. Chrome's UI is the Views layer: `chrome/browser/ui/views` has 2,308 non-test `.cc/.mm/.h` files at the pin, and `chrome/browser/ui/cocoa` another 106 (counted from the git tree API at the pinned SHA). Source reading shows the seams are of three kinds: clean delegates, single-function factories that need a one-line patch, and Views-hard-wired code.

### 2.1 The big one: `BrowserWindow`

- **[source]** [`chrome/browser/ui/browser_window.h`](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/browser_window.h) (511 lines) declares `BrowserWindow : public ui::BaseWindow`. It has about 70 `virtual` lines in its own body (two more `Close`/`Show` lines are commented out). `ui::BaseWindow` adds 23 more. So roughly **90+ methods** to implement. They cover title and loading animations, toolbar and location bar, find bar, translate and bookmark bubbles, intent picker, download bubble, keyboard pre-handling, drag handling, fullscreen/exclusive access, avatar bubble, tab search bubble, eye dropper, and `GetAutofillBubbleHandler()`.
- **[source]** `Browser` is created through the static `BrowserWindow::CreateBrowserWindow(...)`. Its only definition is [`views/frame/browser_window_factory.cc`](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/views/frame/browser_window_factory.cc). It already branches to an alternative implementation, `WebUIBrowserWindow`, when `webui_browser::IsWebUIBrowserEnabled()`. So a one-line branch for our `NotolibraBrowserWindow` fits the existing pattern.
- **[source]** `WebUIBrowserWindow` ([header](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/webui_browser/webui_browser_window.h), [source](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/webui_browser/webui_browser_window.cc)) is Chromium's own second `BrowserWindow`. It is the best size benchmark available:
  - the `webui_browser` directory is about 4,780 non-test, non-mojom lines;
  - `webui_browser_window.cc` alone is 1,361 lines and contains 54 `NOTIMPLEMENTED_LOG_ONCE()` stubs;
  - it still depends on Views for the location bar, side panel and exclusive access (see its [BUILD.gn](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/webui_browser/BUILD.gn)), so it is not a Views-free proof.
- **[source]** Chromium is moving toward smaller interfaces. [`BrowserWindowInterface`](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/browser_window/public/browser_window_interface.h) (31 virtuals) is the narrow, non-Views view of a window. [`browser_window_features.h`](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/browser_window/public/browser_window_features.h) (567 lines) is a feature container. [`EmbedderBrowserWindowFeatures`](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/browser_window/public/embedder_browser_window_features.h) is a class whose comment says it is "only be used by Chromium embedders" and Brave already patches it. This is the closest thing to an official embedder seam in `//chrome`, but it is a hook for extra state, not a UI abstraction.
- **[source]** Not every window-bound feature uses the interface yet. `ManagePasswordsUIController` still includes `browser_window.h` alongside `browser_window_interface.h`, and `BrowserView` is a 6,179-line `.cc` with 1,417-line header.

### 2.2 Surface-by-surface seams

| Surface | Seam in source | Verdict |
| --- | --- | --- |
| **Extension toolbar actions and popups** | [`ExtensionsContainer`](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/extensions/extensions_container.h) is a 9-method abstract class resolved with `ExtensionsContainer::From(BrowserWindowInterface&)`. `ExtensionActionViewModel` is described in-source as "platform-agnostic extension action UI logic" that "works with platform-specific `ExtensionActionDelegate`" ([header](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/extensions/extension_action_view_model.h)). `ExtensionActionDelegate` has about 9 methods; the key one is `TriggerPopup(std::unique_ptr<ExtensionViewHost>, ...)`. The model code calls `ExtensionViewHostFactory::CreatePopupHost(...)` itself, then hands the host (which owns a `WebContents`) to the delegate. Chromium also has `ExtensionsMenuViewModel` and `ExtensionsToolbarViewModel` model-layer classes, plus `WebUIToolbarExtensionsContainer`, a second `ExtensionsContainer` implementation. | **Clean delegate.** We implement `ExtensionActionDelegate` and `ExtensionsContainer`; the popup `WebContents` is placed in a gpui popover. [source] |
| **Permission prompt** | `permissions::PermissionPrompt` is a platform-independent abstract class ([components/permissions/permission_prompt.h](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/components/permissions/permission_prompt.h)), plus a nested `Delegate` (about 25 methods: `Accept`, `AcceptThisTime`, `Deny`, `Dismiss`, `Requests()`, quiet-UI reason, etc.). Chrome creates it via the free function `CreatePermissionPrompt(web_contents, delegate)` ([header](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/permission_bubble/permission_prompt.h)), whose implementation lives in `views/permissions/`. | **Factory seam.** Replace the one factory function. The data model (requests, origin, quiet reason) is all in the delegate. [source] |
| **JavaScript dialogs** | `content::JavaScriptDialogManager` has 4 methods (`RunJavaScriptDialog`, `RunBeforeUnloadDialog`, `HandleJavaScriptDialog`, `CancelDialogs`) ([header](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/content/public/browser/javascript_dialog_manager.h)). Chrome's `TabModalDialogManager` takes a `TabModalDialogManagerDelegate` and a `TabModalDialogView` (2 methods) ([manager](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/components/javascript_dialogs/tab_modal_dialog_manager.h)). | **Cleanest seam.** Either implement `content::JavaScriptDialogManager` via `WebContentsDelegate::GetJavaScriptDialogManager`, or supply the delegate. [source] |
| **Context menus** | `content::WebContentsViewDelegate::ShowContextMenu` is the platform hook. Chrome's `RenderViewContextMenu` (672-line header) builds a `ui::SimpleMenuModel`, and `RenderViewContextMenuBase::ToolkitDelegate` (`Init`, `Cancel`, `UpdateMenuItem`, `RebuildMenu`) is the toolkit hand-off ([header](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/components/renderer_context_menu/render_view_context_menu_base.h)). | **Clean.** The menu model is data; we serialise it (ArcCore's `ArcMenuModel`). The single patch point is where Chrome constructs `RenderViewContextMenuViews`/Mac equivalents. [source] |
| **Extension install prompt** | `ExtensionInstallPrompt::ShowDialogCallback` is a constructor parameter, but the Web Store and most call sites pass `GetDefaultShowDialogCallback()`, whose single implementation is in `views/extensions/extension_install_dialog_view.cc:764` ([prompt](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/extensions/extension_install_prompt.h), [impl](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/views/extensions/extension_install_dialog_view.cc)). The data (`InstallPromptData`, `DoneCallback`) is non-Views. | **One-function patch.** Replace the default callback to emit the prompt data to gpui and call `DoneCallback` with the result. [source] |
| **Password save / manage bubbles** | `PasswordsClientUIDelegate` (about 20 callbacks) receives events; `PasswordsModelDelegate` (239-line header, about 55 virtuals) exposes the full state the bubble needs. `ManagePasswordsUIController` creates and closes the bubble by calling Views statics (e.g. `PasswordBubbleViewBase::CloseCurrentBubble()`, mpuc.cc lines 1316, 1345) ([controller](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/passwords/manage_passwords_ui_controller.cc)). The account chooser, auto sign-in and leak prompts are `virtual Create*Prompt` methods (overridable). | **Model is clean; the show/close calls are hard-wired.** A handful of patch sites. [source] |
| **Autofill popup (suggestions)** | `AutofillPopupView::Create(controller, ...)` is a static factory with an abstract view (`Show`, `Hide`, `OnSuggestionsChanged`, sub-popup, a11y) ([header](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/autofill/autofill_popup_view.h)). The `AutofillPopupController` supplies the rows. | **Factory seam.** [source] |
| **Autofill save/offer bubbles** | `autofill::AutofillBubbleHandler` is an interface with about 20 `Show...Bubble` methods (save card, IBAN, address profile, virtual card, mandatory reauth, Wallet reminders, etc.), returned by `BrowserWindow::GetAutofillBubbleHandler()` ([header](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/autofill/autofill_bubble_handler.h)). | **Clean delegate**, but many bubble types. Most (virtual cards, payments, Wallet) can return `nullptr` without Google Pay. [source]/[inferred] |
| **HTTP auth, client cert, screen-share picker, external protocol, color chooser, file chooser, print preview, hung-renderer, certificate errors** | `LoginHandler::Create(...)` ([header](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/ui/login/login_handler.h)) and `DesktopMediaPicker::Create(...)` ([header](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/media/webrtc/desktop_media_picker.h)) are static factories with abstract bases. The rest are free `Show*` functions or `WebContentsDelegate` callbacks (`wcd.h` has 132 virtuals). Each is a separate small patch; I did not read each implementation. | **Per-surface factory/free-function patches** [source for the first two, inferred for the rest]. |
| **Side panel, tab-modal dialogs (WebContentsModalDialogManager), download bubble, translate, find bar, zoom, intent picker, tab search** | `BrowserWindow` methods (translate, download bubble, find bar via `CreateFindBar()`) or `web_modal::WebContentsModalDialogHost` (returned by `BrowserWindow`/`BrowserWindowInterface`). The side panel is a `Browser`-level Views feature; `webui_browser_side_panel_ui` shows an alternative. | **Mixed.** The `BrowserWindow` ones are required overrides (stubs allowed). The side panel and `WebContentsModalDialogHost` need real implementations. [inferred] |

**Summary of the pattern [inferred]:** model code is mostly already separated from Views (ViewModels, controllers, delegates), but the final "show it" step is almost always a call into a Views factory or static. Our layer implements each interface once and patches the factory so it returns our object. The long tail is large in count (Chrome ships dozens of bubbles and dialogs), but each is small and can be a stub that auto-declines until we need it.

### 2.3 Hosting the tab's web contents in a foreign window

- **macOS [source].** `WebContentsViewMac::GetNativeView()` returns the content NSView ([web_contents_view_mac.mm](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/content/browser/web_contents/web_contents_view_mac.mm)). The renderer view (`RenderWidgetHostViewMac`) is added to it with `addSubview` (line 489) and sized by autoresizing mask (485-486). `content_shell` shows the whole embedding: [`shell_platform_delegate_mac.mm`](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/content/shell/browser/shell_platform_delegate_mac.mm) lines 226-230 fetch the web view with `GetNativeView().GetNativeNSView()` and `[window.contentView addSubview:web_view]`. Chrome's Views path instead uses `ViewsHostableView` plus remote-cocoa (`web_contents_view_mac.mm` lines 775-790). A plain NSView of our own can host the content without Views. So **re-parenting a tab between our panes is plausible on macOS**, which matches ArcCore's `attachToPaneHostView`/`detachFromPaneHostView`. [inferred for re-parenting; the add-as-subview mechanism is source]
- **Windows and Linux [source].** `content_shell` uses `views::WebView` inside a Views widget there ([shell_platform_delegate_views.cc](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/content/shell/browser/shell_platform_delegate_views.cc)). The embedded content is an Aura window, so it needs an Aura host. Placing it into a foreign top-level (our gpui HWND or X11 window) is the hard part. **[official]** CEF's maintainer says the Chrome-style native-parent mode was added for Windows and Linux ([issue #3294](https://github.com/chromiumembedded/cef/issues/3294), comments of 2022-04-12), says embedding on Wayland would need sub-surfaces ("embedding of 'windows' on Wayland is generally not supported"), and notes macOS is a different problem. We would have to build the same Aura-in-foreign-window plumbing ourselves. [inferred: no source file found that already does it for us]
- **Event loop [source].** Chromium on macOS needs the application object to be an NSApplication subclass implementing `CrAppProtocol` (`MessagePumpCrApplication`, [message_pump_apple.h](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/base/message_loop/message_pump_apple.h)) and `BrowserCrApplication` ([header](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/chrome_browser_application_mac.h)). gpui_macos owns the app run loop too. ArcCore sidesteps this by booting Chromium inside the Swift process (`initialize(config)` then `run()`, from our teardown). **Risk [inferred]:** two frameworks must share one NSApplication and one main thread. The fallback is a separate Chromium helper process whose compositor output (CAContext/CALayerHost) our window embeds, at the cost of hand-forwarding input, IME and accessibility. That needs a prototype.

---

## 3. Churn, and how Brave stays maintainable

### Churn in the last 12 months (2025-10-17 to 2026-10-17)

Counts of commits touching each path on `main`, via the commits-by-path API of the official mirror `chromium/chromium` ([example](https://github.com/chromium/chromium/commits/main/chrome/browser/ui/browser_window.h)). The gitiles `+log` endpoint was captcha-blocked (see top). No renames are followed.

| File | Commits in 12 months |
| --- | --- |
| `chrome/browser/ui/browser.h` | 132 |
| `chrome/browser/renderer_context_menu/render_view_context_menu.h` | 52 |
| `chrome/browser/ui/browser_window.h` | 43 |
| `content/public/browser/web_contents_delegate.h` | 27 |
| `chrome/browser/ui/browser_window/public/browser_window_interface.h` | 24 |
| `chrome/browser/ui/passwords/manage_passwords_ui_controller.h` | 20 |
| `chrome/browser/ui/toolbar/toolbar_action_view_model.h` | 12 |
| `chrome/browser/ui/autofill/autofill_popup_view.h` | 11 |
| `components/permissions/permission_prompt.h` | 10 |
| `chrome/browser/extensions/extension_install_prompt.h` | 10 |
| `chrome/browser/ui/extensions/extensions_container.h` | 8 |
| `chrome/browser/ui/autofill/autofill_bubble_handler.h` | 7 |
| `components/javascript_dialogs/tab_modal_dialog_manager.h` | 3 |
| `chrome/browser/ui/passwords/passwords_client_ui_delegate.h` | 3 |
| `content/public/browser/web_contents_view_delegate.h` | 2 |
| `content/browser/web_contents/web_contents_view_mac.mm` | 24 |
| `chrome/browser/ui/views/frame/browser_view.cc` | 407 |
| `chrome/browser/ui/webui_browser/` (directory) | 280 |

**[source] with [inferred] interpretation.** The `content/` delegate interfaces and the narrow delegates (JS dialogs, view delegate, passwords UI delegate) barely move. The `BrowserWindow` interface itself changes about every 8 days on average (43 commits), though many touch only comments or one signature. The pure-virtual set means any added method breaks our build until we stub it, so each rebase will have a handful of "new method" fixes. `WebUIBrowserWindow` is itself under heavy construction (280 commits), which is useful: Chromium engineers must keep their second implementation compiling, and their fixes are a ready template for ours.

### Release cadence

- **[official]** Chrome moves from four-week to a **two-week** cycle starting with Chrome 153 (stable September 8, 2026); Beta ships three weeks before stable; "Extended Stable will continue with its existing eight-week cycle", aimed at "enterprise administrators and Chromium embedders" ([Chrome for Developers blog](https://developer.chrome.com/blog/chrome-two-week-release)).
- **[source]** Consistent with ungoogled's tags: 152.0.7977.64 on 2026-08-15, 153.0.8010.36 on 09-03, 154.0.8037.57 on 09-16, 155.0.8059.39 on 09-30. `main` at the pin is already 158.
- **This changes the brief's premise.** The cross-platform-core document assumes "a rebase every four-week Chrome release". At two weeks (stable), that doubles the rebase count. Whether Extended Stable tags are published as source branches for embedders on the same terms is **not verified**; plan to confirm.

### How Brave keeps its patch set maintainable

**[source]** Brave's own document, [`docs/patching_and_chromium_src.md`](https://github.com/brave/brave-core/blob/40baf8d82851b7e05af89204e5e1f9d3995be745/docs/patching_and_chromium_src.md):
- Stated goal: "One of the primary goals of brave-core is to do changes in a way that makes it easy for Chromium rebases."
- Preference order: (1) changes only inside brave-core; (2) `chromium_src` overrides (the include path and compile order prefer `src/brave/chromium_src/<same path>`), using preprocessor `#define` tricks to rename or add `virtual`, plus subclass-and-override; (3) direct patches stored in `src/brave/patches/`, with the rule "We aim to make the only patches required to be trivial changes, and not nested logic changes."
- Explicit warning: Electron copied whole files and this "will lead to newer Chromium rebases over time using old stale code".

**[source]** Size at the pin (count of blobs in the `brave-core` tree):

| Item | Count |
| --- | --- |
| `patches/*.patch` | 1,296 |
| files under `chromium_src/` | 2,088 |
| files under `browser/` | 3,552 |
| `patches/chrome-browser-ui-*` | 267 |
| "Update from Chromium X to Chromium Y" commits in the last 12 months | 67 |
| commits on `master` in 12 months | about 10,370 |

Brave also patches the window-feature seam we would use (`patches/chrome-browser-ui-browser_window-public-embedder_browser_window_features.h.patch` and siblings).

**Rebase process [source]:** [Chromium-rebases wiki](https://raw.githubusercontent.com/wiki/brave/brave-browser/Chromium-rebases.md): bump the tag in `package.json`, `npm run sync` (tries to apply all patches); fix patches that fail to apply (moved files, changed context, removed code); `update_patches`; regenerate strings; check toolchain versions. Brave's licence is MPL-2.0.

**[inferred] Take-away.** Brave needs about 1,300 patches and 2,000 override files with a large team to follow Chromium. Our embedding layer would be new files (low conflict) plus a few dozen patches on factories, so it would be an order of magnitude lighter than Brave, but its rebase mechanics should copy Brave's: patch directory keyed by file path, overrides before patches, and a script that reports which patches broke.

---

## 4. Build requirements per platform

All **[official]** from the Chromium docs at the pinned SHA: [mac](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/docs/mac_build_instructions.md), [windows](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/docs/windows_build_instructions.md), [linux](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/docs/linux/build_instructions.md), [win_cross](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/docs/win_cross.md).

| | macOS | Windows | Linux |
| --- | --- | --- | --- |
| Host | "A Mac, Intel or Arm" | x86-64 Windows 10 or newer | x86-64; Ubuntu is the main dev platform |
| Toolchain | Xcode and the macOS SDK matching `mac_sdk_official_version`; Arm Macs need extra setup | Visual Studio 2026 (>= 18.0.0) with Windows 11 SDK; clang-cl | clang; libc++ only; gcc "kept building by community" |
| RAM | not stated | "at least 8GB ... More than 16GB is highly recommended"; "64 GB is not excessive" | at least 8 GB, more than 16 GB recommended; swap advice for low RAM |
| Disk | not stated in that file | at least 100 GB, NTFS | at least 100 GB (about 50-80 GB for build on HDD) |
| Cores | not stated | "The more cores the better (20+ is not excessive)" | not stated |
| Checkout | `fetch --git-cache chromium`: git cache about 30 GB; "30 minutes on even a fast connection, and many hours on slower ones" | same | same |
| Cross-compiling | The docs describe no Linux-to-Mac build | Windows can be cross-built from Linux or Mac (`target_os = ['win']`; `.asm` stubbed so Crashpad cannot report, per win_cross.md) | Arm cross-build documented separately |
| Remote execution | "For external contributors, Reclient does not support Mac builds" | Google RBE access is invite-only and best-effort | Siso against any REAPI-compatible backend is documented, including a "non Google RBE" recipe with a worker image |

- **Typical build times [official]: not stated.** The docs give no wall-clock figures for a full or incremental build. Evidence I could find: ungoogled-chromium-macos says Depot runners reduced build times "from days to hours" ([README](https://github.com/ungoogled-software/ungoogled-chromium-macos/blob/b1238bb72b02cd36219991d9029c1c65183ea295/README.md)). Their free-runner pipeline chains **21 jobs** with a default `ninja` budget of 328 minutes each ([building.yml](https://github.com/ungoogled-software/ungoogled-chromium-macos/blob/b1238bb72b02cd36219991d9029c1c65183ea295/.github/workflows/building.yml), [github_build.sh](https://github.com/ungoogled-software/ungoogled-chromium-macos/blob/b1238bb72b02cd36219991d9029c1c65183ea295/.github/scripts/github_build.sh)). The Windows pipeline chains **17 jobs** with a 3.5-hour `ninja` timeout each ([reusable-build.yml](https://github.com/ungoogled-software/ungoogled-chromium-windows/blob/9d0cd624438cd90148b38f34abcded048b6cd62c/.github/workflows/reusable-build.yml), [build.py](https://github.com/ungoogled-software/ungoogled-chromium-windows/blob/9d0cd624438cd90148b38f34abcded048b6cd62c/build.py)). **[inferred]** This means a full official-config build on small CI runners is tens of hours of compute, and a modern 16-24 core workstation is the sensible target (a few hours for a clean build; incremental builds after a one-file change relink `chrome`/framework in minutes, but a rebase touching thousands of files rebuilds much of it). The bundled official-build flags (`is_official_build=true`, `use_thin_lto=true`, `chrome_pgo_phase=2`, per the ungoogled macOS and Windows `flags.*.gn`) are the slow ones; development builds can drop them.
- **Per-platform builds [inferred]:** build natively where possible. macOS: needs a Mac with Xcode (and the code signing and notarisation steps; ungoogled's macOS repo documents ad-hoc signing and notarisation via `MACOS_CERTIFICATE_NAME`/Apple ID variables). Windows: a Windows VS host is the documented path, or Linux cross-build with the stated limitations (we would not get Crashpad reports). Linux: any Ubuntu box. This matches the existing guidance that the checkout (about 100 GB) belongs on the Fedora machine or a dedicated drive, not the shared Mac disk (AGENTS.md disk rules).
- **Shared caching [official]:** Siso can use any REAPI backend (Linux doc). Google's own RBE is invite-only for external contributors ("best-effort process"). Remote execution for Mac targets is not offered to non-Googlers. A self-hosted REAPI cache is therefore possible for Linux and Windows builds, but macOS would rely on local ccache ([ccache_mac.md](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/docs/ccache_mac.md)) or a Mac build machine. [inferred]

---

## 5. Google service constraints for a third-party build

| Service | Constraint | Label |
| --- | --- | --- |
| **Chrome sync** | Announced to vendors: from **March 15, 2021**, Chromium derivatives lose access to Google-exclusive APIs, "Chrome Sync is the most notable"; vendors should remove `google_default_client_id`/`google_default_client_secret` or pass `--allow-browser-signin=false` ([chromium-packagers thread](https://groups.google.com/a/chromium.org/g/chromium-packagers/c/SG6jnsP4pWM)). The [API keys page](https://www.chromium.org/developers/how-tos/api-keys/) says sign-in is restricted because the OAuth token "gives access to various Google services that handle user data (e.g. Chrome sync)", and many APIs "are specific to Google and not intended for use in derived products". Source: Chromium still ships a `--sync-url` switch ([command_line_switches.h](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/components/sync/base/command_line_switches.h), line 28) and Brave has a `kCustomSyncServiceUrl` pref ([brave_sync_prefs.cc](https://github.com/brave/brave-core/blob/40baf8d82851b7e05af89204e5e1f9d3995be745/components/brave_sync/brave_sync_prefs.cc)). | [official]; [source] for the switch and pref |
| | **Implication [inferred]:** passwords, bookmarks, history and open tabs cannot sync through Google. Reusing Chromium's sync engine would mean running our own sync server that speaks Google's sync protocol (heavy), or syncing through Notolibra's own vault sync and a bridge layer (more work in our layer but under our control). Brave's pattern points to the first route; I did not verify Brave runs a protocol-compatible server. | [inferred] |
| **Google API keys** | The keys page says some APIs "have no or very limited quota", keys "cannot be shared with parties outside the legal entity that accepted the API ToS", and keys for personal use "must not be shared with other users". Test accounts can be allow-listed in a Google group. `google_apis/google_api_keys.h` shows keys are injected via GN args or env vars ([header](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/google_apis/google_api_keys.h)). | [official]; [source] |
| | **Implication [inferred]:** we cannot embed one key in a distributed binary that all users share for restricted APIs. Anything keyed (Safe Browsing, Autofill server, geolocation, translate) either needs our own keys under the ToS with quota limits, or must be disabled. | [inferred] |
| **Widevine CDM** | Widevine's overview: "A license agreement is required for the use of Widevine products or services"; "does not assess any fee"; the list of supported clients includes Chromium Browser and CEF/Electron ([overview](https://developers.google.com/widevine/drm/overview)). Brave's own README ([browser/widevine/README.md](https://github.com/brave/brave-core/blob/40baf8d82851b7e05af89204e5e1f9d3995be745/browser/widevine/README.md)) says: "Brave's licensing agreement for Widevine forbids distribution of Widevine's binaries"; Brave needs `.sig` files for HD content and works around the restriction by having its component-update server redirect Widevine requests to Google's. Chromium source delivers the CDM as a component ([widevine_cdm_component_installer.cc](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/chrome/browser/component_updater/widevine_cdm_component_installer.cc)) and ungoogled has users copy it from Chrome. I have not confirmed the licence terms or how long approval takes. | [official]; [source] |
| **Safe Browsing** | Google: "The Safe Browsing API is for non-commercial use only (meaning 'not for sale or revenue generating purposes')... If you need a solution for commercial purposes, please refer to Web Risk"; attribution to Google is required when showing warnings; default quota with requests for more ([usage limits](https://developers.google.com/safe-browsing/v4/usage-limits)). Chromium's built-in client needs an API key (`google_api_key`). | [official] |
| | **Implication [inferred]:** a free, shared key for a commercial product is not permitted. The options are Web Risk (paid; I did not verify pricing or whether it supports Chromium's local-database update model), our own blocklist, or shipping without it, with a clearly stated reduced protection. | [inferred] |
| **Chrome Web Store** | Terms section 4.4.2: you may not access the Web Store "by any means other than through the interface that is provided by Google" unless a separate agreement allows it ([terms](https://developer.chrome.com/docs/webstore/terms), as summarised by a fetch tool). Chromium source hard-codes the store and update hosts: `https://chrome.google.com/webstore`, `https://chromewebstore.google.com/`, `https://clients2.google.com/service/update2/crx`, `https://chromewebstore.googleapis.com/` ([extension_urls.cc](https://chromium.googlesource.com/chromium/src/+/58454d73e25bfac1610e92556a37a1c0fc1fa89e/extensions/common/extension_urls.cc)). I found no page that grants or forbids third-party browsers. I did not verify how Brave handles Web Store installs. | [official]; [source] for URLs |
| | **Implication [inferred]:** the safest reading is to let users browse the real Web Store website in a tab and install through Chromium's normal `webstorePrivate` flow, with only the install prompt drawn by gpui. Running our own mirror, scraping, or re-hosting the CRX update endpoint would be outside "the interface provided by Google". This still needs a legal check before release. | [inferred] |
| **Other** | Proprietary codecs (H.264/AAC) via `ffmpeg_branding="Chrome"` carry patent-pool licensing questions that Chromium's licence does not resolve. | [inferred] |

**Autofill/Password import.** The importer in the pinned tree supports Firefox, Safari, Edge/IE on Windows and bookmarks HTML (`chrome/utility/importer/`: `firefox_importer`, `safari_importer.mm`, `edge_importer_win`, `ie_importer_win`, `bookmarks_file_importer`); it has no Chrome-profile importer in that directory, so Chrome-to-Notolibra import is ours to write. [source]

---

## 6. ArcCore surfaces mapped to Chromium seams

ArcCore's surfaces come from our Dia teardown ([`teardowns/dia/native-shell.md`](../teardowns/dia/native-shell.md)) (205 headers; `ArcWebContentsUIDelegate` with about 60 callbacks). The mapping below is mine.

| ArcCore surface | Chromium seam (section 2) | Difficulty |
| --- | --- | --- |
| App/profile lifecycle (`initialize`, `run`, `tryToTerminate`, browser contexts) | `ChromeMainDelegate`/startup entry, `BrowserCrApplication`, profile manager | **High:** run-loop and process model |
| `ArcBrowser` per window (types normal, popup, app popup, PiP) | `BrowserWindow` impl + `BrowserWindowInterface`; our `CreateBrowserWindow` branch | **High:** ~90 methods, mostly stubs |
| `ArcWebContents`: tab create, discard, freeze, zoom, find, capture, print | `TabStripModel`/`TabInterface`, `WebContents`, existing tab helpers | Medium |
| Pane host view (`createPaneHostView`, `attachToPaneHostView`) | `WebContentsViewMac::GetNativeView()` + `addSubview`; Aura child window elsewhere | **Medium macOS, High Windows/Linux** |
| Navigation delegate and dispositions | `WebContentsDelegate` (132 virtuals), `PageNavigator::OpenURL` | Low |
| UI delegate: JS dialogs | `content::JavaScriptDialogManager` | Low |
| UI delegate: permission prompts | `CreatePermissionPrompt` + `PermissionPrompt::Delegate` | Low-medium |
| UI delegate: context menus | `WebContentsViewDelegate::ShowContextMenu` + `ToolkitDelegate` | Medium |
| UI delegate: fullscreen, pointer lock | `ExclusiveAccessContext` from `BrowserWindow` | Medium |
| UI delegate: save password/address/card prompts | `PasswordsModelDelegate` + `AutofillBubbleHandler` | **Medium-high:** many types |
| UI delegate: HTTP auth, hung renderer, external protocol, translate, infobars | `LoginHandler::Create` + per-dialog factories + `InfoBarManager` | Medium (long tail) |
| UI delegate: extension install consent | `ExtensionInstallPrompt::GetDefaultShowDialogCallback` | Low |
| Extensions: toolbar actions, popups, commands, pinning | `ExtensionsContainer`, `ExtensionActionDelegate`, `ExtensionsToolbarViewModel`/`ExtensionsMenuViewModel` | Medium |
| Web Store install (also unattended/unpacked) | `webstorePrivate` + `ExtensionInstallPrompt`; `ExtensionService` for unattended | Medium |
| Downloads | `DownloadBubbleUIController` (from `BrowserWindow`) + `DownloadCoreService` | Medium |
| Preferences, history, bookmarks, cookies, autocomplete | Profile services (`PrefService`, `HistoryService`, `BookmarkModel`) | Low-medium (API shaping) |
| Side panel (extensions, AI chat) | `SidePanelUI`/`SidePanelRegistry` (Views-dependent today) | **High** |
| DevTools (toolbox web contents placement, CDP channel) | `DevToolsWindow`, `DevToolsAgentHost` | Medium |
| Page content extraction and accessibility tree | `ui::AXTree` snapshot, existing renderer mojom | Medium (out of scope for the first cut) |
| Media session, PiP | `MediaSession`, `PictureInPictureWindowManager` (Views window) | Medium-high |
| Networking, block lists | `network::SimpleURLLoader`, `DeclarativeNetRequest` | Low |
| Import | `chrome/browser/importer` (Firefox/Safari/Edge only) | Medium |
| Enterprise policy | `PolicyService` | Low |

---

## Effort and maintenance estimate

All numbers below are **[inferred]** estimates grounded in the sizes found above. They are my judgement, not from any source, and should be recalibrated after a prototype.

### Size of the embedding layer

Anchors:
- Chromium's own alternative `BrowserWindow` (`webui_browser`) is about 4.8k lines of C++ and still leans on Views for several features.
- ArcCore is 205 Objective-C++ headers (a whole-product API, wider than we need).
- The seams in section 2 amount to roughly 90 `BrowserWindow` methods, about 40 delegate/factory interfaces, and a long tail of per-dialog free functions.

Rough split for a first complete version (macOS, Windows, Linux X11):

| Part | Estimate |
| --- | --- |
| `BrowserWindow`, `BrowserWindowInterface` glue and stubs, `EmbedderBrowserWindowFeatures` | 3-4k lines C++ |
| UI-as-data delegates (JS dialogs, permissions, context menu model, install prompt, password and autofill bubbles, HTTP auth, cert, file/colour chooser, external protocol, downloads) | 5-8k |
| Extensions container, toolbar actions, popups, commands, Web Store install glue | 2-3k |
| Lifecycle, event-loop integration, profiles, prefs/history/bookmarks/import APIs | 4-6k |
| Native view hosting (macOS NSView; Windows and Linux Aura-in-foreign-window) | 2-4k, with the Windows/Linux part the biggest unknown |
| Serialization boundary (C ABI or IPC) and Rust binding | 3-5k C++ plus 5-10k Rust |
| Build, patching, packaging, signing, update scripts | 2-3k lines of tooling |

Total: **about 20-35k lines C++ plus 5-10k Rust**, plus 50-150 patch hunks in upstream files (factory swaps, `virtual`/`friend` additions, build files). A Brave-style `chromium_src` layout should keep the patches small. I cannot give one defensible number for the patch count; Brave's 1,300 is for a far larger scope.

### Time to build

For a solo developer already fluent in Chromium internals: **about 3-4 months** to a macOS-only vertical slice (one window host, tabs in a native child view, JS dialogs, permissions, context menu, extension popups, Web Store install, password/autofill popups drawn by gpui). **Another 6-10 months** for Windows and Linux hosting, the long tail of dialogs, side panel, downloads and DevTools, packaging and an updater. Add 2-3 months for first-time Chromium learning. These figures are dominated by Windows/Linux window embedding and by build-and-debug cycles (clean builds take hours; every experiment is slow).

### Per-release maintenance

Facts that drive it:
- Chrome stable is now **every two weeks** (M153 onward), with security fixes in between; Extended Stable stays at eight weeks and is aimed at embedders. [official]
- ungoogled-chromium issued 66 releases in a year, a cadence a downloadable browser must match for security. [source]
- Key interface headers churn at 10-130 commits per year; `BrowserWindow` is hit about every 8 days. [source]

Estimate, assuming we ride Extended Stable and take security patches on the stable branch between milestones:
- **Per milestone rebase (about 6-7 per year on 8-week Extended Stable, 26 on stable):** 3-7 working days for the first few, then 2-4 days once the patch set is tidy. Work: apply patches, fix moved or deleted files, stub new `BrowserWindow` pure-virtuals, re-verify the delegate surfaces, rebuild on three platforms, run the conformance suite.
- **Security point releases (about weekly):** mostly mechanical (re-apply patches, rebuild, ship), a few hours each if CI is automated, or about 1-1.5 days a month in total.
- **Total: roughly 25-40% of a solo developer's time, indefinitely**, for tracking alone; closer to 40-60% if we follow every two-week stable milestone.
- **CI cost:** a build farm of at least one Mac, one Windows and one Linux machine (16+ cores, 64 GB RAM, 500 GB+ disk each, because of the 100 GB checkout, out dirs and caches), or paid cloud runners. Remote execution to speed it up is available for Linux and Windows with our own REAPI backend, and not for macOS.

### How this meets the requirements

| Requirement | Does an own patched Chromium meet it? |
| --- | --- |
| Full Chromium with Chrome extensions | Yes, via `//chrome`'s extension system; popup and toolbar through `ExtensionActionDelegate`/`ExtensionsContainer` |
| Web Store installs | Yes in principle, via `webstorePrivate` and a replaced `GetDefaultShowDialogCallback`; legal check on Web Store terms needed. Not with stock ungoogled-chromium patches |
| Passwords, autofill | Local: yes. Cloud sync of them: no (Google's restriction), so ours |
| Import | Partly: Firefox, Safari, Edge, bookmarks HTML; no Chrome-profile importer in the tree |
| Tabs in our own panes | Plausible on macOS (plain NSView); high-risk on Windows and Linux (Aura-in-foreign-window; Wayland needs sub-surfaces) |
| All Chromium UI drawn by gpui | Mostly yes via delegates and factory swaps; long tail of rarely-seen dialogs can start as auto-decline stubs. Hard-wired Views remains in places (password bubbles, side panel, PiP, `WebContentsModalDialogHost`) |
| Downloaded on demand | Yes, but signing and notarisation, an updater, and a fast security-update pipeline are ours |
| DRM video | Needs a Widevine licence agreement; Brave's licence forbids redistribution of the CDM |
| Safe Browsing | Free tier is non-commercial only; needs Web Risk or omission |

### Recommendation

**[inferred]** Do not start with ungoogled-chromium as the base. If we ever build option D, start from **pristine Chromium plus a Brave-style override layer**, take a handful of ungoogled's privacy patches and its quilt discipline, and put the embedding layer in new files. For a solo developer, the dominant cost is the permanent rebase and release engineering (a quarter to half of working time), not the initial C++. That supports the existing plan in cross-platform-core.md: ship CEF-based option C first behind a narrow API of our own, and move to D only if CEF cannot meet the "no Chromium UI" rule. The prototype that decides it should be small and time-boxed: build `content_shell` plus a stub `BrowserWindow` on macOS, put one tab in a gpui-owned NSView, draw a JS dialog and a permission prompt in gpui, and open an extension popup `WebContents` in a gpui popover. Everything else in this document follows from those four results.

### Open items not verified

- Exact Widevine licence terms and approval time for a small vendor.
- Whether Extended Stable has public source branches usable by embedders.
- Web Risk pricing and fit for Chromium's local-database model.
- Whether Windows/Linux Aura content can be hosted in a foreign top-level without CEF's patches (no source file found).
- Real build durations on our hardware (the docs give none).
- Brave's sync server protocol compatibility (not verified; the custom-URL pref is confirmed).
