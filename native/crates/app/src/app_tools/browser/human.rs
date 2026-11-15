//! Acting like a person (October 22, 2026, after the `human-browser`
//! skill's `browse.ts`: its `realClick` cursor travel, 40–100 ms keys,
//! `human()` pauses and one-command-at-a-time queue). Sites watch how
//! they are used; the agents' clicks and typing should look like the
//! user's own, and come at a person's pace.
//!
//! - **Timing** is all here ([`Timing`]): the pointer's travel and press,
//!   the gaps between keys, the pause after an action, the gap between
//!   page loads and between downloads on one site. The hidden check
//!   (`NOTOLIBRA_AGENT_TOOLS_TEST`) keeps the pointer, presses and keys (it
//!   looks at them) and shortens the waits.
//! - **Pointer:** a real click travels from where the pointer was in that
//!   tab (or from a little way off) along a slight curve in a few moves,
//!   then presses for 60–140 ms ([`click`]).
//! - **Keys:** characters are typed one by one as real key presses
//!   ([`type_text`]).
//! - **Pacing:** page loads on one site wait until 1.5–3 s after the
//!   chat's previous load there, downloads 0.8–1.6 s after its previous
//!   download there ([`before_load`], [`before_download`]): by waiting,
//!   never by refusing.
//! - **One pair of hands:** calls that act on a tab (clicks, typing, keys,
//!   scrolling, navigating, answering a dialog, downloading, `browse` into
//!   it) run strictly one after another, in the order they arrived
//!   ([`turn`]); reading tools don't wait. The terminal tools that act
//!   (`app_tools::terminal`) take turns on a terminal the same way.

use super::*;
use crate::browser_engine::PageHandle;
use futures::channel::oneshot;
use futures::future::{FutureExt as _, Shared};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// The pacing's ranges, in milliseconds (each wait is drawn uniformly
/// from its range).
#[derive(Clone, Copy, Debug)]
pub(super) struct Timing {
    /// The pointer's travel to a click's target.
    pub travel: (u64, u64),
    /// How many moves the travel takes.
    pub moves: (u64, u64),
    /// Resting on the target before pressing.
    pub hover: (u64, u64),
    /// Holding the button down.
    pub press: (u64, u64),
    /// Between typed keys.
    pub key_gap: (u64, u64),
    /// After an action, before reading what it did.
    pub after: (u64, u64),
    /// After typing, before pressing Enter.
    pub before_enter: (u64, u64),
    /// Between page loads on one site, per chat.
    pub page_gap: (u64, u64),
    /// Between downloads from one site, per chat.
    pub download_gap: (u64, u64),
}

/// A person's pace.
pub(super) const PERSON: Timing = Timing {
    travel: (120, 250),
    moves: (4, 7),
    hover: (20, 60),
    press: (60, 140),
    key_gap: (40, 100),
    after: (150, 700),
    before_enter: (200, 500),
    page_gap: (1500, 3000),
    download_gap: (800, 1600),
};

/// The hidden check's: the same pointer, presses and keys, shorter waits.
const CHECK: Timing = Timing { after: (30, 80), before_enter: (30, 60), page_gap: (250, 400), download_gap: (150, 250), ..PERSON };

/// Text longer than this (characters) goes in as typed text in chunks, as
/// a paste does, rather than key by key.
pub(super) const LONG_TEXT: usize = 500;
/// The chunks long text goes in by.
pub(super) const PASTE_CHUNK: usize = 200;

pub(super) fn timing() -> &'static Timing {
    static CHECKING: OnceLock<bool> = OnceLock::new();
    if *CHECKING.get_or_init(|| std::env::var_os("NOTOLIBRA_AGENT_TOOLS_TEST").is_some()) { &CHECK } else { &PERSON }
}

/// A duration drawn from `range` (ms).
pub(super) fn between(range: (u64, u64)) -> Duration {
    Duration::from_millis(if range.1 > range.0 { fastrand::u64(range.0..=range.1) } else { range.0 })
}

/// Waits a duration drawn from `range`.
pub(super) async fn pause(range: (u64, u64), cx: &mut AsyncApp) {
    cx.background_executor().timer(between(range)).await;
}

