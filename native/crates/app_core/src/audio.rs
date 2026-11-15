//! The app's audio control system (docs/audio.md): every sound source, the
//! pane it plays in, each pane's volume and mute, and the app's master
//! volume and mute, shown and changed in the ribbon's Audio panel
//! (`workspace::ribbon::audio`), each pane's ⋯ → Volume, and the keys.
//!
//! Sources are web pages playing media, the Library viewer's player, a
//! feed's podcast episode, notes' audio and video embeds, and a book read
//! aloud. Each view that can make a sound registers itself once
//! ([`register`]) with three plain functions: one lists what it plays now,
//! one plays or pauses one of those (or unmutes its own player), and one
//! applies the [`Mix`] the model works out for it. The registry holds the
//! view weakly, so a closed view drops out by itself.
//!
//! What a source plays at is the master volume × its pane's volume, and it
//! is silent when the master, its pane or the source itself is muted
//! ([`compose`]). Play and pause stay per source.
//!
//! - The master volume and mute are app settings (the browser store's
//!   settings, beside the look's: `audio-master-volume`,
//!   `audio-master-muted`).
//! - A pane's volume and mute are in its saved state (`PaneDescriptor`'s
//!   `audio`, `{"volume": 70, "muted": false}`), so they survive restarts;
//!   the workspace reads and writes them ([`Host`]).
//! - A source's own mute (the Audio panel's mute on one of several sources
//!   in a pane) lasts while the app runs.
//!
//! The chimes (timers, Pomodoro, notifications) aren't listed: they play at
//! the master volume ([`master_now`]).

use gpui_kit::*;

// Playback speed, for the panes whose players have one (a page's media, the
// Library viewer). Each such pane handles these on its own root; ⌃. ⌃, and
// media mode's h l (`Space v`) dispatch them to the focused pane.
actions!(audio, [FasterPlayback, SlowerPlayback, NormalPlayback]);

/// The speeds the speed keys step through (the Library viewer's, Eagle's).
pub const SPEEDS: [f64; 11] = [0.25, 0.5, 0.75, 1., 1.25, 1.5, 1.75, 2., 3., 4., 8.];

/// What a speed key says: "Speed 1.5×", "Normal speed".
pub fn speed_said(rate: f64) -> String {
    if (rate - 1.).abs() < 1e-9 { "Normal speed".to_owned() } else { format!("Speed {}×", (rate * 100.).round() / 100.) }
}
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

/// What kind of source it is (the panel's icon when there's no favicon).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Page,
    Media,
    Podcast,
    Embed,
    ReadAloud,
}

impl Kind {
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Page => "globe",
            Kind::Media => "film",
            Kind::Podcast => "rss",
            Kind::Embed => "music",
            Kind::ReadAloud => "book-audio",
        }
    }
}

// ---- levels ----

/// How far a volume key moves a volume: to the next multiple of 10%.
pub const STEP: u8 = 10;

/// A volume (0–100%) and a mute: the master's or a pane's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    pub volume: u8,
    pub muted: bool,
}

impl Default for Level {
    fn default() -> Self {
        Level { volume: 100, muted: false }
    }
}

impl Level {
    /// A level with `volume` clamped to 0–100.
    pub fn new(volume: i32, muted: bool) -> Level {
        Level { volume: volume.clamp(0, 100) as u8, muted }
    }

    /// The volume as a factor, 0 when muted.
    pub fn gain(self) -> f32 {
        if self.muted { 0. } else { f32::from(self.volume) / 100. }
    }

    /// The next multiple of [`STEP`] up or down; changing the volume
    /// unmutes, as macOS's volume keys do.
    pub fn stepped(self, up: bool) -> Level {
        let (v, s) = (i32::from(self.volume), i32::from(STEP));
        let next = if up { (v / s + 1) * s } else { (v + s - 1) / s * s - s };
        Level::new(next, false)
    }

