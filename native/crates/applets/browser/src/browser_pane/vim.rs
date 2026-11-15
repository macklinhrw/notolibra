//! Web pages in Vim mode (docs/keymaps.md → Web pages in Vim mode;
//! docs/research/keymaps.md §4.3, §5.5): Vimium's keys, decided by focus as
//! in qutebrowser.
//!
//! - **Normal** (nothing in the page takes text): the page's keys go to the
//!   app's Vim layer first (`hjkl`, `d` `u`, `gg` `G`, `f` `F` hints, `H`
//!   `L`, `yy`, `gi`, `/`, `o` `t`, `x` `X`, `r`, `i`, the leader, ⌃W …);
//!   what it doesn't bind goes on to the page, as in Vimium.
//! - **Insert**: a field, editable content or a password field has focus
//!   (`PageState::editable`, from Chromium's text input state, so no page
//!   script is needed). Every key is the page's; Esc blurs the field.
//! - **Passthrough** (`i`, or a site on Settings → Web pages → Pages that
//!   keep their keys): every key is the page's until Esc.
//! - **Hints** (`f`, `F`, `yf`): labels over the links and controls of the
//!   page and every frame in it, drawn by the app on the floating material;
//!   typing a label follows it with a real click (or opens a link in a new
//!   tab, or copies it), Esc cancels.
//! - Also Vimium's `ym` (the page as a Markdown link), `P` (the copied
//!   address in a new tab), `]]` `[[` (the next and previous page: a
//!   `rel=next` link, else a link reading "next", "›", "older" …) and `gu`
//!   (up one level of the address).
//! - **Escape** is the app's only when it has something pending (hints, a
//!   sequence, find, insert, passthrough); otherwise it goes to the page,
//!   so a fullscreen video still leaves with Esc. ⇧Esc always sends Esc to
//!   the page.
//!
//! Regular mode never comes here: `vim_mode`'s interceptor returns at once.

use super::{BrowserPane, BrowserPaneEvent};
use crate::browser_engine::{MouseInput, MouseKind, OpenedTab};
use crate::vim_mode::EditorKey;
use gpui_kit::*;

actions!(
    browser_pane,
    [
        MediaPlayPause,
        MediaMute,
        SeekBack,
        SeekForward,
        ScrollDown,
        ScrollUp,
        ScrollLeft,
        ScrollRight,
        HalfPageDown,
        HalfPageUp,
        ScrollToTop,
        ScrollToBottom,
        LinkHints,
        LinkHintsNewTab,
        CopyUrl,
        FocusFirstInput,
        Passthrough,
        OpenCopiedUrl,
        CopyLinkHint,
        CopyMarkdownLink,
        OpenCopiedUrlInNewTab,
        NextPageLink,
        PreviousPageLink,
        UpUrl
    ]
);

/// What following a hint does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HintAction {
    /// `f`: a real click.
    Follow,
    /// `F`: the link in a new tab.
    NewTab,
    /// `yf`: the link's address to the clipboard.
    CopyLink,
}

/// What keys do in the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageMode {
    Normal,
    Insert,
    Passthrough,
    Hints,
}

impl PageMode {
    /// The pane header's badge.
    pub fn badge(self) -> (&'static str, ::ui::Tone) {
        match self {
            PageMode::Normal => ("NORMAL", ::ui::Tone::Neutral),
            PageMode::Insert => ("INSERT", ::ui::Tone::Accent),
            PageMode::Passthrough => ("PASSTHROUGH", ::ui::Tone::Warning),
            PageMode::Hints => ("HINTS", ::ui::Tone::Warning),
        }
    }
}

/// The pane's Vim state.
#[derive(Default)]
pub struct VimPage {
    /// Every key is the page's until Esc (`i`, or the site's on the list).
    passthrough: bool,
    /// The site the passthrough list was last checked for: an Esc there
    /// holds until the address leaves the site.
    site: Option<String>,
    /// Esc left a field: normal, until the engine reports the blur (or a
    /// press, `gi` or a hint focuses one again).
    left_field: bool,
    hints: Option<Hints>,
    /// The mode last shown (the header's badge follows it).
    shown: Option<PageMode>,
}

struct Hints {
    action: HintAction,
    items: Vec<Hint>,
    typed: String,
}

#[derive(Clone, Debug)]
struct Hint {
    label: String,
    /// The element's visible top-left and the point a click goes to, in
    /// CSS pixels from the page's top-left (a frame's hints moved by the
    /// frame's place in the page).
    x: f32,
    y: f32,
    click: (f32, f32),
    href: Option<String>,
}

pub use crate::hints::{HINT_CHARS, hint_labels};
/// At most this many hints, the nearest the top first.
const MAX_HINTS: usize = 300;
/// `j` and `k`: Vimium's `scrollStepSize`.
const LINE: f32 = 60.;

/// Whether `url` is on the passthrough list: an entry is a host (its
/// subdomains too) or an address prefix without the scheme
/// (`mail.google.com/mail`), as Vimium's excluded URLs.
pub fn passes_through(url: &str, sites: &[String]) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default().split(':').next().unwrap_or_default().to_ascii_lowercase();
    sites.iter().any(|site| {
        let site = site.trim().trim_start_matches("*.").trim_end_matches('/').to_ascii_lowercase();
        let site = site.split_once("://").map_or(site.as_str(), |(_, s)| s).to_owned();
        !site.is_empty()
            && if site.contains('/') {
                rest.to_ascii_lowercase().starts_with(&site)
            } else {
                host == site || host.ends_with(&format!(".{site}"))
            }
    })
}