// ---- pacing ----

/// When each (chat, site) may next load a page, or download.
static LOADS: Mutex<Option<HashMap<(String, String), Instant>>> = Mutex::new(None);
static DOWNLOADS: Mutex<Option<HashMap<(String, String), Instant>>> = Mutex::new(None);

/// Reserves the next slot for `key` at least a drawn gap after the last
/// one: how long to wait for it.
fn reserve(table: &Mutex<Option<HashMap<(String, String), Instant>>>, key: (String, String), gap: (u64, u64)) -> Duration {
    let now = Instant::now();
    let mut table = table.lock().unwrap();
    let table = table.get_or_insert_with(HashMap::new);
    let start = match table.get(&key) {
        Some(last) => (*last + between(gap)).max(now),
        None => now,
    };
    table.insert(key, start);
    start - now
}

fn site(chat: Option<&str>, url: &str) -> Option<(String, String)> {
    let host = browser_data::url::host(url);
    (!host.is_empty()).then(|| (chat.unwrap_or_default().to_owned(), host))
}

/// Waits until this chat may load another page on `url`'s site (1.5–3 s
/// after its last load there); how long it waited.
pub(super) async fn before_load(chat: Option<&str>, url: &str, cx: &mut AsyncApp) -> Duration {
    let Some(key) = site(chat, url) else { return Duration::ZERO };
    let wait = reserve(&LOADS, key, timing().page_gap);
    if !wait.is_zero() {
        cx.background_executor().timer(wait).await;
    }
    wait
}

/// A page on `url`'s site loaded for this chat (a click or a key went
/// there): the next load there waits from now.
pub(super) fn loaded(chat: Option<&str>, url: &str) {
    if let Some(key) = site(chat, url) {
        let mut table = LOADS.lock().unwrap();
        let entry = table.get_or_insert_with(HashMap::new).entry(key).or_insert_with(Instant::now);
        *entry = (*entry).max(Instant::now());
    }
}

/// Waits until this chat may download again from `url`'s site (0.8–1.6 s
/// after its last download there).
pub(super) async fn before_download(chat: Option<&str>, url: &str, cx: &mut AsyncApp) {
    let Some(key) = site(chat, url) else { return };
    let wait = reserve(&DOWNLOADS, key, timing().download_gap);
    if !wait.is_zero() {
        cx.background_executor().timer(wait).await;
    }
}

// ---- one pair of hands ----

type Done = Shared<oneshot::Receiver<()>>;

/// The last turn taken on each tab: the next waits for it.
static TURNS: Mutex<Option<HashMap<String, Done>>> = Mutex::new(None);

/// A call's turn on a tab: [`Turn::wait`] until the calls before it are
/// done; dropping it lets the next one go.
pub(in crate::app_tools) struct Turn {
    tab: String,
    before: Option<Done>,
    mine: Done,
    _done: oneshot::Sender<()>,
}

/// Takes the next turn on `tab`, behind every call that took one before.
pub(in crate::app_tools) fn turn(tab: &str) -> Turn {
    let (done, receiver) = oneshot::channel();
    let mine = receiver.shared();
    let mut turns = TURNS.lock().unwrap();
    let before = turns.get_or_insert_with(HashMap::new).insert(tab.to_owned(), mine.clone());
    Turn { tab: tab.to_owned(), before, mine, _done: done }
}