    pub fn with_volume(self, volume: i32) -> Level {
        Level::new(volume, self.muted)
    }

    pub fn with_muted(self, muted: bool) -> Level {
        Level { muted, ..self }
    }

    pub fn is_default(self) -> bool {
        self == Level::default()
    }

    /// As a pane's saved state keeps it.
    pub fn to_value(self) -> serde_json::Value {
        serde_json::json!({ "volume": self.volume, "muted": self.muted })
    }

    /// From a pane's saved state: a missing or odd value is the default,
    /// a volume out of range is clamped.
    pub fn from_value(value: Option<&serde_json::Value>) -> Level {
        let Some(value) = value else { return Level::default() };
        let volume = value.get("volume").and_then(serde_json::Value::as_f64).filter(|v| v.is_finite()).map_or(100, |v| v.round() as i32);
        let muted = value.get("muted").and_then(serde_json::Value::as_bool).unwrap_or(false);
        Level::new(volume, muted)
    }

    /// "70%", or "Muted".
    pub fn label(self) -> String {
        if self.muted { "Muted".to_owned() } else { format!("{}%", self.volume) }
    }
}

/// What one source plays at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Output {
    /// Master volume × pane volume, 0–1 (mutes aside).
    pub gain: f32,
    pub muted: bool,
}

impl Output {
    pub const FULL: Output = Output { gain: 1., muted: false };

    /// The factor the sound is scaled by: 0 when muted.
    pub fn level(self) -> f32 {
        if self.muted { 0. } else { self.gain }
    }
}

/// What a source plays at: master volume × pane volume, silent when the
/// master, the pane or the source is muted.
pub fn compose(master: Level, pane: Level, source_muted: bool) -> Output {
    Output { gain: f32::from(master.volume) / 100. * f32::from(pane.volume) / 100., muted: master.muted || pane.muted || source_muted }
}

/// What the model asks of one view's sources ([`register`]'s `apply`).
#[derive(Clone, Debug, PartialEq)]
pub struct Mix {
    pub gain: f32,
    pub master_muted: bool,
    pub pane_muted: bool,
    /// The view's own keys of the sources muted on their own.
    pub muted_sources: Vec<String>,
}

impl Mix {
    pub fn new(master: Level, pane: Level, muted_sources: Vec<String>) -> Mix {
        let out = compose(master, pane, false);
        Mix { gain: out.gain, master_muted: master.muted, pane_muted: pane.muted, muted_sources }
    }

    /// What source `key` (the view's own key) plays at.
    pub fn output(&self, key: &str) -> Output {
        Output { gain: self.gain, muted: self.master_muted || self.muted(key) }
    }

    /// Whether `key` is muted by its pane or on its own (not by the
    /// master): a page muted so keeps its place in the panel.
    pub fn muted(&self, key: &str) -> bool {
        self.pane_muted || self.muted_sources.iter().any(|k| k == key)
    }
}

// ---- master, readable off the main thread ----

static MASTER_VOLUME: AtomicU32 = AtomicU32::new(100);
static MASTER_MUTED: AtomicBool = AtomicBool::new(false);

/// The master level as last set, from any thread (the chimes').
pub fn master_now() -> Level {
    Level::new(MASTER_VOLUME.load(Ordering::Relaxed) as i32, MASTER_MUTED.load(Ordering::Relaxed))
}

const MASTER_VOLUME_KEY: &str = "audio-master-volume";
const MASTER_MUTED_KEY: &str = "audio-master-muted";

fn load_master() -> Level {
    let store = crate::app_store::store();
    let volume = store
        .setting(MASTER_VOLUME_KEY)
        .ok()
        .flatten()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .map_or(100, |v| v.round() as i32);
    let muted = store.setting(MASTER_MUTED_KEY).ok().flatten().is_some_and(|v| v == "on");
    Level::new(volume, muted)
}

