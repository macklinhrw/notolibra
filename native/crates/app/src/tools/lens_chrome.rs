//! The ⌘K palette's shared look (docs/design/launcher; the Minimal direction
//! Macklin chose on October 22, 2026, after r5-c-minimal.html, as one
//! column): the header with its Tabs toggle, text-only rows, the quiet
//! gliding selection, preview pieces (unused while the preview is off) and
//! the footer that both of the palette's modes (search and open tabs) draw.
//!
//! Every colour comes from the theme (`ui::colors`, `ui::tint`): in a light
//! theme it is the Daylight mockup, in a dark theme the same layout dark
//! (the Tonal variant). Kinds have hues tinted against the surfaces.

use super::lens_model::Tint;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::{Duration, Instant};
use ui::StyledExt as _;

/// The preview's title and prose face.
pub const SERIF: &str = "Charter";
/// How long the selection glides between rows. The kind bar's indicator
/// (`ui::filter_tabs::SLIDE`) takes as long, with the same easing, so what a
/// change moves arrives together.
pub const GLIDE: Duration = Duration::from_millis(180);
/// The entrance: a fade at the resting place while a rim and the shadow
/// contract from 14 px outside.
pub const SETTLE: Duration = Duration::from_millis(180);
/// The panel: one column (the Minimal direction, October 22, 2026), at
/// most this wide and tall (clamped to the window).
pub const PANEL_WIDTH: f32 = 640.;
pub const PANEL_HEIGHT: f32 = 480.;
/// The Refine section's width; the panel widens by it as it opens.
pub const REFINE_WIDTH: f32 = 230.;
/// How long the panel takes to widen or narrow for Refine.
pub const REFINE_SLIDE: Duration = Duration::from_millis(180);

/// `t` (0 to 1) eased out (CSS `cubic-bezier(.2,.8,.2,1)`-like).
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    1. - (1. - t).powi(3)
}

/// A value easing toward a target: retargeted mid-way it starts from where
/// it is. Reduce motion jumps.
/// Its clock counts each frame as at most `ui::motion::MAX_STEP`, so a slow
/// frame never makes it skip.
#[derive(Clone, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    started: Option<ui::motion::Clock>,
    duration: Duration,
}

impl Tween {
    pub fn at(value: f32) -> Tween {
        Tween { from: value, to: value, started: None, duration: GLIDE }
    }

    /// How far along in time (0 to 1, not eased), advancing its clock.
    pub fn t(&self) -> f32 {
        self.started.as_ref().map_or(1., |clock| (clock.seconds() / self.duration.as_secs_f32().max(0.001)).min(1.))
    }

    pub fn value(&self) -> f32 {
        let t = self.t();
        if t >= 1. { self.to } else { self.from + (self.to - self.from) * ease_out(t) }
    }

    /// Whether it is still moving (the view asks for another frame).
    pub fn moving(&self) -> bool {
        self.t() < 1.
    }

    pub fn go(&mut self, target: f32, duration: Duration) {
        if (target - self.to).abs() < 0.01 {
            return;
        }
        self.from = self.value();
        self.to = target;
        self.duration = duration;
        self.started = (!crate::motion::reduce_motion()).then(ui::motion::Clock::start);
    }

    pub fn jump(&mut self, value: f32) {
        self.from = value;
        self.to = value;
        self.started = None;
    }
}

/// How long a preview waits for its data before showing without it.
const WAIT: Duration = Duration::from_millis(250);
/// How long a preview may wait, unseen, to be scrolled to its hit.
const HOLD: Duration = Duration::from_millis(150);
/// A layer drawn but not seen: GPUI may skip painting at 0, and a preview
/// waiting to scroll to its hit needs its lines painted to find it.
const UNSEEN: f32 = 0.004;

/// A preview pane's swaps (Macklin, October 22, 2026: going up and down
/// fast, "the transition of going from note preview to preview was
/// flickery"). As Raycast's and Finder's previews, it cuts rather than
/// fades, and the selection's glide carries the motion:
///
/// - The next preview replaces the current one once its data has loaded
///   (or after [`WAIT`]), so a half-built sheet never shows; moving on
///   before then just changes which one is next.
/// - One that will scroll to its hit is laid out unseen while the current
///   one stays, and replaces it once scrolled ([`Crossfade::release`]) or
///   after [`HOLD`], so it never jumps.
pub struct Crossfade<T> {
    shown: Option<T>,
    /// The one still on screen while the shown one is held unseen.
    fading: Option<T>,
    pending: Option<(T, Instant)>,
    fading_scroll: f32,
    held: Option<Instant>,
    /// The shown preview's scroll.
    pub scroll: ScrollHandle,
}