impl Turn {
    /// Waits for the calls before this one.
    pub async fn wait(&mut self) {
        if let Some(before) = self.before.take() {
            let _ = before.await;
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut turns = TURNS.lock().unwrap();
        if let Some(turns) = turns.as_mut()
            && turns.get(&self.tab).is_some_and(|last| last.ptr_eq(&self.mine))
        {
            turns.remove(&self.tab);
        }
    }
}

/// The tools that act on a tab, which take turns there.
pub(super) fn takes_turns(tool: &str, call: &Call) -> bool {
    match tool {
        "click_on_page" | "type_on_page" | "press_key" | "scroll_page" | "navigate_tab" | "answer_dialog" | "download_file" => true,
        "browse" => call.args.text("tab").is_some(),
        _ => false,
    }
}

// ---- the pointer ----

/// Where the agents' pointer is in each tab (page points).
static POINTERS: Mutex<Option<HashMap<String, (f32, f32)>>> = Mutex::new(None);

/// A real click at (x, y) (page points): the pointer travels there in a
/// few moves along a slight curve, rests, then presses and releases.
pub(super) async fn click(tab: &str, page: &PageHandle, x: f32, y: f32, cx: &mut AsyncApp) {
    let t = timing();
    let start = POINTERS.lock().unwrap().as_ref().and_then(|p| p.get(tab).copied()).unwrap_or_else(|| {
        // From a little way off, in some direction.
        let angle = fastrand::f32() * std::f32::consts::TAU;
        let distance = 150. + fastrand::f32() * 200.;
        ((x + angle.cos() * distance).max(2.), (y + angle.sin() * distance).max(2.))
    });
    let path = travel(start, (x, y), fastrand::u64(t.moves.0..=t.moves.1) as usize);
    let step = between(t.travel) / path.len() as u32;
    let mouse = |kind, (x, y): (f32, f32)| MouseInput {
        kind,
        x,
        y,
        button: MouseButton::Left,
        pressed: None,
        click_count: 1,
        modifiers: Modifiers::default(),
    };
    for point in path {
        page.send_mouse(&mouse(MouseKind::Move, point));
        cx.background_executor().timer(step).await;
    }
    pause(t.hover, cx).await;
    page.send_mouse(&mouse(MouseKind::Down, (x, y)));
    pause(t.press, cx).await;
    page.send_mouse(&mouse(MouseKind::Up, (x, y)));
    POINTERS.lock().unwrap().get_or_insert_with(HashMap::new).insert(tab.to_owned(), (x, y));
}

/// The points a pointer passes from `from` to `to` in `moves` moves: a
/// quadratic curve bowed a little to one side, eased in and out, a pixel
/// of tremor on the way; the last point is `to` exactly.
pub(super) fn travel(from: (f32, f32), to: (f32, f32), moves: usize) -> Vec<(f32, f32)> {
    let moves = moves.max(2);
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = (dx * dx + dy * dy).sqrt().max(1.);
    // The bow: up to 15% of the distance, to either side.
    let bow = (fastrand::f32() - 0.5) * 0.3 * length;
    let control = ((from.0 + to.0) / 2. - dy / length * bow, (from.1 + to.1) / 2. + dx / length * bow);
    (1..=moves)
        .map(|i| {
            if i == moves {
                return to;
            }
            let s = i as f32 / moves as f32;
            let s = s * s * (3. - 2. * s);
            let along = |a: f32, c: f32, b: f32| (1. - s) * (1. - s) * a + 2. * (1. - s) * s * c + s * s * b;
            let tremor = || (fastrand::f32() - 0.5) * 1.6;
            ((along(from.0, control.0, to.0) + tremor()).max(0.), (along(from.1, control.1, to.1) + tremor()).max(0.))
        })
        .collect()
}

// ---- keys ----

/// Types `text` into whatever has focus in the tab's page, one real key
/// press per character with a person's gaps (`key_gap`). A line break is
/// Shift+Enter (a new line in text areas and editors, rather than sending
/// a chat message), or a space in a one-line field.
pub(super) async fn type_text(tab: &WebTab, text: &str, multiline: bool, cx: &mut AsyncApp) {
    let gap = timing().key_gap;
    for (i, c) in text.chars().filter(|c| *c != '\r').enumerate() {
        if i > 0 {
            pause(gap, cx).await;
        }
        let c = if c == '\n' && !multiline { ' ' } else { c };
        cx.update(|cx| {
            let pane = tab.pane.read(cx);
            if c == '\n' {
                let enter = Keystroke { key: "enter".into(), modifiers: Modifiers { shift: true, ..Default::default() }, key_char: None };
                pane.press_keystroke(&enter);
            } else {
                pane.type_character(key_for(c).as_ref(), c);
            }
        });
    }
}

/// Long text as a paste goes in: typed text in chunks (trusted input
/// events, no key presses), a moment apart.
pub(super) async fn paste_text(tab: &WebTab, text: &str, cx: &mut AsyncApp) {
    let chars: Vec<char> = text.chars().filter(|c| *c != '\r').collect();
    for (i, chunk) in chars.chunks(PASTE_CHUNK).enumerate() {
        if i > 0 {
            pause((20, 50), cx).await;
        }
        let chunk: String = chunk.iter().collect();
        cx.update(|cx| {
            if let Some(page) = tab.pane.read(cx).page() {
                page.send_text(&chunk);
            }
        });
    }
}

/// The key a character is typed with, when the keyboard has one (`None`:
/// the character goes in as text alone, as an input method's would).
fn key_for(c: char) -> Option<Keystroke> {
    match c {
        ' ' => Some(Keystroke { key: "space".into(), key_char: Some(" ".into()), modifiers: Modifiers::default() }),
        c if c.is_ascii_graphic() => super::keys::keystroke(&c.to_string(), &[]).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use std::future::Future as _;

    #[test]
    fn the_pointer_travels_and_arrives() {
        for moves in [2, 4, 7] {
            let path = travel((10., 300.), (400., 120.), moves);
            assert_eq!(path.len(), moves);
            assert_eq!(*path.last().unwrap(), (400., 120.));
            // Each move gets closer, give or take the bow and the tremor.
            let distance = |p: (f32, f32)| ((p.0 - 400.).powi(2) + (p.1 - 120.).powi(2)).sqrt();
            assert!(distance(path[0]) < distance((10., 300.)));
        }
    }

    #[test]
    fn waits_are_drawn_from_their_ranges() {
        for _ in 0..50 {
            let d = between(PERSON.key_gap).as_millis() as u64;
            assert!((40..=100).contains(&d));
        }
        assert_eq!(between((5, 5)), Duration::from_millis(5));
    }

    #[test]
    fn loads_on_one_site_are_spaced_per_chat() {
        let key = |chat: &str| (chat.to_owned(), "pacing.example".to_owned());
        assert!(reserve(&LOADS, key("a"), (1000, 1000)).is_zero());
        let second = reserve(&LOADS, key("a"), (1000, 1000));
        assert!(second > Duration::from_millis(900) && second <= Duration::from_millis(1000), "{second:?}");
        // A third waits behind the second.
        assert!(reserve(&LOADS, key("a"), (1000, 1000)) > Duration::from_millis(1900));
        // Another chat, or another site, doesn't wait.
        assert!(reserve(&LOADS, key("b"), (1000, 1000)).is_zero());
        assert!(site(Some("a"), "about:blank").is_none());
    }

    #[test]
    fn turns_on_a_tab_come_in_order() {
        let first = turn("tab-order");
        let mut second = turn("tab-order");
        let mut third = turn("tab-order");
        let mut waiting = Box::pin(second.wait());
        let waker = futures::task::noop_waker();
        let mut context = std::task::Context::from_waker(&waker);
        assert!(waiting.as_mut().poll(&mut context).is_pending());
        drop(first);
        assert!(waiting.as_mut().poll(&mut context).is_ready());
        drop(waiting);
        let mut after = Box::pin(third.wait());
        assert!(after.as_mut().poll(&mut context).is_pending());
        drop(second);
        assert!(after.as_mut().poll(&mut context).is_ready());
        drop(after);
        drop(third);
        assert!(TURNS.lock().unwrap().as_ref().is_none_or(|t| !t.contains_key("tab-order")));
        let other = turn("tab-other");
        assert!(other.before.is_none());
    }

    #[test]
    fn characters_have_keys_where_the_keyboard_does() {
        assert_eq!(key_for('a').map(|k| k.key), Some("a".into()));
        assert!(key_for('A').is_some_and(|k| k.modifiers.shift && k.key_char.as_deref() == Some("A")));
        assert_eq!(key_for(' ').map(|k| k.key), Some("space".into()));
        assert!(key_for('é').is_none());
    }
}