/// The scroller a key moves (the focused element's nearest scrolling
/// ancestor, else the page, else what is under the middle of the view, as
/// Vimium finds it) and the move: `kind` is `x` or `y` (by `amount` CSS
/// pixels), `page` (by `amount` of its height), `top` or `bottom`. Steps
/// move smoothly, as every scroll key does (`app_core::key_scroll`); `top`
/// and `bottom` jump.
fn scroll_script(kind: &str, amount: f32) -> String {
    format!(
        r#"(() => {{
  const kind = {kind:?}, amount = {amount};
  const horizontal = kind === 'x';
  const root = document.scrollingElement || document.documentElement;
  const scrolls = el => {{
    if (!el) return false;
    if (el === root) return horizontal ? root.scrollWidth > innerWidth : root.scrollHeight > innerHeight;
    const s = getComputedStyle(el);
    return /(auto|scroll|overlay)/.test(horizontal ? s.overflowX : s.overflowY) && (horizontal ? el.scrollWidth > el.clientWidth + 1 : el.scrollHeight > el.clientHeight + 1);
  }};
  const up = start => {{ for (let e = start; e; e = e.parentElement) if (scrolls(e)) return e; return null; }};
  const focused = document.activeElement && document.activeElement !== document.body ? document.activeElement : null;
  const target = up(focused) || (scrolls(root) ? root : up(document.elementFromPoint(innerWidth / 2, innerHeight / 2))) || root;
  const height = target === root ? innerHeight : target.clientHeight;
  const dx = horizontal ? amount : 0, dy = kind === 'page' ? amount * height : kind === 'y' ? amount : 0;
  if (kind === 'top' || kind === 'bottom') {{
    {stop}
    target.scrollTo({{ top: kind === 'top' ? 0 : target.scrollHeight, behavior: 'instant' }});
  }} else if ({smooth}) {{
    {smooth_by}
  }} else target.scrollBy({{ left: dx, top: dy, behavior: 'instant' }});
}})()"#,
        smooth = !app_core::motion::reduce_motion(),
        stop = app_core::key_scroll::web_script("target", "0", "0"),
        smooth_by = app_core::key_scroll::web_script("target", "dx", "dy"),
    )
}

/// A frame's links and controls in view, top first: their visible
/// top-left, a point on them nothing covers, and a link's address; and
/// the frames in it (address, content box), so the app can place each
/// frame's own hints in the page. Run in every frame.
const HINTS_SCRIPT: &str = r#"(() => {
  const selector = 'a[href], button, input:not([type=hidden]), select, textarea, summary, label[for], [role=button], [role=link], [role=checkbox], [role=radio], [role=tab], [role=menuitem], [role=option], [role=switch], [onclick], [contenteditable=""], [contenteditable=true], [tabindex]:not([tabindex="-1"])';
  const vw = innerWidth, vh = innerHeight, out = [], frames = [];
  const inView = r => r.width >= 3 && r.height >= 3 && r.bottom > 0 && r.right > 0 && r.top < vh && r.left < vw;
  for (const el of document.querySelectorAll(selector)) {
    if (el.disabled) continue;
    let r = null;
    for (const rect of el.getClientRects()) {
      if (inView(rect)) { r = rect; break; }
    }
    if (!r) continue;
    const style = getComputedStyle(el);
    if (style.visibility !== 'visible' || Number(style.opacity) === 0) continue;
    const left = Math.max(r.left, 0), top = Math.max(r.top, 0), right = Math.min(r.right, vw), bottom = Math.min(r.bottom, vh);
    const cx = (left + right) / 2, cy = (top + bottom) / 2;
    const hit = document.elementFromPoint(cx, cy);
    if (hit && hit !== el && !el.contains(hit) && !hit.contains(el)) continue;
    out.push({ x: left, y: top, cx, cy, href: el.tagName === 'A' && el.href ? el.href : null });
    if (out.length >= 300) break;
  }
  for (const f of document.querySelectorAll('iframe, frame')) {
    const r = f.getBoundingClientRect();
    if (!inView(r)) continue;
    const s = getComputedStyle(f);
    if (s.visibility !== 'visible') continue;
    frames.push({ url: f.src || '', srcdoc: f.hasAttribute('srcdoc'), x: r.left + f.clientLeft + (parseFloat(s.paddingLeft) || 0), y: r.top + f.clientTop + (parseFloat(s.paddingTop) || 0), w: f.clientWidth, h: f.clientHeight });
  }
  out.sort((a, b) => a.y - b.y || a.x - b.x);
  return { hints: out, frames };
})()"#;

/// Vimium's `nextPatterns` and `previousPatterns`.
const NEXT_WORDS: &str = "next,more,newer,>,›,→,»,≫,>>";
const PREVIOUS_WORDS: &str = "prev,previous,back,older,<,‹,←,«,≪,<<";

/// Vimium's `goNext` and `goPrevious`: a `rel=next` (or `prev`) link, else
/// the last link or button in view whose text is one of `words` (or begins
/// with one, as a word); clicks it and says what it was, or null.
fn page_link_script(rel: &str, words: &str) -> String {
    format!(
        r#"(() => {{
  const rel = {rel:?}, words = {words:?}.split(',');
  const relLink = document.querySelector(`link[rel~="${{rel}}"][href], a[rel~="${{rel}}"][href]`) || (rel === 'prev' ? document.querySelector('link[rel~="previous"][href], a[rel~="previous"][href]') : null);
  if (relLink) {{ if (relLink.tagName === 'LINK') location.href = relLink.href; else relLink.click(); return relLink.href; }}
  const candidates = [...document.querySelectorAll('a[href], button, [role=link], [role=button], input[type=submit], input[type=button]')].filter(el => {{
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility === 'visible';
  }});
  const text = el => (el.innerText || el.value || el.getAttribute('aria-label') || el.title || '').trim().toLowerCase();
  for (const word of words) {{
    const exact = new RegExp('^\\W*' + word.replace(/[.*+?^${{}}()|[\]\\]/g, '\\$&') + '\\W*$', 'i');
    const begins = /\w/.test(word) ? new RegExp('^' + word + '\\b', 'i') : exact;
    const found = candidates.filter(el => exact.test(text(el))).concat(candidates.filter(el => begins.test(text(el))));
    if (found.length) {{ const el = found[found.length - 1]; el.click(); return el.href || text(el); }}
  }}
  return null;
}})()"#
    )
}