impl<T: Clone> Default for Crossfade<T> {
    fn default() -> Self {
        Crossfade { shown: None, fading: None, pending: None, fading_scroll: 0., held: None, scroll: ScrollHandle::new() }
    }
}

impl<T: Clone> Crossfade<T> {
    pub fn shown(&self) -> Option<&T> {
        self.shown.as_ref()
    }

    pub fn fading(&self) -> Option<&T> {
        self.fading.as_ref()
    }

    /// What to show next. One that is `same` as the shown one updates it in place.
    pub fn want(&mut self, next: Option<T>, same: impl Fn(&T, &T) -> bool) {
        match next {
            Some(next) if self.shown.as_ref().is_some_and(|shown| same(shown, &next)) => {
                self.shown = Some(next);
                self.pending = None;
            }
            Some(next) => self.pending = Some((next, Instant::now())),
            None => {
                self.pending = None;
                self.shown = None;
                self.fading = None;
                self.held = None;
            }
        }
    }

    /// Swaps the next preview in when `ready` says its data is there (or
    /// after [`WAIT`]); `hold` says it should wait unseen to be scrolled.
    /// Call as the pane draws.
    pub fn step(&mut self, ready: impl Fn(&T) -> bool, hold: impl Fn(&T) -> bool) {
        if self.held.is_some_and(|at| at.elapsed() > HOLD) {
            self.release();
        }
        let Some((next, asked)) = &self.pending else { return };
        if !ready(next) && asked.elapsed() < WAIT {
            return;
        }
        let Some((next, _)) = self.pending.take() else { return };
        if hold(&next) {
            // The one on screen stays (a held one never was on screen).
            if self.held.is_none() && self.shown.is_some() {
                self.fading = self.shown.take();
                self.fading_scroll = -f32::from(self.scroll.offset().y);
            }
            self.held = Some(Instant::now());
        } else {
            self.fading = None;
            self.held = None;
        }
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.shown = Some(next);
    }

    /// The shown preview has scrolled to its hit: it replaces the old one.
    pub fn release(&mut self) {
        if self.held.take().is_some() {
            self.fading = None;
        }
    }

    pub fn held(&self) -> bool {
        self.held.is_some()
    }

    /// The shown and outgoing layers' opacities now.
    pub fn opacities(&self) -> (f32, f32) {
        if self.held.is_some() { (UNSEEN, 1.) } else { (1., 0.) }
    }

    /// How far the outgoing preview was scrolled.
    pub fn fading_scroll(&self) -> f32 {
        self.fading_scroll
    }

    /// Whether it needs another frame (waiting for data or holding).
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.held.is_some()
    }
}

/// The preview pane's two layers: the outgoing one, as it was scrolled, and
/// the shown one, scrolling.
pub fn preview_layers(
    id: &'static str,
    look: &Look,
    pane_scroll: &ScrollHandle,
    fading_scroll: f32,
    (shown_opacity, fading_opacity): (f32, f32),
    shown: Option<AnyElement>,
    fading: Option<AnyElement>,
) -> Div {
    let inner = || div().pt(px(14.)).px(px(18.)).pb(px(18.));
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .bg(look.preview)
        .children(fading.filter(|_| fading_opacity > 0.).map(|content| {
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .opacity(fading_opacity)
                .child(inner().relative().top(px(-fading_scroll)).child(content))
        }))
        .children(shown.map(|content| {
            div()
                .id(id)
                .absolute()
                .inset_0()
                .overflow_y_scroll()
                .track_scroll(pane_scroll)
                .opacity(shown_opacity)
                .child(inner().child(content))
        }))
}

/// A list's gliding selection: the highlight's place and size, and the
/// list's scroll, kept so the selected row stays in view.
pub struct Glide {
    pub top: Tween,
    pub height: Tween,
    pub scroll: ScrollHandle,
    /// The list's scroll, easing with the glide when the selection leaves
    /// the view (applied each frame by [`Glide::tick`]).
    scrolling: Tween,
}

