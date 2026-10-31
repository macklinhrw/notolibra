//! The app's sound sources, for the ribbon's Audio panel
//! (`workspace::ribbon::audio`): web pages playing media, the Library
//! viewer's player, a feed's podcast episode, notes' audio and video embeds,
//! and a book read aloud.
//!
//! Each view that can make a sound registers itself once ([`register`]),
//! with two plain functions: one lists what it is playing now, the other
//! pauses, resumes, mutes or unmutes one of those. The registry holds the
//! view weakly, so a closed view drops out by itself. Nothing is pushed:
//! the panel asks for the list while it is open.

use gpui_kit::*;
use std::rc::Rc;
use std::sync::Arc;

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
    pub muted: bool,
    pub can_mute: bool,
    /// The view that registered it ([`sources`] fills it in), for Show.
    pub owner: Option<EntityId>,
}

impl Source {
    pub fn new(key: impl Into<String>, kind: Kind, title: impl Into<String>, detail: impl Into<String>) -> Self {
        Source { key: key.into(), kind, title: title.into(), detail: detail.into(), favicon: None, playing: false, muted: false, can_mute: true, owner: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Play,
    Pause,
    Mute(bool),
}

type List = Box<dyn Fn(&App) -> Option<Vec<Source>>>;
type Act = Box<dyn Fn(&str, Control, &mut App) -> bool>;

struct Provider {
    owner: EntityId,
    list: List,
    act: Act,
}

#[derive(Default)]
struct Registry {
    providers: Vec<Rc<Provider>>,
}

impl Global for Registry {}

/// Registers the view `cx` updates as a sound source (once; later calls do
/// nothing). `list` says what it plays now; `control` acts on one of those
/// by its key.
pub fn register<T: 'static>(cx: &mut Context<T>, list: fn(&T, &App) -> Vec<Source>, control: fn(&mut T, &str, Control, &mut Context<T>)) {
    let owner = cx.entity_id();
    if cx.default_global::<Registry>().providers.iter().any(|p| p.owner == owner) {
        return;
    }
    let (read, write) = (cx.weak_entity(), cx.weak_entity());
    let provider = Provider {
        owner,
        list: Box::new(move |cx| read.upgrade().map(|entity| list(entity.read(cx), cx))),
        act: Box::new(move |key, value, cx| write.update(cx, |this, cx| control(this, key, value, cx)).is_ok()),
    };
    cx.default_global::<Registry>().providers.push(Rc::new(provider));
}

/// Separates the owner from its own key in [`Source::key`].
const SEPARATOR: char = '/';

/// Everything that is playing (or was paused here), oldest view first.
/// Closed views are forgotten.
pub fn sources(cx: &mut App) -> Vec<Source> {
    let providers = cx.default_global::<Registry>().providers.clone();
    let mut out = Vec::new();
    let mut gone = Vec::new();
    for provider in &providers {
        match (provider.list)(cx) {
            Some(list) => out.extend(list.into_iter().map(|mut source| {
                source.key = format!("{}{SEPARATOR}{}", provider.owner.as_u64(), source.key);
                source.owner = Some(provider.owner);
                source
            })),
            None => gone.push(provider.owner),
        }
    }
    if !gone.is_empty() {
        cx.default_global::<Registry>().providers.retain(|p| !gone.contains(&p.owner));
    }
    out
}

/// Acts on a source by its key from [`sources`].
pub fn control(key: &str, value: Control, cx: &mut App) {
    let Some((owner, inner)) = key.split_once(SEPARATOR) else { return };
    let Some(provider) = cx.default_global::<Registry>().providers.iter().find(|p| p.owner.as_u64().to_string() == owner).cloned() else { return };
    log::info!("audio: {value:?} {key}");
    (provider.act)(inner, value, cx);
}