fn save_master(level: Level) {
    let store = crate::app_store::store();
    for (key, value) in
        [(MASTER_VOLUME_KEY, level.volume.to_string()), (MASTER_MUTED_KEY, if level.muted { "on" } else { "off" }.to_owned())]
    {
        if let Err(error) = store.set_setting(key, &value) {
            log::warn!("audio: {error}");
        }
    }
}

// ---- sources ----

/// One thing making (or able to resume) sound.
#[derive(Clone, Debug)]
pub struct Source {
    /// The owner's own name for it; [`sources`] makes it unique app-wide.
    pub key: String,
    pub kind: Kind,
    pub title: String,
    /// A second line: the site, the file, the feed.
    pub detail: String,
    /// A page's icon (PNG).
    pub favicon: Option<Arc<Vec<u8>>>,
    pub playing: bool,
    /// Muted: by its own player (what the owner reports), and after
    /// [`sources`] also by the model (master, pane or source mute).
    pub muted: bool,
    pub can_mute: bool,
    /// The view that registered it ([`sources`] fills it in), for Show.
    pub owner: Option<EntityId>,
    /// The pane it plays in ([`sources`] fills it in).
    pub pane: Option<PaneKey>,
    /// Muted on its own in the model ([`Target::Source`]).
    pub source_muted: bool,
    /// Muted by its own player, as the owner reported it.
    pub own_muted: bool,
    /// What it plays at ([`sources`] fills it in).
    pub output: Output,
}

impl Source {
    pub fn new(key: impl Into<String>, kind: Kind, title: impl Into<String>, detail: impl Into<String>) -> Self {
        Source {
            key: key.into(),
            kind,
            title: title.into(),
            detail: detail.into(),
            favicon: None,
            playing: false,
            muted: false,
            can_mute: true,
            owner: None,
            pane: None,
            source_muted: false,
            own_muted: false,
            output: Output::FULL,
        }
    }
}

/// A source's play and pause, and unmuting its own player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Play,
    Pause,
    /// The source's own mute ([`control`] keeps it in the model, and an
    /// unmute also clears the owner's own player's mute).
    Mute(bool),
}

/// Where a pane's level lives: a workspace pane by id (saved with the
/// pane), or a view outside any pane (kept while the app runs).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PaneKey {
    Pane(String),
    View(EntityId),
}

/// What a control applies to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Master,
    Pane(PaneKey),
    /// A source by its key from [`sources`]: mute is its own, volume is
    /// its pane's.
    Source(String),
    /// The pane a view plays in (a page's `M`).
    View(EntityId),
}

/// The workspace's side: which pane shows a view, and each pane's saved
/// level. `PaneWorkspace` implements it (`workspace::audio_host`).
pub trait Host {
    /// The pane showing `owner`, if this workspace has it.
    fn pane_of(&self, owner: EntityId, cx: &App) -> Option<String>;
    /// A pane's saved level, if this workspace has the pane.
    fn level(&self, pane: &str) -> Option<Level>;
    /// Sets a pane's level, saving the layout when `save`; false when the
    /// pane isn't here.
    fn set_level(&mut self, pane: &str, level: Level, save: bool) -> bool;
    /// The pane's title, for the panel's group.
    fn title(&self, pane: &str) -> Option<String>;
}

type List = Box<dyn Fn(&App) -> Option<Vec<Source>>>;
type Act = Box<dyn Fn(&str, Control, &mut App) -> bool>;
type Apply = Box<dyn Fn(&Mix, &mut App) -> bool>;
type HostRead<R> = Box<dyn Fn(&dyn Host, &App) -> R>;

struct Provider {
    owner: EntityId,
    list: List,
    act: Act,
    apply: Apply,
    /// The mix last applied, so only changes reach the view.
    applied: RefCell<Option<Mix>>,
}

/// A workspace, held weakly, behind [`Host`].
struct HostEntry {
    read: Box<dyn Fn(&App, &mut dyn FnMut(&dyn Host, &App)) -> bool>,
    write: Box<dyn Fn(&str, Level, bool, &mut App) -> Option<bool>>,
}