impl Default for Glide {
    fn default() -> Self {
        Glide { top: Tween::at(0.), height: Tween::at(0.), scroll: ScrollHandle::new(), scrolling: Tween::at(0.) }
    }
}

impl Glide {
    /// Moves the highlight to a row at `top`, `height` tall (at once with
    /// `jump`), scrolling the list to keep it in view with room around it.
    pub fn place(&mut self, top: f32, height: f32, jump: bool) {
        if jump {
            self.top.jump(top);
            self.height.jump(height);
        } else {
            self.top.go(top, GLIDE);
            self.height.go(height, GLIDE);
        }
        let view = f32::from(self.scroll.bounds().size.height);
        if view <= 0. {
            return;
        }
        let offset = -f32::from(self.scroll.offset().y);
        let pad = 24.;
        let wanted = if top - pad < offset {
            Some((top - pad).max(0.))
        } else if top + height + pad > offset + view {
            Some(top + height + pad - view)
        } else {
            None
        };
        if let Some(wanted) = wanted {
            if jump {
                self.scrolling.jump(wanted);
                self.scroll.set_offset(point(px(0.), px(-wanted)));
            } else {
                // From where the list is now (the wheel may have moved it).
                self.scrolling.jump(offset);
                self.scrolling.go(wanted, GLIDE);
                if !self.scrolling.moving() {
                    // Reduced motion: there at once.
                    self.scroll.set_offset(point(px(0.), px(-wanted)));
                }
            }
        }
    }

    /// Applies the easing scroll; call as the list draws.
    pub fn tick(&self) {
        if self.scrolling.moving() {
            self.scroll.set_offset(point(px(0.), px(-self.scrolling.value())));
        }
    }

    pub fn moving(&self) -> bool {
        self.top.moving() || self.height.moving() || self.scrolling.moving()
    }

    pub fn to_top(&mut self) {
        self.scrolling.jump(0.);
        self.scroll.set_offset(point(px(0.), px(0.)));
    }
}

/// The palette's surfaces and text, from the theme.
#[derive(Clone, Copy)]
pub struct Look {
    pub c: ui::Colors,
    pub panel: Hsla,
    pub preview: Hsla,
    pub sheet: Hsla,
    pub line: Hsla,
    pub mini: Hsla,
    pub fg: Hsla,
    pub dim: Hsla,
    pub faint: Hsla,
}

impl Look {
    pub fn of(c: &ui::Colors) -> Look {
        let light = ui::tint::is_light(c);
        let raised = ui::tint::raised(c);
        Look {
            c: *c,
            panel: c.floating(),
            preview: if light { c.surface } else { ui::mix(c.surface, c.background, 0.45) },
            sheet: if light { raised } else { ui::mix(c.surface, c.foreground, 0.035) },
            line: c.border,
            // The floating material's hover (`ui::Colors::floating_hover`).
            mini: c.floating_hover(),
            fg: c.foreground,
            dim: ui::mix(c.foreground, c.muted_foreground, 0.55),
            faint: c.muted_foreground,
        }
    }

    /// The theme's colour for `tint`.
    pub fn hue(&self, tint: Tint) -> Hsla {
        match tint {
            Tint::Accent => self.c.accent,
            Tint::Warning => self.c.warning,
            Tint::Info => self.c.info,
            Tint::Success => self.c.success,
        }
    }

    /// `light` in light themes, `dark` in dark ones (hue fills' alpha).
    pub fn a(&self, light: f32, dark: f32) -> f32 {
        ui::tint::alpha(&self.c, light, dark)
    }
}

/// A run of text with `ranges` marked (search matches): marks in `mark`,
/// semibold.
pub fn marked(text: &str, ranges: &[(usize, usize)], weight: FontWeight, color: Hsla, mark: Hsla) -> StyledText {
    let font = Font { family: ui::FONT.into(), weight, ..gpui_kit::font(ui::FONT) };
    StyledText::new(text.to_owned()).with_runs(super::marked_runs(text, ranges, font, color, mark))
}