/// Vimium's `goUp`: the address without its fragment and query, else
/// without its last path segment; None at the site's root.
pub fn up_url(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    if let Some(at) = path.find(['?', '#']) {
        return Some(format!("{scheme}://{host}/{}", &path[..at]));
    }
    let path = path.trim_end_matches('/');
    if path.is_empty() {
        return None;
    }
    let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
    Some(if parent.is_empty() { format!("{scheme}://{host}/") } else { format!("{scheme}://{host}/{parent}/") })
}

/// `[title](url)`, for a note: brackets in the title escaped, and an
/// address with spaces or parentheses in angle brackets.
pub fn markdown_link(title: &str, url: &str) -> String {
    let title = if title.trim().is_empty() { url } else { title.trim() };
    let title = title.replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]");
    let url = if url.contains([' ', '(', ')']) { format!("<{url}>") } else { url.to_owned() };
    format!("[{title}]({url})")
}

/// A frame's hints and the frames in it, from [`HINTS_SCRIPT`].
struct FrameHints {
    hints: Vec<serde_json::Value>,
    frames: Vec<serde_json::Value>,
}

/// Every frame's hints placed in the page: each frame's offset is found
/// from the frame that holds it (matched by address), its hints moved by
/// it and kept where the frame shows; frames that can't be placed are
/// left out. `frames[0]` is the main frame.
fn place_hints(frames: &[(crate::browser_engine::FrameInfo, Option<FrameHints>)]) -> Vec<(f32, f32, (f32, f32), Option<String>)> {
    // Offset and clip (left, top, right, bottom) per frame index.
    let mut placed: Vec<Option<(f32, f32, [f32; 4])>> = vec![None; frames.len()];
    if let Some(main) = frames.iter().position(|(f, _)| f.main) {
        placed[main] = Some((0., 0., [f32::MIN, f32::MIN, f32::MAX, f32::MAX]));
    }
    let number = |v: &serde_json::Value, k: &str| v[k].as_f64().unwrap_or(0.) as f32;
    // The holders' frame entries already given a frame: (holder, entry).
    let mut used: Vec<(usize, usize)> = Vec::new();
    let place = |placed: &mut Vec<Option<(f32, f32, [f32; 4])>>, parent: usize, inner: &serde_json::Value, child: usize| {
        let Some((px_, py_, clip)) = placed[parent] else { return };
        let (x, y) = (px_ + number(inner, "x"), py_ + number(inner, "y"));
        let rect = [x, y, x + number(inner, "w"), y + number(inner, "h")];
        placed[child] = Some((x, y, [rect[0].max(clip[0]), rect[1].max(clip[1]), rect[2].min(clip[2]), rect[3].min(clip[3])]));
    };
    loop {
        let mut progress = false;
        for parent in 0..frames.len() {
            let (Some(_), Some(found)) = (placed[parent], frames[parent].1.as_ref()) else { continue };
            for (entry, inner) in found.frames.iter().enumerate() {
                if used.contains(&(parent, entry)) {
                    continue;
                }
                let url = inner["url"].as_str().unwrap_or_default();
                let srcdoc = inner["srcdoc"].as_bool().unwrap_or(false);
                let child = (0..frames.len()).find(|&i| {
                    placed[i].is_none()
                        && !frames[i].0.main
                        && ((!url.is_empty() && frames[i].0.url == url) || (srcdoc && frames[i].0.url == "about:srcdoc"))
                });
                let Some(child) = child else { continue };
                place(&mut placed, parent, inner, child);
                used.push((parent, entry));
                progress = true;
            }
        }
        if progress {
            continue;
        }
        // A frame whose page moved on from its `src` (a link followed in
        // it): placed when it is the one frame left for the one place left.
        let open: Vec<(usize, usize)> = (0..frames.len())
            .filter(|&p| placed[p].is_some())
            .flat_map(|p| (0..frames[p].1.as_ref().map_or(0, |f| f.frames.len())).map(move |e| (p, e)))
            .filter(|key| !used.contains(key))
            .collect();
        let left: Vec<usize> = (0..frames.len()).filter(|&i| placed[i].is_none() && !frames[i].0.main && frames[i].1.is_some()).collect();
        match (open.as_slice(), left.as_slice()) {
            ([(parent, entry)], [child]) => {
                let inner = frames[*parent].1.as_ref().map(|f| f.frames[*entry].clone()).unwrap_or_default();
                place(&mut placed, *parent, &inner, *child);
                used.push((*parent, *entry));
            }
            _ => break,
        }
    }
    let mut out = Vec::new();
    for (index, (_, found)) in frames.iter().enumerate() {
        let (Some((ox, oy, clip)), Some(found)) = (placed[index], found) else { continue };
        for v in &found.hints {
            let click = (ox + number(v, "cx"), oy + number(v, "cy"));
            if click.0 < clip[0] || click.0 > clip[2] || click.1 < clip[1] || click.1 > clip[3] {
                continue;
            }
            out.push((
                (ox + number(v, "x")).max(clip[0]),
                (oy + number(v, "y")).max(clip[1]),
                click,
                v["href"].as_str().map(str::to_owned),
            ));
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
    out.truncate(MAX_HINTS);
    out
}

/// Focuses the page's first visible text field (Vimium's `gi`).
const FOCUS_INPUT_SCRIPT: &str = r#"(() => {
  const selector = 'input:not([type]), input[type=text], input[type=search], input[type=email], input[type=url], input[type=password], input[type=number], input[type=tel], textarea, [contenteditable=""], [contenteditable=true]';
  for (const el of document.querySelectorAll(selector)) {
    if (el.disabled || el.readOnly) continue;
    const r = el.getBoundingClientRect();
    if (r.width > 0 && r.height > 0 && getComputedStyle(el).visibility === 'visible') {
      el.focus();
      if (el.select) el.select();
      return true;
    }
  }
  return false;
})()"#;