#[derive(Default)]
struct Registry {
    providers: Vec<Rc<Provider>>,
    hosts: Vec<Rc<HostEntry>>,
    /// A view's parent view, for views inside a pane's view (the Library
    /// viewer inside the Library).
    parents: HashMap<EntityId, EntityId>,
    /// Sources muted on their own, by their full key.
    source_mutes: HashSet<String>,
    /// Levels of views outside any pane.
    loose: HashMap<EntityId, Level>,
    master: Option<Level>,
    ticking: bool,
}

impl Global for Registry {}

/// Bumped when a level or mute changes (not on reads), so the panel and
/// menus can observe it without seeing every [`sources`] call.
#[derive(Default)]
pub struct Revision(pub u64);

impl Global for Revision {}

fn registry(cx: &mut App) -> &mut Registry {
    cx.default_global::<Registry>()
}

/// How often what plays is matched against the levels again, for sources
/// that came or moved since (registering applies at once too).
const SYNC_EVERY: Duration = Duration::from_secs(1);

fn ensure_ticking(cx: &mut App) {
    if std::mem::replace(&mut registry(cx).ticking, true) {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(SYNC_EVERY).await;
            cx.update(sync);
        }
    })
    .detach();
}

/// Registers the view `cx` updates as a sound source (once; later calls do
/// nothing). `list` says what it plays now; `control` plays or pauses one
/// of those by its key (or unmutes its own player); `apply` takes the mix
/// its sources play at.
pub fn register<T: 'static>(
    cx: &mut Context<T>,
    list: fn(&T, &App) -> Vec<Source>,
    control: fn(&mut T, &str, Control, &mut Context<T>),
    apply: fn(&mut T, &Mix, &mut Context<T>),
) {
    let owner = cx.entity_id();
    if registry(cx).providers.iter().any(|p| p.owner == owner) {
        return;
    }
    let (read, write, mix) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
    let provider = Provider {
        owner,
        list: Box::new(move |cx| read.upgrade().map(|entity| list(entity.read(cx), cx))),
        act: Box::new(move |key, value, cx| write.update(cx, |this, cx| control(this, key, value, cx)).is_ok()),
        apply: Box::new(move |m, cx| mix.update(cx, |this, cx| apply(this, m, cx)).is_ok()),
        applied: RefCell::new(None),
    };
    registry(cx).providers.push(Rc::new(provider));
    ensure_ticking(cx);
    // Once the view is in its pane (the workspace adds it in this update).
    cx.defer(sync);
}

/// A view inside another view: its sources play in the parent's pane.
pub fn nest(child: EntityId, parent: EntityId, cx: &mut App) {
    registry(cx).parents.insert(child, parent);
}

/// Registers a workspace as a [`Host`] (once per workspace).
pub fn add_host<T: Host + 'static>(entity: &Entity<T>, cx: &mut App) {
    let (read, write) = (entity.downgrade(), entity.downgrade());
    let entry = HostEntry {
        read: Box::new(move |cx, f| match read.upgrade() {
            Some(entity) => {
                f(entity.read(cx), cx);
                true
            }
            None => false,
        }),
        write: Box::new(move |pane, level, save, cx| {
            write
                .update(cx, |host, cx| {
                    let saved = host.set_level(pane, level, save);
                    cx.notify();
                    saved
                })
                .ok()
        }),
    };
    registry(cx).hosts.push(Rc::new(entry));
    // The saved master, for the chimes as well (`master_now`).
    master(cx);
    ensure_ticking(cx);
}