/// The header (the Minimal direction, October 22, 2026): a magnifier,
/// `token` (the kind or scope when it isn't the default) as a quiet chip,
/// the query field, and what's at the right (the Tabs toggle).
pub fn header(look: &Look, token: Option<String>, field: &Entity<ui::TextInput>, trailing: impl IntoElement) -> Div {
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .pt(px(14.))
        .px(px(18.))
        .pb(px(12.))
        .border_b_1()
        .border_color(look.line)
        .child(ui::Icon::new("search").size_px(px(17.)).color(look.faint))
        .children(token.map(|t| {
            div().flex_none().px(px(7.)).py(px(1.)).rounded(px(5.)).bg(look.mini).text_style(ui::Type::Small).text_color(look.dim).child(t)
        }))
        .child(div().flex_1().min_w_0().child(field.clone()))
        .child(trailing)
}

/// The Refine button: lit while its section is open.
pub fn refine_button(look: &Look, open: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    div()
        .id("lens-refine")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(9.))
        .rounded(px(6.))
        .cursor_pointer()
        .text_style(ui::Type::Small)
        .when(open, |d| d.bg(look.c.floating_selected()).text_color(look.fg))
        .when(!open, |d| d.text_color(look.faint).hover(|d| d.bg(look.mini).text_color(look.dim)))
        .child(ui::Icon::new("sliders-horizontal").size_px(px(14.)).color(if open { look.fg } else { look.faint }))
        .child("Refine")
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(on_click)
}

/// What Refine has on, while its section is closed: a quiet chip whose ✕
/// clears it.
pub fn clear_chip(look: &Look, label: String, on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    div()
        .id("lens-refine-clear")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.))
        .h(px(22.))
        .pl(px(8.))
        .pr(px(5.))
        .rounded(px(5.))
        .bg(look.mini)
        .text_style(ui::Type::Small)
        .text_color(look.dim)
        .cursor_pointer()
        .hover(|d| d.text_color(look.fg))
        .child(label)
        .child(ui::Icon::new("x").size_px(px(12.)).color(look.faint))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(on_clear)
}

/// The toggle at the header's right between search and open tabs: "Tabs"
/// and its shortcut (⇧⌘K), lit while the palette lists tabs.
pub fn tabs_toggle(look: &Look, on: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    div()
        .id("palette-tabs-toggle")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(7.))
        .h(px(26.))
        .px(px(9.))
        .rounded(px(6.))
        .cursor_pointer()
        .text_style(ui::Type::Small)
        .when(on, |d| d.bg(look.c.floating_selected()).text_color(look.fg))
        .when(!on, |d| d.text_color(look.faint).hover(|d| d.bg(look.mini).text_color(look.dim)))
        .child(ui::Icon::new("panels-top-left").size_px(px(14.)).color(if on { look.fg } else { look.faint }))
        .child("Tabs")
        .child(div().font_family(ui::MONO).text_size(px(10.5)).text_color(look.faint).child("⇧⌘K"))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(on_click)
}

/// A step of a row's text, brightest first after the title: the place's
/// lead (a note's own folder, a block's note), the rest of the place, the
/// marks between (chevrons, dots, quiet words, hints), and a page's site in
/// the link colour. Each step reads clearly apart (Macklin, October 28,
/// 2026: the lists were "blending together too much").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Lead,
    Rest,
    Mark,
    Site,
}

impl Look {
    /// `ink`'s colour.
    pub fn ink(&self, ink: Ink) -> Hsla {
        match ink {
            Ink::Lead => ui::mix(self.faint, self.panel, 0.12),
            Ink::Rest => ui::mix(self.faint, self.panel, 0.38),
            Ink::Mark => ui::mix(self.faint, self.panel, 0.58),
            Ink::Site => self.c.link,
        }
    }
}

/// A row's second line in parts.
pub type Place = Vec<(String, Ink)>;

/// A page's place: its site, then its path without the query or fragment
/// (scheme and `www.` dropped).
pub fn web_place(url: &str) -> Place {
    let bare = url.split_once("://").map_or(url, |(_, rest)| rest);
    let bare = bare.strip_prefix("www.").unwrap_or(bare);
    let bare = bare.split(['?', '#']).next().unwrap_or(bare).trim_end_matches('/');
    let (host, path) = bare.split_at(bare.find('/').unwrap_or(bare.len()));
    let mut parts = vec![(host.to_owned(), Ink::Site)];
    if !path.is_empty() {
        parts.push((path.to_owned(), Ink::Rest));
    }
    parts
}