/// Takes focus off a field in a frame (Esc in insert mode).
const BLUR_SCRIPT: &str = "document.activeElement && document.activeElement.blur && document.activeElement.blur()";

/// The passthrough list (Settings → Web pages), read once and kept in step
/// with Save: a key never waits on the store.
static SITES: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

/// The sites that keep their own keys in Vim mode.
pub fn passthrough_sites() -> Vec<String> {
    let mut sites = SITES.lock().unwrap();
    sites.get_or_insert_with(|| split_sites(&crate::browsing::settings::vim_passthrough_text())).clone()
}

/// The list as typed: entries separated by spaces, commas or lines.
pub fn split_sites(text: &str) -> Vec<String> {
    text.split([' ', ',', '\n', '\t']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// The list changed (Settings' Save).
pub fn sites_changed(text: &str) {
    *SITES.lock().unwrap() = Some(split_sites(text));
}

impl BrowserPane {
    /// What keys do in the page now.
    pub fn page_mode(&self) -> PageMode {
        if self.vim.hints.is_some() {
            PageMode::Hints
        } else if self.vim.passthrough {
            PageMode::Passthrough
        } else if self.page.lock().unwrap().editable && !self.vim.left_field {
            PageMode::Insert
        } else {
            PageMode::Normal
        }
    }

    /// Whether the page takes typed keys (insert or passthrough): the pane
    /// adds `VimText` to its key context then.
    pub(super) fn vim_takes_text(&self) -> bool {
        matches!(self.page_mode(), PageMode::Insert | PageMode::Passthrough)
    }

    /// Registers the page with `vim_mode`'s interceptor: in Vim mode, its
    /// keys come to [`Self::vim_key`] first.
    pub(super) fn register_vim(&self, cx: &mut Context<Self>) {
        let pane = cx.entity().downgrade();
        crate::vim_mode::register_own_pane_keys(&self.page_focus, move |keystroke, window, cx| {
            pane.update(cx, |pane, cx| pane.vim_key(keystroke, window, cx)).unwrap_or(EditorKey::Own)
        });
    }

    /// A key while the page has focus, in Vim mode.
    fn vim_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> EditorKey {
        let m = &keystroke.modifiers;
        let escape = keystroke.key == "escape" && !m.platform && !m.control && !m.alt;
        if escape && m.shift {
            self.send_escape();
            return EditorKey::Taken;
        }
        if self.vim.hints.is_some() {
            self.hint_key(keystroke, window, cx);
            return EditorKey::Taken;
        }
        match self.page_mode() {
            PageMode::Passthrough | PageMode::Insert if escape => {
                if self.vim.passthrough {
                    self.vim.passthrough = false;
                } else {
                    self.leave_field();
                }
                self.vim_changed(cx);
                EditorKey::Taken
            }
            // A page field, as an editor's insert mode: ⌃H ⌃J ⌃K ⌃L are the
            // pane keys (passthrough keeps every key the page's).
            PageMode::Insert if let Some(key) = crate::vim_mode::pane_key(keystroke) => EditorKey::App(vec![key]),
            PageMode::Passthrough | PageMode::Insert | PageMode::Hints => EditorKey::Own,
            PageMode::Normal if escape => {
                if self.find.is_some() {
                    self.close_find(window, cx);
                    EditorKey::Taken
                } else {
                    // Nothing pending: the page's (fullscreen video, its own dialogs).
                    EditorKey::Own
                }
            }
            PageMode::Normal if m.platform => EditorKey::Own,
            PageMode::Normal => match crate::vim_mode::key_of(keystroke) {
                Some(key) => EditorKey::App(vec![key]),
                None => EditorKey::Own,
            },
        }
    }

    /// The badge follows the mode; the key context with the next frame.
    pub(super) fn vim_changed(&mut self, cx: &mut Context<Self>) {
        let mode = self.page_mode();
        if self.vim.shown != Some(mode) {
            self.vim.shown = Some(mode);
            cx.emit(BrowserPaneEvent::VimMode);
        }
        cx.notify();
    }

    /// From the pane's poll: a blurred field ends the Esc, and a new site
    /// on the passthrough list starts in passthrough.
    pub(super) fn vim_poll(&mut self, cx: &mut Context<Self>) {
        let (editable, url) = {
            let state = self.page.lock().unwrap();
            (state.editable, state.url.clone())
        };
        if !editable {
            self.vim.left_field = false;
        }
        let rest = url.split_once("://").map_or(url.as_str(), |(_, r)| r);
        let site = rest.split(['/', '?', '#']).next().unwrap_or_default().to_owned();
        if !site.is_empty() && self.vim.site.as_deref() != Some(site.as_str()) {
            self.vim.site = Some(site);
            self.vim.passthrough = passes_through(&url, &passthrough_sites());
        }
        if crate::vim_mode::enabled(cx) && self.vim.shown != Some(self.page_mode()) {
            self.vim_changed(cx);
        }
    }

    /// A press on the page: whatever it focuses decides the mode again.
    pub(super) fn vim_pressed(&mut self, cx: &mut Context<Self>) {
        self.vim.left_field = false;
        self.cancel_hints(cx);
    }

    /// Focus left the page while hints were up: they go (the badge follows
    /// with the pane's poll).
    pub(super) fn drop_unfocused_hints(&mut self, window: &Window) {
        if self.vim.hints.is_some() && !self.page_focus.is_focused(window) {
            self.vim.hints = None;
        }
    }

    /// Takes the hints off the page (a press, or focus leaving the page).
    pub(super) fn cancel_hints(&mut self, cx: &mut Context<Self>) {
        if self.vim.hints.take().is_some() {
            self.vim_changed(cx);
        }
    }

    /// Esc in a field: blur it in every frame, and be in normal mode now
    /// rather than when the engine reports it.
    fn leave_field(&mut self) {
        self.vim.left_field = true;
        if let Some(page) = self.page() {
            for frame in page.frames() {
                page.run_script_in_frame(&frame.id, BLUR_SCRIPT);
            }
        }
    }

    /// ⇧Esc: Escape to the page, whatever the mode.
    fn send_escape(&self) {
        if let Ok(escape) = Keystroke::parse("escape") {
            self.press_keystroke(&escape);
        }
    }

    fn scroll_page(&self, kind: &str, amount: f32) {
        if let Some(page) = self.page() {
            page.run_script(&scroll_script(kind, amount));
        }
    }

    // ---- media ----
    //
    // Space is the leader on every page (Macklin, November 3, 2026: the
    // leader mustn't change with the tab), so a page's media have keys of
    // their own: `m` play and pause, `M` mute, `<` `>` seek 10 s, `(` `)`
    // the pane's volume (the workspace's keys, docs/audio.md). Play, pause
    // and mute go through the audio model (`crate::audio`), so the Audio
    // panel shows the page muted or paused and can undo it from anywhere.

    fn media_play_pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let playing = {
            let state = self.page.lock().unwrap();
            let audible = state.page.as_ref().filter(|h| h.is_valid()).and_then(|h| h.audible());
            state.audio.playing() || (audible == Some(true) && !state.audio.paused)
        };
        let (control, said) = if playing { (crate::audio::Control::Pause, "Paused") } else { (crate::audio::Control::Play, "Playing") };
        crate::browser_engine::control_audio(&self.page, control);
        crate::vim_layer::say(said, window, cx);
        cx.notify();
    }

    /// `M` (and ⌃M, Firefox's Mute Tab): the pane's mute (`crate::audio`),
    /// saved with the pane; the Audio panel shows it at once.
    fn media_mute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity_id();
        crate::audio::volume_key(crate::audio::Target::View(view), crate::audio::Key::Mute, window, cx);
        cx.notify();
    }

    fn media_seek(&mut self, seconds: f64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.page() {
            let script = format!("window.__notolibraAudio && window.__notolibraAudio.seek({seconds})");
            for frame in page.frames() {
                page.run_script_in_frame(&frame.id, &script);
            }
        }
        crate::vim_layer::say(if seconds < 0. { "Back 10 s" } else { "Forward 10 s" }, window, cx);
    }

    /// Playback speed (`audio::FasterPlayback` and the rest: ⌃. ⌃, ⌃/,
    /// media mode's h l =): `step` 1 faster, -1 slower, 0 normal. The main
    /// frame's player first, else the first frame that has one, so an
    /// ad's frame is left alone when the page itself plays.
    pub(super) fn media_speed(&mut self, step: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.page() else { return };
        // The engine lists the main frame first.
        let frames = page.frames();
        let script = SPEED_SCRIPT.replace("__STEP__", &step.to_string());
        let timeout = std::time::Duration::from_secs(2);
        let tasks: Vec<_> = frames.iter().map(|frame| (frame.main, frame.id.clone())).collect();
        cx.spawn_in(window, async move |this, cx| {
            for (main, id) in tasks {
                let Ok(task) = this.update(cx, |this, cx| this.evaluate_in_frame((!main).then_some(id.as_str()), &script, timeout, cx))
                else {
                    return;
                };
                let rate = task.await.ok().and_then(|json| serde_json::from_str::<Option<f64>>(&json).ok()).flatten();
                if let Some(rate) = rate {
                    let _ = this.update_in(cx, |_, window, cx| crate::vim_layer::say(&crate::audio::speed_said(rate), window, cx));
                    return;
                }
            }
            let _ = this.update_in(cx, |_, window, cx| crate::vim_layer::say("No video or audio on this page", window, cx));
        })
        .detach();
    }

    // ---- hints ----

    fn start_hints(&mut self, action: HintAction, window: &mut Window, cx: &mut Context<Self>) {
        // `f` can come from anywhere in the pane (its header, a pane focus
        // after ⌃W); the hint letters only reach `vim_key` while the page
        // has focus.
        window.focus(&self.page_focus, cx);
        // Every frame's, cross-origin ones too (each in its own isolated
        // world), placed in the page by the frames that hold them.
        let frames = self.page().map(|page| page.frames()).unwrap_or_default();
        let timeout = std::time::Duration::from_secs(2);
        let tasks: Vec<_> = frames
            .iter()
            .map(|frame| self.evaluate_in_frame((!frame.main).then_some(frame.id.as_str()), HINTS_SCRIPT, timeout, cx))
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let answers = futures::future::join_all(tasks).await;
            let found: Vec<_> = frames
                .into_iter()
                .zip(answers)
                .map(|(frame, answer)| {
                    let value: Option<serde_json::Value> = answer.ok().and_then(|json| serde_json::from_str(&json).ok());
                    let hints = value.map(|v| FrameHints {
                        hints: v["hints"].as_array().cloned().unwrap_or_default(),
                        frames: v["frames"].as_array().cloned().unwrap_or_default(),
                    });
                    (frame, hints)
                })
                .collect();
            let mut placed = place_hints(&found);
            if action == HintAction::CopyLink {
                placed.retain(|(.., href)| href.is_some());
            }
            let _ = this.update(cx, |this, cx| {
                let labels = hint_labels(placed.len());
                let items: Vec<Hint> =
                    placed.into_iter().zip(labels).map(|((x, y, click, href), label)| Hint { label, x, y, click, href }).collect();
                if items.is_empty() {
                    cx.emit(BrowserPaneEvent::Status(
                        if action == HintAction::CopyLink { "No links to copy here" } else { "No links to hint here" }.into(),
                    ));
                    return;
                }
                log::info!("browser vim: {} hints in {} frames", items.len(), found.iter().filter(|(_, h)| h.is_some()).count());
                this.vim.hints = Some(Hints { action, items, typed: String::new() });
                this.vim_changed(cx);
            });
        })
        .detach();
    }

    fn hint_key(&mut self, keystroke: &Keystroke, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(hints) = self.vim.hints.as_mut() else { return };
        let key = crate::vim_mode::key_of(keystroke);
        match key.as_ref().map(|k| (k.code, k.ctrl || k.cmd || k.alt)) {
            Some((editor_core::vim::KeyCode::Backspace, false)) => {
                hints.typed.pop();
            }
            Some((editor_core::vim::KeyCode::Char(c), false)) if HINT_CHARS.contains(c.to_ascii_lowercase()) => {
                hints.typed.push(c.to_ascii_lowercase());
                let matching: Vec<&Hint> = hints.items.iter().filter(|h| h.label.starts_with(&hints.typed)).collect();
                match matching.as_slice() {
                    [] => self.vim.hints = None,
                    [hint] if hint.label == hints.typed => {
                        let (hint, action) = ((*hint).clone(), hints.action);
                        self.vim.hints = None;
                        self.follow_hint(&hint, action, cx);
                    }
                    _ => {}
                }
            }
            // Esc and every other key cancel.
            _ => self.vim.hints = None,
        }
        self.vim_changed(cx);
    }

    /// Follows a hint: a real click on it (so a field it focuses is
    /// insert), or with `F` its link in a new tab, or with `yf` its link
    /// copied.
    fn follow_hint(&mut self, hint: &Hint, action: HintAction, cx: &mut Context<Self>) {
        log::info!("browser vim: {action:?} {}", hint.label);
        match (action, &hint.href) {
            (HintAction::CopyLink, Some(url)) => {
                crate::app_clipboard::write_text(url.clone(), cx);
                cx.emit(BrowserPaneEvent::Status(format!("Copied {url}").into()));
                return;
            }
            (HintAction::CopyLink, None) => return,
            (HintAction::NewTab, Some(url)) => {
                cx.emit(BrowserPaneEvent::OpenTab(OpenedTab { url: url.clone(), tab: None, background: false }));
                return;
            }
            _ => {}
        }
        let Some(page) = self.page() else { return };
        let zoom = page.zoom() as f32;
        let (x, y) = (hint.click.0 * zoom, hint.click.1 * zoom);
        let mouse =
            |kind| MouseInput { kind, x, y, button: MouseButton::Left, pressed: None, click_count: 1, modifiers: Modifiers::default() };
        self.vim.left_field = false;
        page.send_mouse(&mouse(MouseKind::Move));
        page.send_mouse(&mouse(MouseKind::Down));
        page.send_mouse(&mouse(MouseKind::Up));
        // The page's pointer goes back to the real one, so the hinted
        // element keeps no hover (Macklin, November 4, 2026): to where the
        // pointer is over the page, or out of the page.
        let (inside, at) = {
            let state = self.page.lock().unwrap();
            (state.pointer_inside, state.pointer_at)
        };
        match at.filter(|_| inside) {
            Some((px_, py_)) => page.send_mouse(&MouseInput {
                kind: MouseKind::Move,
                x: px_,
                y: py_,
                button: MouseButton::Left,
                pressed: None,
                click_count: 0,
                modifiers: Modifiers::default(),
            }),
            None => page.send_mouse(&MouseInput {
                kind: MouseKind::Leave,
                x: -1.,
                y: -1.,
                button: MouseButton::Left,
                pressed: None,
                click_count: 0,
                modifiers: Modifiers::default(),
            }),
        }
    }

    /// `]]` `[[`: the page's next or previous page link, followed.
    fn go_page_link(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let script = if next { page_link_script("next", NEXT_WORDS) } else { page_link_script("prev", PREVIOUS_WORDS) };
        let task = self.evaluate(&script, std::time::Duration::from_secs(2), cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = task.await.unwrap_or_default();
            if answer == "null" || answer.is_empty() {
                let _ = this.update(cx, |_, cx| {
                    cx.emit(BrowserPaneEvent::Status(if next { "No next page link here" } else { "No previous page link here" }.into()))
                });
            } else {
                log::info!("browser vim: {} page: {answer}", if next { "next" } else { "previous" });
            }
        })
        .detach();
    }

    /// The hints over the page, on the floating material.
    pub(super) fn render_hints(&self, cx: &App) -> Option<AnyElement> {
        let hints = self.vim.hints.as_ref()?;
        let (bounds, _) = self.last_geometry?;
        let zoom = self.page().map_or(1., |p| p.zoom() as f32);
        let c = ::ui::colors(cx);
        let labels = hints.items.iter().filter(|h| h.label.starts_with(&hints.typed)).map(|hint| {
            let at = point(bounds.origin.x + px(hint.x * zoom), bounds.origin.y + px(hint.y * zoom));
            let typed = hints.typed.len();
            let tag = ::ui::floating_surface(c)
                .rounded(px(4.))
                .px(px(4.))
                .py(px(1.))
                .font_family(::ui::MONO)
                .text_size(px(11.))
                .line_height(px(14.))
                .flex()
                .child(div().text_color(c.muted_foreground).child(hint.label[..typed].to_uppercase()))
                .child(div().text_color(c.foreground).font_weight(FontWeight::SEMIBOLD).child(hint.label[typed..].to_uppercase()));
            div().absolute().left(at.x - bounds.origin.x).top(at.y - bounds.origin.y).child(::ui::floating(tag, px(4.)))
        });
        let layer = div().relative().w(bounds.size.width).h(bounds.size.height).overflow_hidden().children(labels);
        Some(deferred(anchored().position(bounds.origin).child(layer)).with_priority(2).into_any_element())
    }

    /// The hints' labels, for verification runs.
    pub fn hints_for_test(&self) -> Option<Vec<String>> {
        self.vim.hints.as_ref().map(|h| h.items.iter().map(|i| i.label.clone()).collect())
    }

    /// The listeners for the actions above.
    pub(super) fn vim_listeners(&self, root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &ScrollDown, _, _| this.scroll_page("y", LINE)))
            .on_action(cx.listener(|this, _: &ScrollUp, _, _| this.scroll_page("y", -LINE)))
            .on_action(cx.listener(|this, _: &ScrollLeft, _, _| this.scroll_page("x", -LINE)))
            .on_action(cx.listener(|this, _: &ScrollRight, _, _| this.scroll_page("x", LINE)))
            .on_action(cx.listener(|this, _: &HalfPageDown, _, _| this.scroll_page("page", 0.5)))
            .on_action(cx.listener(|this, _: &HalfPageUp, _, _| this.scroll_page("page", -0.5)))
            .on_action(cx.listener(|this, _: &ScrollToTop, _, _| this.scroll_page("top", 0.)))
            .on_action(cx.listener(|this, _: &ScrollToBottom, _, _| this.scroll_page("bottom", 0.)))
            .on_action(cx.listener(|this, _: &MediaPlayPause, window, cx| this.media_play_pause(window, cx)))
            .on_action(cx.listener(|this, _: &MediaMute, window, cx| this.media_mute(window, cx)))
            .on_action(cx.listener(|this, _: &SeekBack, window, cx| this.media_seek(-10., window, cx)))
            .on_action(cx.listener(|this, _: &SeekForward, window, cx| this.media_seek(10., window, cx)))
            .on_action(cx.listener(|this, _: &crate::audio::FasterPlayback, window, cx| this.media_speed(1, window, cx)))
            .on_action(cx.listener(|this, _: &crate::audio::SlowerPlayback, window, cx| this.media_speed(-1, window, cx)))
            .on_action(cx.listener(|this, _: &crate::audio::NormalPlayback, window, cx| this.media_speed(0, window, cx)))
            .on_action(cx.listener(|this, _: &LinkHints, window, cx| this.start_hints(HintAction::Follow, window, cx)))
            .on_action(cx.listener(|this, _: &LinkHintsNewTab, window, cx| this.start_hints(HintAction::NewTab, window, cx)))
            .on_action(cx.listener(|this, _: &CopyLinkHint, window, cx| this.start_hints(HintAction::CopyLink, window, cx)))
            .on_action(cx.listener(|this, _: &CopyMarkdownLink, _, cx| {
                let (url, title) = {
                    let state = this.page.lock().unwrap();
                    (state.url.clone(), state.title.clone())
                };
                if !url.is_empty() {
                    let link = markdown_link(&title, &url);
                    crate::app_clipboard::write_text(link.clone(), cx);
                    cx.emit(BrowserPaneEvent::Status(format!("Copied {link}").into()));
                }
            }))
            .on_action(cx.listener(|_, _: &OpenCopiedUrlInNewTab, _, cx| {
                if let Some(text) = crate::app_clipboard::read_text(cx).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()) {
                    cx.emit(BrowserPaneEvent::OpenTab(OpenedTab { url: super::normalize_url(&text), tab: None, background: false }));
                }
            }))
            .on_action(cx.listener(|this, _: &NextPageLink, window, cx| this.go_page_link(true, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousPageLink, window, cx| this.go_page_link(false, window, cx)))
            .on_action(cx.listener(|this, _: &UpUrl, _, cx| {
                let url = this.page.lock().unwrap().url.clone();
                match up_url(&url) {
                    Some(up) => this.navigate_as(&up, browser_data::Transition::Typed),
                    None => cx.emit(BrowserPaneEvent::Status("Already at the site’s top".into())),
                }
            }))
            .on_action(cx.listener(|this, _: &CopyUrl, _, cx| {
                let url = this.page.lock().unwrap().url.clone();
                if !url.is_empty() {
                    crate::app_clipboard::write_text(url.clone(), cx);
                    cx.emit(BrowserPaneEvent::Status(format!("Copied {url}").into()));
                }
            }))
            .on_action(cx.listener(|this, _: &OpenCopiedUrl, _, cx| {
                if let Some(text) = crate::app_clipboard::read_text(cx).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()) {
                    this.navigate_as(&super::normalize_url(&text), browser_data::Transition::Typed);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusFirstInput, _, cx| {
                this.vim.left_field = false;
                if let Some(page) = this.page() {
                    page.run_script(FOCUS_INPUT_SCRIPT);
                }
                this.vim_changed(cx);
            }))
            .on_action(cx.listener(|this, _: &Passthrough, window, cx| {
                this.vim.passthrough = true;
                window.focus(&this.page_focus, cx);
                this.vim_changed(cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{FrameHints, hint_labels, markdown_link, passes_through, place_hints, split_sites, up_url};
    use crate::browser_engine::FrameInfo;
    use serde_json::json;

    #[test]
    fn up_goes_one_level_of_the_address() {
        assert_eq!(up_url("https://a.com/b/c/d"), Some("https://a.com/b/c/".into()));
        assert_eq!(up_url("https://a.com/b/c/"), Some("https://a.com/b/".into()));
        assert_eq!(up_url("https://a.com/b"), Some("https://a.com/".into()));
        assert_eq!(up_url("https://a.com/b/c?q=1#x"), Some("https://a.com/b/c".into()));
        assert_eq!(up_url("https://a.com/"), None);
        assert_eq!(up_url("https://a.com"), None);
        assert_eq!(up_url("about:blank"), None);
    }

    #[test]
    fn markdown_links_escape_their_title() {
        assert_eq!(markdown_link("A [b] page", "https://a.com/x"), "[A \\[b\\] page](https://a.com/x)");
        assert_eq!(markdown_link("", "https://a.com/x"), "[https://a.com/x](https://a.com/x)");
        assert_eq!(markdown_link("W", "https://en.wikipedia.org/wiki/A_(b)"), "[W](<https://en.wikipedia.org/wiki/A_(b)>)");
    }

    #[test]
    fn frame_hints_are_placed_by_the_frame_that_holds_them() {
        let frame = |id: &str, url: &str, main: bool| FrameInfo { id: id.into(), url: url.into(), main };
        let hint = |x: f64, y: f64| json!({ "x": x, "y": y, "cx": x + 5., "cy": y + 5., "href": "https://a.com/" });
        let frames = vec![
            (
                frame("0", "https://a.com/", true),
                Some(FrameHints {
                    hints: vec![hint(10., 10.)],
                    frames: vec![json!({ "url": "https://b.com/", "srcdoc": false, "x": 100., "y": 200., "w": 300., "h": 100. })],
                }),
            ),
            // Inside the frame: one hint in its box, one below what shows of it.
            (
                frame("7", "https://b.com/", false),
                Some(FrameHints {
                    hints: vec![hint(20., 30.), hint(20., 150.)],
                    frames: vec![json!({ "url": "", "srcdoc": true, "x": 0., "y": 50., "w": 50., "h": 40. })],
                }),
            ),
            (frame("9", "about:srcdoc", false), Some(FrameHints { hints: vec![hint(1., 1.)], frames: vec![] })),
            // A frame nothing holds in view is left out.
            (frame("8", "https://c.com/", false), Some(FrameHints { hints: vec![hint(0., 0.)], frames: vec![] })),
            (frame("6", "https://d.com/", false), Some(FrameHints { hints: vec![hint(0., 0.)], frames: vec![] })),
        ];
        let placed = place_hints(&frames);
        let points: Vec<(f32, f32)> = placed.iter().map(|p| (p.0, p.1)).collect();
        assert_eq!(points, vec![(10., 10.), (120., 230.), (101., 251.)]);
        assert_eq!(placed[1].2, (125., 235.));
        // One frame left for one place left: it is that frame (its page moved on from its `src`).
        let moved = vec![
            (
                frame("0", "https://a.com/", true),
                Some(FrameHints {
                    hints: vec![],
                    frames: vec![json!({ "url": "https://b.com/", "srcdoc": false, "x": 100., "y": 200., "w": 300., "h": 100. })],
                }),
            ),
            (frame("7", "https://b.com/next", false), Some(FrameHints { hints: vec![hint(20., 30.)], frames: vec![] })),
        ];
        assert_eq!(place_hints(&moved).iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(), vec![(120., 230.)]);
    }

    #[test]
    fn hint_labels_are_one_length_and_unique() {
        assert_eq!(hint_labels(3), vec!["s", "a", "d"]);
        let many = hint_labels(100);
        assert!(many.iter().all(|l| l.len() == 2));
        let unique: std::collections::HashSet<_> = many.iter().collect();
        assert_eq!(unique.len(), 100);
        assert_eq!(hint_labels(14).len(), 14);
        assert!(hint_labels(14).iter().all(|l| l.len() == 1));
        assert!(hint_labels(15).iter().all(|l| l.len() == 2));
    }

    #[test]
    fn the_passthrough_list_matches_hosts_and_prefixes() {
        let sites = split_sites("docs.google.com, figma.com\nmail.google.com/mail");
        assert!(passes_through("https://docs.google.com/document/d/1", &sites));
        assert!(passes_through("https://www.figma.com/file/x", &sites));
        assert!(passes_through("https://mail.google.com/mail/u/0", &sites));
        assert!(!passes_through("https://mail.google.com/chat", &sites));
        assert!(!passes_through("https://notfigma.com/", &sites));
        assert!(!passes_through("https://example.com/", &sites));
        assert!(!passes_through("https://example.com/", &[]));
    }
}

/// Steps the frame's player's speed (`media_speed`), run in the app's
/// isolated world: the media elements are the page's, shared with it, open
/// shadow roots included. The player is the one playing, else the largest
/// visible video, else the first with a source. Its value is the new rate,
/// or `null` with no player. The speeds are `audio::SPEEDS`; from
/// a rate between them (a page's 1.1×) a step goes to the next one past it.
const SPEED_SCRIPT: &str = r#"(() => {
  const step = __STEP__;
  const speeds = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 3, 4, 8];
  const all = [];
  const walk = root => {
    for (const m of root.querySelectorAll('video, audio')) all.push(m);
    for (const el of root.querySelectorAll('*')) if (el.shadowRoot) walk(el.shadowRoot);
  };
  walk(document);
  const area = m => m instanceof HTMLVideoElement ? m.offsetWidth * m.offsetHeight : 0;
  const target = all.find(m => !m.paused && !m.ended)
    || all.filter(m => area(m) > 0).sort((a, b) => area(b) - area(a))[0]
    || all.find(m => m.currentSrc);
  if (!target) return null;
  const now = target.playbackRate;
  let rate = 1;
  if (step > 0) rate = speeds.find(s => s > now + 1e-6) ?? speeds[speeds.length - 1];
  if (step < 0) rate = [...speeds].reverse().find(s => s < now - 1e-6) ?? speeds[0];
  target.playbackRate = rate;
  return rate;
})()"#;