/// Asks every live workspace `f`, returning the first answer.
fn ask_hosts<R>(cx: &mut App, f: HostRead<Option<R>>) -> Option<R> {
    let hosts = registry(cx).hosts.clone();
    let mut answer = None;
    let mut gone = false;
    for host in &hosts {
        if answer.is_some() {
            break;
        }
        let alive = (host.read)(cx, &mut |h, cx| answer = f(h, cx));
        gone |= !alive;
    }
    if gone {
        let live: Vec<Rc<HostEntry>> = hosts.into_iter().filter(|h| (h.read)(cx, &mut |_, _| {})).collect();
        registry(cx).hosts = live;
    }
    answer
}

/// The pane a view plays in: its own, or its parent's.
pub fn pane_of(owner: EntityId, cx: &mut App) -> PaneKey {
    let mut view = owner;
    for _ in 0..4 {
        if let Some(pane) = ask_hosts(cx, Box::new(move |h, cx| h.pane_of(view, cx))) {
            return PaneKey::Pane(pane);
        }
        match registry(cx).parents.get(&view) {
            Some(parent) => view = *parent,
            None => break,
        }
    }
    PaneKey::View(owner)
}

/// The master level.
pub fn master(cx: &mut App) -> Level {
    let registry = registry(cx);
    *registry.master.get_or_insert_with(|| {
        let level = load_master();
        MASTER_VOLUME.store(u32::from(level.volume), Ordering::Relaxed);
        MASTER_MUTED.store(level.muted, Ordering::Relaxed);
        level
    })
}

/// A pane's level (the default for a pane that has none saved).
pub fn pane_level(pane: &PaneKey, cx: &mut App) -> Level {
    match pane {
        PaneKey::Pane(id) => {
            let id = id.clone();
            ask_hosts(cx, Box::new(move |h, _| h.level(&id))).unwrap_or_default()
        }
        PaneKey::View(view) => registry(cx).loose.get(view).copied().unwrap_or_default(),
    }
}

/// A pane's title, for the panel's group header.
pub fn pane_title(pane: &PaneKey, cx: &mut App) -> Option<String> {
    match pane {
        PaneKey::Pane(id) => {
            let id = id.clone();
            ask_hosts(cx, Box::new(move |h, _| h.title(&id)))
        }
        PaneKey::View(_) => None,
    }
}

/// Whether any registered view plays in `pane` (⋯ → Volume shows then).
pub fn pane_has_sources(pane: &str, cx: &mut App) -> bool {
    let owners: Vec<EntityId> = registry(cx).providers.iter().map(|p| p.owner).collect();
    owners.into_iter().any(|owner| pane_of(owner, cx) == PaneKey::Pane(pane.to_owned()))
}

fn bump(cx: &mut App) {
    cx.default_global::<Revision>().0 += 1;
}

/// Sets the master level; `save` writes it to the settings (a slider saves
/// once released).
pub fn set_master(level: Level, save: bool, cx: &mut App) {
    master(cx);
    registry(cx).master = Some(level);
    MASTER_VOLUME.store(u32::from(level.volume), Ordering::Relaxed);
    MASTER_MUTED.store(level.muted, Ordering::Relaxed);
    if save {
        save_master(level);
    }
    log::info!("audio: master {}", level.label());
    sync(cx);
    bump(cx);
}

/// Sets a pane's level, saved with the pane when `save` (a slider saves
/// once released).
pub fn set_pane_level(pane: &PaneKey, level: Level, save: bool, cx: &mut App) {
    match pane {
        PaneKey::Pane(id) => {
            let hosts = registry(cx).hosts.clone();
            let saved = hosts.iter().any(|h| (h.write)(id, level, save, cx) == Some(true));
            if !saved {
                log::warn!("audio: no pane {id} for its volume");
            }
        }
        PaneKey::View(view) => {
            registry(cx).loose.insert(*view, level);
        }
    }
    log::info!("audio: pane {pane:?} {}", level.label());
    sync(cx);
    bump(cx);
}