/// A vault file's place: its folders between thin chevrons, its own folder
/// brightest; "Vault" at the top.
pub fn folder_place(path: &str) -> Place {
    let mut folders: Vec<&str> = path.split('/').collect();
    folders.pop();
    if folders.is_empty() {
        return vec![("Vault".to_owned(), Ink::Rest)];
    }
    let last = folders.len() - 1;
    let mut parts = Vec::new();
    for (i, folder) in folders.into_iter().enumerate() {
        if i > 0 {
            parts.push(("  ›  ".to_owned(), Ink::Mark));
        }
        parts.push((folder.to_owned(), if i == last { Ink::Lead } else { Ink::Rest }));
    }
    parts
}

/// `place` with a quiet tail after a dot (" · edited 2 h ago").
pub fn with_tail(mut place: Place, tail: impl Into<String>) -> Place {
    let tail = tail.into();
    if !tail.is_empty() {
        if !place.is_empty() {
            place.push(("  ·  ".to_owned(), Ink::Mark));
        }
        place.push((tail, Ink::Rest));
    }
    place
}

/// The joined text of `place`.
pub fn place_text(place: &Place) -> String {
    place.iter().map(|(t, _)| t.as_str()).collect()
}

/// What a row shows.
pub struct RowSpec {
    /// Its kind's glyph (Lucide), drawn in `tint` on a tile of it.
    pub icon: &'static str,
    /// The kind's hue; none for a neutral tile.
    pub tint: Option<Tint>,
    /// A picture in place of the glyph (a page's favicon).
    pub image: Option<std::sync::Arc<Image>>,
    pub title: String,
    pub ranges: Vec<(usize, usize)>,
    /// Medium for names; normal for prose (a block's text).
    pub weight: FontWeight,
    /// The second line; none for a row that's only its title.
    pub place: Place,
    /// Matches in the place's joined text.
    pub place_ranges: Vec<(usize, usize)>,
    pub badges: Vec<(String, ui::Tone)>,
    /// Quiet words at the right (Hidden, Unloaded).
    pub quiet: Vec<&'static str>,
    /// A dot after the title: unsaved edits.
    pub dirty: bool,
    /// Dimmed: an unloaded tab.
    pub dim: bool,
    pub chips: Vec<AnyElement>,
}

impl RowSpec {
    pub fn new(icon: &'static str, tint: Option<Tint>, title: impl Into<String>) -> RowSpec {
        RowSpec {
            icon,
            tint,
            image: None,
            title: title.into(),
            ranges: Vec::new(),
            weight: FontWeight::MEDIUM,
            place: Vec::new(),
            place_ranges: Vec::new(),
            badges: Vec::new(),
            quiet: Vec::new(),
            dirty: false,
            dim: false,
            chips: Vec::new(),
        }
    }
}

