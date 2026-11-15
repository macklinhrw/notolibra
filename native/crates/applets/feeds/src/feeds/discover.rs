//! Discover (`src/feeds/Discover.tsx`, docs/feeds.md "Discover"): the
//! built-in collection by topic; words searched in the collection, Feedly's
//! public feed search and Apple Podcasts together; a web address's feeds
//! (advertised, then the usual places) or its page to follow; each result
//! with its site, followers or episodes, last update or "No posts since …",
//! Latest posts fetched live, and Follow into the folder typed under Add to
//! folder. Import OPML… brings another reader's subscriptions with their
//! folders.

use super::images::Images;
use super::store::Feeds;
use super::{FeedsEvent, compact, host, month_year, short_day, updated_label};
use ::feeds::directory::{DIRECTORY, Entry, TOPICS};
use ::feeds::service::{Candidate, Preview, SearchResult, Source};
use ::ui::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

/// Six months without a post is inactive.
const INACTIVE_AFTER_MS: i64 = 182 * 86_400_000;

#[derive(Clone)]
enum PreviewState {
    Loading,
    Loaded(Preview),
    Failed(String),
}

#[derive(Clone, Default)]
struct Card {
    preview: Option<PreviewState>,
    expanded: bool,
    busy: bool,
    error: Option<String>,
}

struct Online {
    query: String,
    results: Vec<SearchResult>,
    error: Option<String>,
    busy: bool,
}

#[derive(Default)]
struct Import {
    busy: bool,
    error: Option<String>,
    done: Option<usize>,
}

pub struct Discover {
    feeds: Entity<Feeds>,
    images: Entity<Images>,
    pub query: Entity<InputState>,
    pub folder: Entity<InputState>,
    topic: &'static str,
    online: Option<Online>,
    serial: u64,
    cards: HashMap<String, Card>,
    import: Import,
    folder_open: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<FeedsEvent> for Discover {}

/// What `Discover` tells the pane besides links.
#[derive(Clone, Debug)]
pub enum DiscoverEvent {
    /// Following shows that feed.
    OpenFeed(String),
}

impl EventEmitter<DiscoverEvent> for Discover {}

static ADDRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w-]+(\.[\w-]+)+(/\S*)?$").unwrap());

/// `looksLikeAddress`: a web address rather than words.
pub fn looks_like_address(query: &str) -> bool {
    let lower = query.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || !query.chars().any(char::is_whitespace) && ADDRESS.is_match(query)
}

fn from_entry(entry: &Entry) -> SearchResult {
    let mut result = SearchResult::new(entry.url, entry.title, Source::Directory);
    result.site = Some(entry.site.into());
    result.description = Some(entry.description.into());
    result.page = entry.page;
    result.podcast = entry.podcast;
    result
}

impl Discover {
    pub fn new(feeds: Entity<Feeds>, window: &mut Window, cx: &mut Context<Self>) -> Discover {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Paul Graham, machine learning, simonwillison.net…"));
        let folder = cx.new(|cx| InputState::new(window, cx).placeholder("No folder"));
        let subscriptions = vec![
            cx.subscribe_in(&query, window, |this: &mut Self, _, event: &InputEvent, _, cx| {
                if let InputEvent::Change = event {
                    this.search(cx);
                }
            }),
            cx.subscribe_in(&folder, window, |this: &mut Self, _, event: &InputEvent, _, cx| match event {
                InputEvent::Focus | InputEvent::Change => {
                    this.folder_open = true;
                    cx.notify();
                }
                InputEvent::Blur | InputEvent::PressEnter { .. } => {
                    this.folder_open = false;
                    cx.notify();
                }
            }),
            cx.observe(&feeds, |_, _, cx| cx.notify()),
        ];
        let images = Images::get(cx);
        let watch = cx.observe(&images, |_, _, cx| cx.notify());
        let mut subscriptions = subscriptions;
        subscriptions.push(watch);
        Discover {
            feeds,
            images,
            query,
            folder,
            topic: TOPICS[0],
            online: None,
            serial: 0,
            cards: HashMap::new(),
            import: Import::default(),
            folder_open: false,
            _subscriptions: subscriptions,
        }
    }

    fn term(&self, cx: &App) -> String {
        trimmed(&self.query.read(cx).value())
    }