/// The level a target shows: the master's, a pane's, or a source's pane's
/// with the source's own mute.
pub fn level(target: &Target, cx: &mut App) -> Level {
    match target {
        Target::Master => master(cx),
        Target::Pane(pane) => pane_level(pane, cx),
        Target::View(view) => {
            let pane = pane_of(*view, cx);
            pane_level(&pane, cx)
        }
        Target::Source(key) => {
            let muted = registry(cx).source_mutes.contains(key);
            let pane = source_pane(key, cx);
            let level = pane.map(|p| pane_level(&p, cx)).unwrap_or_default();
            level.with_muted(muted)
        }
    }
}

fn source_pane(key: &str, cx: &mut App) -> Option<PaneKey> {
    let owner = provider_of(key, cx)?.owner;
    Some(pane_of(owner, cx))
}

fn target_pane(target: &Target, cx: &mut App) -> Option<PaneKey> {
    match target {
        Target::Master => None,
        Target::Pane(pane) => Some(pane.clone()),
        Target::View(view) => Some(pane_of(*view, cx)),
        Target::Source(key) => source_pane(key, cx),
    }
}

/// Sets a target's volume (a source's is its pane's); `save` writes it
/// (a slider saves once released).
pub fn set_volume(target: &Target, volume: i32, save: bool, cx: &mut App) -> Level {
    if *target == Target::Master {
        let level = master(cx).with_volume(volume);
        set_master(level, save, cx);
        return level;
    }
    let Some(pane) = target_pane(target, cx) else { return Level::default() };
    let level = pane_level(&pane, cx).with_volume(volume);
    set_pane_level(&pane, level, save, cx);
    level
}

/// Mutes or unmutes a target; a source's mute is its own.
pub fn set_muted(target: &Target, muted: bool, cx: &mut App) -> Level {
    match target {
        Target::Master => {
            let level = master(cx).with_muted(muted);
            set_master(level, true, cx);
            level
        }
        Target::Source(key) => {
            control(key, Control::Mute(muted), cx);
            level(target, cx)
        }
        _ => {
            let Some(pane) = target_pane(target, cx) else { return Level::default() };
            let level = pane_level(&pane, cx).with_muted(muted);
            set_pane_level(&pane, level, true, cx);
            level
        }
    }
}

/// Mutes a target if it isn't, else unmutes it.
pub fn toggle_mute(target: &Target, cx: &mut App) -> Level {
    let muted = level(target, cx).muted;
    set_muted(target, !muted, cx)
}

/// A volume key: the next multiple of 10% up or down (unmuting).
pub fn step(target: &Target, up: bool, cx: &mut App) -> Level {
    let next = level(target, cx).stepped(up);
    match target {
        Target::Master => set_master(next, true, cx),
        _ => {
            if let Some(pane) = target_pane(target, cx) {
                let level = pane_level(&pane, cx);
                set_pane_level(&pane, level.with_volume(i32::from(next.volume)).with_muted(false), true, cx);
            }
        }
    }
    level(target, cx)
}

/// Plays or pauses a target: one source, every source in a pane, or all.
pub fn play(target: &Target, playing: bool, cx: &mut App) {
    let control_of = if playing { Control::Play } else { Control::Pause };
    let pane = target_pane(target, cx);
    let keys: Vec<String> = match target {
        Target::Source(key) => vec![key.clone()],
        Target::Master => sources(cx).into_iter().filter(|s| s.playing != playing).map(|s| s.key).collect(),
        _ => sources(cx).into_iter().filter(|s| s.playing != playing && s.pane == pane).map(|s| s.key).collect(),
    };
    for key in keys {
        control(&key, control_of, cx);
    }
}

/// Separates the owner from its own key in [`Source::key`].
const SEPARATOR: char = '/';

fn full_key(owner: EntityId, key: &str) -> String {
    format!("{}{SEPARATOR}{key}", owner.as_u64())
}