/// A result row, shared by search and Open tabs: the kind's glyph on a tile
/// of its hue (or a page's favicon), the title in the full text colour with
/// its matches in the accent, then a step dimmer its place (`Ink`; when it
/// overflows a path is cut at the front, keeping its own folder, and a web
/// address at the end, keeping its site: Macklin, October 31, 2026), with matches marked there too; then badges,
/// quiet words and its shortcut (`⌘1`–`⌘9` for the first nine rows, always
/// shown: Macklin, October 22, 2026, "the command shortcut things should
/// never be hidden"). `height` is the line's.
pub fn row(look: &Look, id: impl Into<ElementId>, spec: RowSpec, selected: bool, shortcut: Option<String>, height: f32) -> Stateful<Div> {
    let faded = spec.dim && !selected;
    let hue = spec.tint.map(|t| look.hue(t));
    let tile = div()
        .size(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .bg(match (hue, &spec.image) {
            (Some(hue), None) => hue.opacity(look.a(0.12, 0.16)),
            // A favicon that would vanish on the quiet tile gets a backing.
            (_, Some(image)) => crate::browsing::icon_backing(image, &look.c).unwrap_or(look.mini),
            _ => look.mini,
        })
        .when(faded, |d| d.opacity(0.5))
        .child(match spec.image {
            Some(image) => img(image).size(px(16.)).flex_none().into_any_element(),
            None => ui::Icon::new(spec.icon).size_px(px(15.)).color(hue.unwrap_or(look.dim)).into_any_element(),
        });
    let accent = look.c.accent;
    let title = marked(&spec.title, &spec.ranges, spec.weight, if faded { look.dim } else { look.fg }, accent);
    let headline = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w_0()
        .child(div().min_w_0().text_style(ui::Type::Body).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
        .when(spec.dirty, |d| d.child(div().flex_none().size(px(6.)).rounded_full().bg(look.dim)));
    // A web address (it leads with its site) keeps its site and is cut at
    // the end; other places are cut at the front (Macklin, October 31, 2026).
    let web = spec.place.first().is_some_and(|(_, ink)| *ink == Ink::Site);
    let place = (!spec.place.is_empty()).then(|| place_runs(look, &spec.place, &spec.place_ranges, accent));
    let mid = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(1.))
        .child(headline)
        .children(place.map(|p| {
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .whitespace_nowrap()
                .overflow_hidden()
                .map(|d| if web { d.text_ellipsis() } else { d.text_ellipsis_start() })
                .child(p)
        }))
        .when(!spec.chips.is_empty(), |d| d.child(div().flex().gap(px(6.)).mt(px(5.)).children(spec.chips)));
    let mark = look.ink(Ink::Mark);
    let trailing = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .children(spec.badges.into_iter().map(|(label, tone)| ui::Badge::new(label).tone(tone)))
        .children(spec.quiet.into_iter().map(|word| div().text_size(px(11.)).text_color(mark).child(word)))
        .child(div().w(px(HINT_WIDTH + 4.)).flex_none().flex().justify_end().children(shortcut.map(|s| {
            div()
                .px(px(4.))
                .rounded(px(4.))
                .when(selected, |d| d.bg(look.mini))
                .font_family(ui::MONO)
                .text_size(px(10.5))
                .text_color(if selected { look.dim } else { mark })
                .child(s)
        })));
    div()
        .id(id)
        .h(px(height))
        .flex()
        .items_center()
        .gap(px(11.))
        .px(px(8.))
        .rounded(px(6.))
        .cursor_pointer()
        .child(tile)
        .child(mid)
        .child(trailing)
}

/// `place` as one line of runs, `ranges` (in its joined text) in `mark`,
/// semibold.
fn place_runs(look: &Look, place: &Place, ranges: &[(usize, usize)], mark: Hsla) -> StyledText {
    let font = gpui_kit::font(ui::FONT);
    let text = place_text(place);
    let mut runs = Vec::new();
    let mut at = 0;
    for (part, ink) in place {
        let end = at + part.len();
        // The part, cut at each match's edges.
        let mut cuts = vec![at, end];
        for &(from, to) in ranges {
            cuts.extend([from, to].into_iter().filter(|c| *c > at && *c < end));
        }
        cuts.sort_unstable();
        cuts.dedup();
        for pair in cuts.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let hit = ranges.iter().any(|&(f, t)| f <= from && to <= t);
            let font = if hit { Font { weight: FontWeight::SEMIBOLD, ..font.clone() } } else { font.clone() };
            runs.push(TextRun {
                len: to - from,
                font,
                color: if hit { mark } else { look.ink(*ink) },
                background_color: None,
                underline: None,
                strikethrough: None,
            });
        }
        at = end;
    }
    StyledText::new(text).with_runs(runs)
}

/// A pane's or group's heading that reads as a divider, not a row: a quiet
/// label, a hairline, its count.
pub fn divider_header(look: &Look, label: &str, count: Option<String>, height: f32) -> Div {
    div()
        .h(px(height))
        .flex()
        .items_end()
        .gap(px(8.))
        .px(px(10.))
        .pb(px(5.))
        .text_style(ui::Type::Caption)
        .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(look.ink(Ink::Rest)).child(label.to_owned()))
        .child(div().flex_1().h(px(1.)).mb(px(6.)).bg(look.line.opacity(0.5)))
        .children(count.map(|n| div().flex_none().font_family(ui::MONO).text_color(look.ink(Ink::Mark)).child(n)))
}

/// The width every row keeps at its right for its shortcut.
pub const HINT_WIDTH: f32 = 22.;

/// The selection's highlight, gliding under the rows: absolute in the list's
/// content where `glide` is.
pub fn glide(look: &Look, glide: &Glide) -> Div {
    // One quiet grey, whatever is selected (the Minimal direction).
    let ink = look.c.floating_selected();
    div().absolute().left_0().right_0().top(px(glide.top.value())).h(px(glide.height.value())).rounded(px(6.)).bg(ink)
}

