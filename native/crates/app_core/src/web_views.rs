//! Live web pages inside other views (a notebook's JavaScript outputs),
//! made by the browser applet when the app has one (`set_factory`, from the
//! browser's `web_view`). Without a browser, [`open`] gives none and the
//! caller says so.

use gpui_kit::*;
use std::rc::Rc;

/// A live page drawn as part of a view.
pub trait WebPage {
    /// The page's document height in points, once it reported one.
    fn content_height(&self, cx: &App) -> Option<f32>;
    /// Whether a frame has arrived.
    fn has_frame(&self, cx: &App) -> bool;
    /// The view to draw.
    fn view(&self) -> AnyView;
}

type Factory = fn(String, &mut App) -> Rc<dyn WebPage>;

#[derive(Default)]
struct Factories(Option<Factory>);

impl Global for Factories {}

pub fn set_factory(factory: Factory, cx: &mut App) {
    cx.set_global(Factories(Some(factory)));
}

/// A live page at `url`, if the app has a browser.
pub fn open(url: String, cx: &mut App) -> Option<Rc<dyn WebPage>> {
    let factory = cx.try_global::<Factories>().and_then(|f| f.0)?;
    Some(factory(url, cx))
}

/// A page read for the chat (`read_tab`): its title and address, its
/// readable content as Markdown, and the selection's, if any.
#[derive(Clone, Debug, Default)]
pub struct PageText {
    pub title: String,
    pub url: String,
    pub markdown: String,
    pub selection: Option<String>,
}

/// A site's icon as an open page shows it now, by host (the browser's,
/// registered at startup); none without a browser.
static SITE_ICONS: std::sync::OnceLock<fn(&str) -> Option<std::sync::Arc<Image>>> = std::sync::OnceLock::new();

pub fn set_live_site_icons(icons: fn(&str) -> Option<std::sync::Arc<Image>>) {
    let _ = SITE_ICONS.set(icons);
}

pub fn live_site_icon(host: &str) -> Option<std::sync::Arc<Image>> {
    SITE_ICONS.get().and_then(|icons| icons(host))
}