/// Everything that is playing (or was paused here), oldest view first,
/// with its pane and what it plays at. Closed views are forgotten.
pub fn sources(cx: &mut App) -> Vec<Source> {
    let providers = registry(cx).providers.clone();
    let master = master(cx);
    let mut out = Vec::new();
    let mut gone = Vec::new();
    for provider in &providers {
        match (provider.list)(cx) {
            Some(list) => {
                if list.is_empty() {
                    continue;
                }
                let pane = pane_of(provider.owner, cx);
                let level = pane_level(&pane, cx);
                for mut source in list {
                    let key = full_key(provider.owner, &source.key);
                    source.source_muted = registry(cx).source_mutes.contains(&key);
                    source.output = compose(master, level, source.source_muted);
                    source.own_muted = source.muted;
                    source.muted |= source.output.muted;
                    source.key = key;
                    source.owner = Some(provider.owner);
                    source.pane = Some(pane.clone());
                    out.push(source);
                }
            }
            None => gone.push(provider.owner),
        }
    }
    if !gone.is_empty() {
        let registry = registry(cx);
        registry.providers.retain(|p| !gone.contains(&p.owner));
        registry.source_mutes.retain(|k| !gone.iter().any(|g| k.starts_with(&full_key(*g, ""))));
        registry.loose.retain(|v, _| !gone.contains(v));
    }
    out
}

fn provider_of(key: &str, cx: &mut App) -> Option<Rc<Provider>> {
    let (owner, _) = key.split_once(SEPARATOR)?;
    registry(cx).providers.iter().find(|p| p.owner.as_u64().to_string() == owner).cloned()
}

/// Acts on a source by its key from [`sources`]. Play and pause go to its
/// owner; a mute is the source's own in the model (an unmute also clears
/// the owner's own player's mute).
pub fn control(key: &str, value: Control, cx: &mut App) {
    let Some((_, inner)) = key.split_once(SEPARATOR) else { return };
    let Some(provider) = provider_of(key, cx) else { return };
    log::info!("audio: {value:?} {key}");
    if let Control::Mute(on) = value {
        let mutes = &mut registry(cx).source_mutes;
        if on {
            mutes.insert(key.to_owned());
        } else {
            mutes.remove(key);
        }
        sync(cx);
        bump(cx);
        if on {
            return;
        }
    }
    (provider.act)(inner, value, cx);
}

/// Applies the levels to every registered view whose mix changed.
pub fn sync(cx: &mut App) {
    let providers = registry(cx).providers.clone();
    let master = master(cx);
    let mut gone = Vec::new();
    for provider in &providers {
        let pane = pane_of(provider.owner, cx);
        let level = pane_level(&pane, cx);
        let prefix = full_key(provider.owner, "");
        let mut muted: Vec<String> = registry(cx).source_mutes.iter().filter_map(|k| k.strip_prefix(&prefix)).map(str::to_owned).collect();
        muted.sort();
        let mix = Mix::new(master, level, muted);
        if provider.applied.borrow().as_ref() == Some(&mix) {
            continue;
        }
        if (provider.apply)(&mix, cx) {
            *provider.applied.borrow_mut() = Some(mix);
        } else {
            gone.push(provider.owner);
        }
    }
    if !gone.is_empty() {
        registry(cx).providers.retain(|p| !gone.contains(&p.owner));
    }
}

/// Applies the levels to `owner` again once the current update ends: a
/// player it made since its last mix (the mix is applied deferred, as the
/// workspace may be mid-update when a player starts).
pub fn reapply(owner: EntityId, cx: &mut App) {
    if let Some(provider) = registry(cx).providers.iter().find(|p| p.owner == owner) {
        *provider.applied.borrow_mut() = None;
    }
    cx.defer(sync);
}

#[cfg(test)]
mod tests {
    use super::{Level, Mix, Output, compose};