/// The preview toggled with ⌥ (Macklin, October 22, 2026: "you can see the
/// full preview of the note overlayed over top", then "make it toggle so you
/// toggle preview on then off"): a large sheet, `width` × `height`, over the
/// palette. It holds the focus while shown, so only it takes input:
/// "interacting with the search is no longer possible until you release the
/// preview key". Clicks on it stay on it.
pub fn peek_sheet(look: &Look, focus: &FocusHandle, width: f32, height: f32, pane: AnyElement) -> Stateful<Div> {
    div()
        .id("palette-peek")
        .track_focus(focus)
        .w(px(width))
        .h(px(height))
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(12.))
        .bg(look.preview)
        .border_1()
        .border_color(look.c.floating_edge())
        .shadow(ui::tint::floating_shadow(&look.c, 0.))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(div().flex().flex_1().min_h_0().child(pane))
        .child(
            div()
                .flex_none()
                .px(px(18.))
                .py(px(7.))
                .border_t_1()
                .border_color(look.line)
                .text_style(ui::Type::Small)
                .text_color(look.faint)
                .child("⌥ or Esc to close · ↑↓ Page Up/Down Home End to scroll"),
        )
}

/// A key pressed on the preview: arrows, Page Up/Down, Home and End scroll
/// it (`page` is a page's height); every other key is ignored (Escape, which
/// closes it, is the caller's).
pub fn peek_key(scroll: &ScrollHandle, key: &str, page: f32) {
    let at = -f32::from(scroll.offset().y);
    let end = f32::from(scroll.max_offset().y).max(0.);
    let to = match key {
        "up" => at - 48.,
        "down" => at + 48.,
        "pageup" => at - page,
        "pagedown" | "space" => at + page,
        "home" => 0.,
        "end" => end,
        _ => return,
    };
    scroll.set_offset(point(px(0.), px(-to.clamp(0., end))));
}

/// The footer: the keys, quietly (no action button).
pub fn footer(look: &Look, hints: &[(&str, &str)]) -> Div {
    let hint = |(keys, what): &(&str, &str)| {
        div().flex().items_center().gap(px(5.)).child(div().text_color(look.dim).child(keys.to_string())).child(what.to_string())
    };
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(16.))
        .py(px(9.))
        .px(px(18.))
        .border_t_1()
        .border_color(look.line)
        .text_style(ui::Type::Small)
        .text_color(look.faint)
        .children(hints.iter().map(hint))
}

/// A crumb trail: parents faint, the last dim, `›` between.
pub fn crumb(look: &Look, parts: &[String]) -> Div {
    let last = parts.len().saturating_sub(1);
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .mb(px(8.))
        .text_size(px(11.5))
        .text_color(look.faint)
        .whitespace_nowrap()
        .overflow_hidden()
        .children(parts.iter().enumerate().flat_map(|(i, part)| {
            let label = div().when(i == last, |d| d.text_color(look.dim)).child(part.clone()).into_any_element();
            if i == last { vec![label] } else { vec![label, div().opacity(0.6).child("›").into_any_element()] }
        }))
}

/// The preview's title, in the serif face.
pub fn title(look: &Look, text: impl Into<SharedString>) -> Div {
    div()
        .font_family(SERIF)
        .text_size(px(21.))
        .line_height(px(26.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(look.fg)
        .mb(px(5.))
        .child(text.into())
}

/// Meta chips under a title: `#tags` in green.
pub fn meta_chips(look: &Look, chips: &[String]) -> Div {
    let tag = look.c.success;
    div().flex().flex_wrap().gap(px(6.)).children(chips.iter().map(|chip| {
        div()
            .px(px(9.))
            .py(px(2.))
            .rounded(ui::radius::FULL)
            .bg(look.mini)
            .text_size(px(11.))
            .text_color(if chip.starts_with('#') { tag } else { look.dim })
            .child(chip.clone())
    }))
}

/// A sheet of paper for a note's preview.
pub fn sheet(look: &Look) -> Div {
    div().relative().bg(look.sheet).rounded(px(12.)).pt(px(14.)).px(px(16.)).pb(px(12.)).shadow(ui::tint::sheet_shadow(&look.c))
}