    /// Focuses the search field (`input.current?.focus()` on opening).
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.query.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Whether one of the fields has the keyboard (the applet's keys stay out).
    pub fn typing(&self, window: &Window, cx: &App) -> bool {
        self.query.read(cx).focus_handle(cx).is_focused(window) || self.folder.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Types a query, for verification runs.
    pub fn set_query_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.query.update(cx, |input, cx| input.set_value(text.to_owned(), window, cx));
        self.search(cx);
    }

    pub fn set_topic_for_test(&mut self, topic: &'static str, cx: &mut Context<Self>) {
        self.topic = topic;
        cx.notify();
    }

    /// The results shown: titles, with whether each is followed.
    pub fn results_for_test(&self, cx: &App) -> Vec<(SearchResult, bool)> {
        let subscribed: HashSet<String> = self.feeds.read(cx).parsed.subscriptions.iter().map(|s| s.url.clone()).collect();
        let shown = if self.term(cx).chars().count() >= 2 {
            self.results(cx)
        } else {
            DIRECTORY.iter().filter(|e| e.topic == self.topic).map(from_entry).collect()
        };
        shown
            .into_iter()
            .map(|r| {
                let followed = subscribed.contains(&r.url);
                (r, followed)
            })
            .collect()
    }

    pub fn busy_for_test(&self) -> bool {
        self.online.as_ref().is_some_and(|o| o.busy)
    }

    pub fn preview_for_test(&self, result: &SearchResult) -> Option<Result<Vec<String>, String>> {
        match self.cards.get(&card_key(result))?.preview.as_ref()? {
            PreviewState::Loaded(preview) => Some(Ok(preview.items.iter().map(|i| i.title.clone()).collect())),
            PreviewState::Failed(error) => Some(Err(error.clone())),
            PreviewState::Loading => None,
        }
    }

    pub fn import_for_test(&self) -> (Option<usize>, Option<String>) {
        (self.import.done, self.import.error.clone())
    }

    /// Search as you type, after a pause; only the latest answer counts.
    fn search(&mut self, cx: &mut Context<Self>) {
        let term = self.term(cx);
        if term.chars().count() < 2 {
            self.online = None;
            cx.notify();
            return;
        }
        self.serial += 1;
        let serial = self.serial;
        let kept = self.online.as_ref().filter(|o| o.query == term).map(|o| o.results.clone()).unwrap_or_default();
        self.online = Some(Online { query: term.clone(), results: kept, error: None, busy: true });
        cx.notify();
        let address = looks_like_address(&term);
        let Some(service) = self.feeds.read(cx).service.clone() else { return };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(if address { 500 } else { 350 })).await;
            if this.read_with(cx, |this, _| this.serial != serial).unwrap_or(true) {
                return;
            }
            let lookup = term.clone();
            let answer = cx
                .background_executor()
                .spawn(async move {
                    if address {
                        service.discover(&lookup).map(|found| {
                            found
                                .into_iter()
                                .map(|candidate: Candidate| {
                                    let mut result = SearchResult::new(&candidate.url, &candidate.title, Source::Site);
                                    result.updated = candidate.updated;
                                    if candidate.page {
                                        result.page = true;
                                        result.site = Some(candidate.url.clone());
                                    }
                                    result
                                })
                                .collect::<Vec<_>>()
                        })
                    } else {
                        service.search(&lookup)
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.serial != serial {
                    return;
                }
                this.online = Some(match answer {
                    Ok(results) => Online { query: term, results, error: None, busy: false },
                    Err(error) => Online { query: term, results: Vec::new(), error: Some(error), busy: false },
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// The collection's entries for the query, then the services' results.
    fn results(&self, cx: &App) -> Vec<SearchResult> {
        let term = self.term(cx);
        let local: Vec<SearchResult> = if looks_like_address(&term) {
            let typed = if term.to_ascii_lowercase().starts_with("http") { term.clone() } else { format!("https://{term}") };
            let wanted = host(Some(&typed));
            DIRECTORY.iter().filter(|e| [e.site, e.url].iter().any(|u| host(Some(u)) == wanted)).map(from_entry).collect()
        } else {
            ::feeds::directory::search(&term).into_iter().map(from_entry).collect()
        };
        let known: HashSet<String> = local.iter().map(|r| r.url.clone()).collect();
        let online = self.online.as_ref().map(|o| o.results.clone()).unwrap_or_default();
        local.into_iter().chain(online.into_iter().filter(|r| !known.contains(&r.url))).collect()
    }

    fn toggle_preview(&mut self, result: &SearchResult, cx: &mut Context<Self>) {
        let key = card_key(result);
        let card = self.cards.entry(key.clone()).or_default();
        card.expanded = !card.expanded;
        if card.expanded && card.preview.is_none() {
            card.preview = Some(PreviewState::Loading);
            let url = result.url.clone();
            Feeds::with_service(
                &self.feeds,
                move |service| service.preview(&url),
                move |this: &mut Discover, answer, cx| {
                    this.cards.entry(key).or_default().preview = Some(match answer {
                        Ok(preview) => PreviewState::Loaded(preview),
                        Err(error) => PreviewState::Failed(error),
                    });
                    cx.notify();
                },
                cx,
            );
        }
        cx.notify();
    }

    /// Opens a result's preview, for verification runs.
    pub fn toggle_preview_for_test(&mut self, result: &SearchResult, cx: &mut Context<Self>) {
        self.toggle_preview(result, cx);
    }

    /// Follow: the result into the Subscriptions note, in the folder typed.
    pub fn follow(&mut self, result: &SearchResult, cx: &mut Context<Self>) {
        let folder = trimmed(&self.folder.read(cx).value());
        let key = card_key(result);
        let feeds = self.feeds.clone();
        let entry = (result.title.clone(), result.url.clone(), folder);
        let outcome = feeds.update(cx, |feeds, cx| feeds.add(&[entry], cx));
        let card = self.cards.entry(key).or_default();
        card.busy = false;
        card.error = outcome.err();
        cx.notify();
    }

    /// Import OPML…: another reader's subscriptions, with their folders.
    fn import_opml(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.import = Import { busy: true, ..Default::default() };
        cx.notify();
        let chosen = super::TEST_OPML.lock().unwrap().take();
        let paths = match chosen {
            Some(path) => {
                let (tx, rx) = futures::channel::oneshot::channel();
                let _ = tx.send(Ok(Some(vec![path])));
                rx
            }
            None => {
                cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Import".into()) })
            }
        };
        let _ = window;
        cx.spawn(async move |this, cx| {
            let chosen = paths.await.ok().and_then(Result::ok).flatten().and_then(|paths| paths.into_iter().next());
            let Some(path) = chosen else {
                let _ = this.update(cx, |this, cx| {
                    this.import = Import::default();
                    cx.notify();
                });
                return;
            };
            let read = cx
                .background_executor()
                .spawn(async move {
                    std::fs::read_to_string(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|text| ::feeds::parse::parse_opml(&text).map_err(|e| e.0))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.import = match read {
                    Err(error) => Import { error: Some(error), ..Default::default() },
                    Ok(list) if list.is_empty() => Import { error: Some("That file lists no feeds.".into()), ..Default::default() },
                    Ok(list) => {
                        let entries: Vec<(String, String, String)> =
                            list.iter().map(|f| (f.title.clone(), f.url.clone(), f.folder.clone())).collect();
                        match this.feeds.update(cx, |feeds, cx| feeds.add(&entries, cx)) {
                            Ok(()) => Import { done: Some(list.len()), ..Default::default() },
                            Err(error) => Import { error: Some(error), ..Default::default() },
                        }
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Import OPML…, for verification runs (with [`super::TEST_OPML`] set).
    pub fn import_for_test_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.import_opml(window, cx);
    }

    fn card(&mut self, result: &SearchResult, subscribed: bool, now: i64, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let key = card_key(result);
        let state = self.cards.get(&key).cloned().unwrap_or_default();
        let loaded = match &state.preview {
            Some(PreviewState::Loaded(preview)) => Some(preview.clone()),
            _ => None,
        };
        let updated = result.updated.or(loaded.as_ref().and_then(|p| p.updated));
        let inactive = result.dormant || updated.is_some_and(|u| now - u > INACTIVE_AFTER_MS);
        let site = result.site.clone().or(loaded.as_ref().and_then(|p| p.link.clone()));
        let mut meta = vec![host(Some(site.as_deref().unwrap_or(&result.url)))];
        if let Some(subscribers) = result.subscribers {
            meta.push(format!("{} followers", compact(subscribers)));
        }
        if let Some(episodes) = result.episodes {
            meta.push(format!("{episodes} episodes"));
        }
        if let (Some(updated), false) = (updated, inactive) {
            meta.push(updated_label(updated, now));
        }
        let fallback = if result.page {
            "globe"
        } else if result.podcast {
            "headphones"
        } else {
            "rss"
        };
        let icon_image = result.icon.as_ref().and_then(|url| self.images.update(cx, |images, cx| images.image(url, 80, cx)));
        let icon =
            div().flex_none().size(px(40.)).rounded(px(9.)).overflow_hidden().bg(pal.hover).flex().items_center().justify_center().map(
                |d| match icon_image {
                    Some(image) => d.child(img(ImageSource::Render(image)).size_full().object_fit(ObjectFit::Cover)),
                    None => d.child(::ui::Icon::new(fallback).size(::ui::IconSize::Lg).color(pal.muted_foreground)),
                },
            );
        let badge = |text: String, inactive: bool| {
            let base = div().px(px(7.)).py(px(1.)).rounded(px(9.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD);
            if inactive {
                base.bg(pal.warning.opacity(0.10)).border_1().border_color(pal.warning.opacity(0.55)).text_color(pal.foreground)
            } else {
                base.bg(pal.hover.opacity(0.6)).text_color(pal.muted_foreground)
            }
            .child(text)
        };
        let mut title = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(div().min_w_0().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(result.title.clone()));
        if result.podcast {
            title = title.child(badge("Podcast".into(), false));
        }
        if result.page {
            title = title.child(
                div()
                    .id(SharedString::from(format!("page-{key}")))
                    .tooltip(::ui::tip("This site has no feed. Its page is checked for new links, which arrive as articles."))
                    .child(badge("Follows page".into(), false)),
            );
        }
        if inactive {
            title = title.child(badge(updated.map_or("Inactive".into(), |u| format!("No posts since {}", month_year(u))), true));
        }
        let toggle_result = result.clone();
        let preview_toggle = div()
            .id(SharedString::from(format!("preview-{key}")))
            .flex()
            .items_center()
            .gap(px(4.))
            .mt(px(2.))
            .pr(px(6.))
            .py(px(2.))
            .rounded(px(5.))
            .text_size(px(12.))
            .text_color(pal.muted_foreground)
            .cursor_pointer()
            .hover(move |s| s.bg(pal.hover).text_color(pal.hover_foreground))
            .child(
                ::ui::Icon::new(if state.expanded { "chevron-down" } else { "chevron-right" })
                    .size(::ui::IconSize::Sm)
                    .color(pal.muted_foreground),
            )
            .child(if result.page { "Latest links" } else { "Latest posts" })
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_preview(&toggle_result, cx)));
        let link_color = ::ui::colors(cx).link;
        let this_year = chrono::Local::now().format("%Y").to_string();
        let preview = state.expanded.then(|| {
            let body: AnyElement = match &state.preview {
                Some(PreviewState::Loading) | None => div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .text_color(pal.muted_foreground)
                    .child(::ui::Icon::new("loader-circle").size(::ui::IconSize::Sm).color(pal.muted_foreground))
                    .child("Loading…")
                    .into_any_element(),
                Some(PreviewState::Failed(error)) => error_line(error, pal).into_any_element(),
                Some(PreviewState::Loaded(preview)) if preview.items.is_empty() => {
                    div().text_size(px(12.5)).text_color(pal.muted_foreground).child("No posts yet.").into_any_element()
                }
                Some(PreviewState::Loaded(preview)) => div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .pl(px(4.))
                    .mt(px(2.))
                    .children(preview.items.iter().enumerate().map(|(index, item)| {
                        let date = item.published.map(|p| {
                            let year = super::month_year(p).rsplit(' ').next().unwrap_or_default().to_owned();
                            if year != this_year { format!("{}, {year}", short_day(p)) } else { short_day(p) }
                        });
                        let title: AnyElement = match &item.link {
                            Some(link) => {
                                let link = link.clone();
                                div()
                                    .id(SharedString::from(format!("preview-{key}-{index}")))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_color(link_color)
                                    .cursor_pointer()
                                    .hover(|s| s.underline())
                                    .child(item.title.clone())
                                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(FeedsEvent::OpenUrl(link.clone()))))
                                    .into_any_element()
                            }
                            None => div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(item.title.clone())
                                .into_any_element(),
                        };
                        div().flex().items_baseline().gap(px(8.)).text_size(px(12.5)).child(div().flex_1().min_w_0().child(title)).children(
                            date.map(|d| div().flex_none().text_color(pal.muted_foreground).font_features(::ui::tabular()).child(d)),
                        )
                    }))
                    .into_any_element(),
            };
            div().child(body)
        });
        let follow_result = result.clone();
        let open_url = result.url.clone();
        let action: AnyElement = if subscribed {
            ::ui::Button::new(SharedString::from(format!("following-{key}")))
                .label("Following")
                .icon("check")
                .secondary()
                .flex_none()
                .tooltip("Open this feed")
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(DiscoverEvent::OpenFeed(open_url.clone()))))
                .into_any_element()
        } else {
            ::ui::Button::new(SharedString::from(format!("follow-{key}")))
                .label("Follow")
                .icon("plus")
                .primary()
                .loading(state.busy)
                .flex_none()
                .on_click(cx.listener(move |this, _, _, cx| this.follow(&follow_result, cx)))
                .into_any_element()
        };
        div()
            .id(SharedString::from(format!("card-{key}")))
            .flex()
            .items_start()
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(10.))
            .hover(move |s| s.bg(pal.hover.opacity(0.6)))
            .child(icon)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(title)
                    .child(div().text_size(px(12.)).text_color(pal.muted_foreground).child(meta.join(" · ")))
                    .children(result.description.clone().map(|d| {
                        div()
                            .mt(px(2.))
                            .text_size(px(12.5))
                            .line_height(relative(1.45))
                            .text_color(pal.foreground)
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(d)
                    }))
                    .child(div().flex().child(preview_toggle))
                    .children(preview)
                    .children(state.error.as_ref().map(|e| error_line(e, pal))),
            )
            .child(action)
            .into_any_element()
    }
}

fn trimmed(text: &str) -> String {
    ::feeds::js::trim(text).to_owned()
}

fn card_key(result: &SearchResult) -> String {
    let source = match result.source {
        Source::Directory => "directory",
        Source::Feedly => "feedly",
        Source::Podcasts => "podcasts",
        Source::Site => "site",
    };
    format!("{source}:{}", ::feeds::js::hash(&result.url, 12))
}

/// `.feeds-error`: a warning tint with the alert icon.
pub fn error_line(text: &str, pal: ::ui::Colors) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(6.))
        .px(px(9.))
        .py(px(7.))
        .rounded(px(6.))
        .bg(pal.warning.opacity(0.10))
        .text_size(px(12.5))
        .line_height(relative(1.4))
        .text_color(pal.foreground)
        .child(div().mt(px(2.)).child(::ui::Icon::new("circle-alert").size(::ui::IconSize::Sm).color(pal.warning)))
        .child(div().flex_1().min_w_0().child(text.to_owned()))
}

impl Render for Discover {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let feeds = self.feeds.read(cx);
        let intro = feeds.ready && feeds.parsed.subscriptions.is_empty();
        let subscribed: HashSet<String> = feeds.parsed.subscriptions.iter().map(|s| s.url.clone()).collect();
        let folders = feeds.parsed.folders.clone();
        let now = ::feeds::service::now_ms();
        let term = self.term(cx);
        let address = looks_like_address(&term);
        let busy = self.online.as_ref().is_some_and(|o| o.busy);
        let search = ::ui::TextField::new(&self.query)
            .leading_icon("search")
            .xlarge()
            .input_text_size(px(15.))
            .when(busy, |field| field.trailing(::ui::Spinner::new("discover-busy")));
        let typed = trimmed(&self.folder.read(cx).value()).to_lowercase();
        let suggestions: Vec<String> = folders.iter().filter(|f| typed.is_empty() || f.to_lowercase().contains(&typed)).cloned().collect();
        let folder_field = div().relative().w(px(150.)).child(::ui::TextField::new(&self.folder).small()).when(
            self.folder_open && !suggestions.is_empty(),
            |d| {
                d.child(
                    deferred(div().absolute().top(px(30.)).left_0().w(px(180.)).child(::ui::Panel::popover().p(px(4.)).children(
                        suggestions.iter().map(|name| {
                            let chosen = name.clone();
                            ::ui::MenuRow::new(SharedString::from(format!("folder-{name}")), name.clone()).icon("folder-open").on_press(
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    let chosen = chosen.clone();
                                    this.folder.update(cx, |input, cx| input.set_value(chosen, window, cx));
                                    this.folder_open = false;
                                    cx.notify();
                                }),
                            )
                        }),
                    )))
                    .with_priority(2),
                )
            },
        );
        let import_button = ::ui::Button::new("discover-import")
            .label("Import OPML…")
            .icon("upload")
            .outline()
            .small()
            .loading(self.import.busy)
            .on_click(cx.listener(|this, _, window, cx| this.import_opml(window, cx)));
        let mut options = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .text_size(px(12.5))
            .text_color(pal.muted_foreground)
            .child(div().flex().items_center().gap(px(8.)).child("Add to folder").child(folder_field))
            .child(import_button);
        if let Some(done) = self.import.done {
            options = options.child(
                div().text_color(pal.muted_foreground).child(format!("Imported {done} {}.", if done == 1 { "feed" } else { "feeds" })),
            );
        }
        if let Some(error) = &self.import.error {
            options = options.child(error_line(error, pal));
        }
        let header = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().text_size(px(22.)).font_weight(FontWeight::BOLD).child(if intro { "Follow the sites you read" } else { "Discover" }))
            .child(div().text_color(pal.muted_foreground).line_height(relative(1.5)).child("Search by name or topic, or paste a website’s address. Subscriptions are kept in your Subscriptions note, and articles you save become notes beside it."))
            .child(search)
            .child(options);
        let mut body = div().flex().flex_col().gap(px(16.)).child(header);
        if term.chars().count() >= 2 {
            let results = self.results(cx);
            if let Some(error) = self.online.as_ref().and_then(|o| o.error.clone()) {
                body = body.child(error_line(&error, pal));
            }
            let settled = self.online.as_ref().is_some_and(|o| !o.busy && o.error.is_none());
            if address && settled && results.is_empty() {
                body = body.child(
                    div().text_size(px(12.5)).text_color(pal.muted_foreground).child("No feed or followable page found at this address."),
                );
            }
            if address && results.iter().any(|r| r.page) {
                body = body.child(div().px(px(12.)).py(px(9.)).rounded(px(8.)).bg(pal.hover).text_size(px(12.5)).line_height(relative(1.45)).child("You can follow a page instead of a feed: links that appear on it later arrive as new articles. This suits sites with no feed, or whose feed has gone quiet."));
            }
            if !address && settled && results.is_empty() {
                body = body.child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.muted_foreground)
                        .child(format!("No feeds found for “{term}”. Try a site’s address.")),
                );
            }
            let cards: Vec<AnyElement> = results.iter().map(|r| self.card(r, subscribed.contains(&r.url), now, pal, cx)).collect();
            body = body.child(div().flex().flex_col().gap(px(2.)).children(cards));
            if !address {
                body = body.child(
                    div()
                        .mt(px(8.))
                        .text_size(px(11.5))
                        .text_color(pal.muted_foreground)
                        .text_center()
                        .child("Search results from Feedly and Apple Podcasts, alongside Notolibra’s own suggestions."),
                );
            }
        } else {
            let topics = div().flex().flex_wrap().gap(px(6.)).children(TOPICS.iter().map(|topic| {
                let selected = *topic == self.topic;
                let topic_name: &'static str = topic;
                div()
                    .id(SharedString::from(format!("topic-{topic}")))
                    .px(px(12.))
                    .py(px(5.))
                    .rounded(px(16.))
                    .text_size(px(12.5))
                    .cursor_pointer()
                    .map(|d| {
                        if selected {
                            d.bg(pal.primary).text_color(pal.accent_foreground).font_weight(FontWeight::SEMIBOLD)
                        } else {
                            d.bg(pal.hover.opacity(0.6))
                                .text_color(pal.muted_foreground)
                                .hover(move |s| s.bg(pal.hover).text_color(pal.hover_foreground))
                        }
                    })
                    .child(*topic)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.topic = topic_name;
                        cx.notify();
                    }))
            }));
            let entries: Vec<SearchResult> = DIRECTORY.iter().filter(|e| e.topic == self.topic).map(from_entry).collect();
            let cards: Vec<AnyElement> = entries.iter().map(|r| self.card(r, subscribed.contains(&r.url), now, pal, cx)).collect();
            body = body.child(topics).child(div().flex().flex_col().gap(px(2.)).children(cards));
        }
        div()
            .id("feeds-discover")
            .size_full()
            .overflow_y_scroll()
            .font_family(::ui::FONT)
            .text_size(px(13.))
            .text_color(pal.foreground)
            .child(div().max_w(px(760.)).mx_auto().pt(px(32.)).px(px(28.)).pb(px(48.)).child(body))
    }
}