    #[test]
    fn a_source_plays_at_master_times_pane_and_either_mute_silences_it() {
        let out = compose(Level::new(50, false), Level::new(40, false), false);
        assert!((out.gain - 0.2).abs() < 1e-6, "{out:?}");
        assert!(!out.muted);
        assert!((out.level() - 0.2).abs() < 1e-6);
        assert!(compose(Level::new(50, true), Level::new(40, false), false).muted);
        assert!(compose(Level::new(50, false), Level::new(40, true), false).muted);
        assert!(compose(Level::default(), Level::default(), true).muted);
        assert_eq!(compose(Level::new(80, true), Level::default(), false).level(), 0.);
        assert_eq!(compose(Level::default(), Level::default(), false), Output::FULL);
        // The mix: a pane's or a source's mute keeps a page listed; the master's doesn't.
        let mix = Mix::new(Level::new(100, true), Level::new(70, false), vec!["b".into()]);
        assert!(mix.output("a").muted && !mix.muted("a"));
        assert!(mix.muted("b"));
        assert!((mix.output("a").gain - 0.7).abs() < 1e-6);
    }

    #[test]
    fn volumes_are_clamped_and_step_by_ten_percent() {
        assert_eq!(Level::new(140, false).volume, 100);
        assert_eq!(Level::new(-5, false).volume, 0);
        assert_eq!(Level::new(73, false).stepped(true).volume, 80);
        assert_eq!(Level::new(73, false).stepped(false).volume, 70);
        assert_eq!(Level::new(70, false).stepped(false).volume, 60);
        assert_eq!(Level::new(70, false).stepped(true).volume, 80);
        assert_eq!(Level::new(100, false).stepped(true).volume, 100);
        assert_eq!(Level::new(0, false).stepped(false).volume, 0);
        assert_eq!(Level::new(5, false).stepped(false).volume, 0);
        // A volume key unmutes, as macOS's do.
        assert!(!Level::new(50, true).stepped(true).muted);
        assert_eq!(Level::new(50, false).label(), "50%");
        assert_eq!(Level::new(50, true).label(), "Muted");
    }

    #[test]
    fn a_panes_level_round_trips_through_its_saved_state() {
        for level in [Level::default(), Level::new(70, false), Level::new(0, true), Level::new(100, true)] {
            let mut state = serde_json::Map::new();
            state.insert("audio".into(), level.to_value());
            let text = serde_json::to_string(&state).unwrap();
            let read: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&text).unwrap();
            assert_eq!(Level::from_value(read.get("audio")), level, "{text}");
        }
        // Missing, odd and out-of-range values.
        assert_eq!(Level::from_value(None), Level::default());
        assert_eq!(Level::from_value(Some(&serde_json::json!("loud"))), Level::default());
        assert_eq!(Level::from_value(Some(&serde_json::json!({ "volume": 250 }))), Level::new(100, false));
        assert_eq!(Level::from_value(Some(&serde_json::json!({ "volume": -3, "muted": true }))), Level::new(0, true));
        assert_eq!(Level::from_value(Some(&serde_json::json!({ "volume": 42.6 }))), Level::new(43, false));
    }
}

#[derive(Clone, Copy)]
pub enum Key {
    Step(bool),
    Mute,
}

/// Runs a volume key on `target` once the update in progress ends (the
/// model reads the workspace and applies to the views), and says the result.
pub fn volume_key(target: Target, key: Key, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| {
        let level = match key {
            Key::Step(up) => step(&target, up, cx),
            Key::Mute => toggle_mute(&target, cx),
        };
        crate::vim_layer::say(&said(&target, key, level), window, cx);
    });
}

/// What a volume key says: "Volume 70%", "Muted", "Master volume 40%",
/// "All audio muted".
pub fn said(target: &Target, key: Key, level: Level) -> String {
    let master = *target == Target::Master;
    match key {
        Key::Step(_) => format!("{} {}%", if master { "Master volume" } else { "Volume" }, level.volume),
        Key::Mute => match (master, level.muted) {
            (true, true) => "All audio muted".to_owned(),
            (true, false) => "All audio unmuted".to_owned(),
            (false, true) => "Muted".to_owned(),
            (false, false) => "Unmuted".to_owned(),
        },
    }
}
