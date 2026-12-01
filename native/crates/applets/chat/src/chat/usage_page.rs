//! The Usage page (T3 Code's Usage at 67eebaca2, behaviour and look;
//! docs/native-chat.md, November 5, 2026): what Codex and Claude Code have
//! spent on this Mac, read from their own transcripts
//! (`chat_runtime::usage`), and each account's limits.
//!
//! A large dialog, from the palette and ⌥⌘U anywhere (`chat::ShowUsage`),
//! and /usage's banner. In it, as in T3:
//! - **Header**: the providers shown, the window's dates, the period (past
//!   24 hours by hour, 7, 30 or 90 days), the measure (Cost, Tokens,
//!   Limits) and refresh. Keys: C, T, L for the measure, 1–4 for the
//!   period, R to refresh, Esc to close. Choices are kept
//!   (`usage/page.json` in the support folder).
//! - **Overview**: the total, sessions, each provider's share; the daily
//!   (hourly) chart; totals; cost or tokens by type and cost by speed.
//! - **Breakdown** by model (a model opens its own dialog, with "Set
//!   price") or by day; then ours: **by chat**, a chat of ours opening it.
//! - **Limits**: each account's windows, how much is left, the pace and
//!   when they reset (Settings → Chat's time format); Codex's reset credits.
//! - **Custom model prices** (`usage_prices`).

use super::ChatHub;
use super::model_picker::{provider_color, provider_icon};
use chat_model::ProviderId;
use chat_model::usage::report::{self, Filter, ModelTotals, Pace, Summary};
use chat_model::usage::{Provider, count, day_short, percent, tokens, usd};
use chat_runtime::service::LimitRead;
use chat_runtime::usage::{Dirs, PricingStatus, Snapshot, UsageService};
use gpui_kit::{prelude::FluentBuilder as _, *};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use ui::StyledExt as _;

pub type Opener = Rc<dyn Fn(String, &mut Window, &mut App)>;

// ---------------------------------------------------------------- choices

/// What the page measures (T3's `UsageMetric`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Metric {
    Cost,
    Tokens,
    #[default]
    Limits,
}

impl Metric {
    const ALL: [Metric; 3] = [Metric::Cost, Metric::Tokens, Metric::Limits];

    fn label(self) -> &'static str {
        match self {
            Metric::Cost => "Cost",
            Metric::Tokens => "Tokens",
            Metric::Limits => "Limits",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Metric::Cost => "C",
            Metric::Tokens => "T",
            Metric::Limits => "L",
        }
    }
}

/// The page's kept choices (T3's `usagePagePreferences`: limits and 30
/// days at first).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prefs {
    #[serde(default)]
    pub metric: Metric,
    #[serde(default = "thirty")]
    pub window_days: u16,
    #[serde(default)]
    pub hidden_providers: Vec<Provider>,
}

fn thirty() -> u16 {
    30
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { metric: Metric::Limits, window_days: 30, hidden_providers: Vec::new() }
    }
}

fn support() -> PathBuf {
    crate::vaults::support_dir().map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

impl Prefs {
    fn path() -> PathBuf {
        support().join("usage").join("page.json")
    }

    pub fn load() -> Prefs {
        let prefs: Prefs = std::fs::read(Prefs::path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Prefs { window_days: if report::PERIODS.contains(&prefs.window_days) { prefs.window_days } else { 30 }, ..prefs }
    }

    fn save(&self) {
        let path = Prefs::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = chat_store::write_file(&path, &bytes);
        }
    }
}

// ---------------------------------------------------------------- the reader

/// The app's one reader, started when the page first opens.
#[derive(Default)]
struct Reader {
    service: Option<Rc<UsageService>>,
    page: Option<WeakEntity<UsagePage>>,
}

impl Global for Reader {}

fn service(cx: &mut App) -> Rc<UsageService> {
    if cx.try_global::<Reader>().is_none() {
        cx.set_global(Reader::default());
    }
    if let Some(service) = cx.global::<Reader>().service.clone() {
        return service;
    }
    let (sender, mut receiver) = futures::channel::mpsc::unbounded::<()>();
    let service = Rc::new(UsageService::start(
        &support(),
        Dirs::from_env(),
        std::sync::Arc::new(move || {
            let _ = sender.unbounded_send(());
        }),
    ));
    cx.global_mut::<Reader>().service = Some(service.clone());
    cx.spawn(async move |cx: &mut AsyncApp| {
        use futures::StreamExt as _;
        while receiver.next().await.is_some() {
            let _ = cx.update(|cx| {
                let page = cx.try_global::<Reader>().and_then(|r| r.page.as_ref()).and_then(WeakEntity::upgrade);
                if let Some(page) = page {
                    page.update(cx, |page, cx| page.answered(cx));
                }
            });
        }
    })
    .detach();
    service
}

/// The open page, for the checks.
pub fn current(cx: &App) -> Option<Entity<UsagePage>> {
    cx.try_global::<Reader>()?.page.as_ref()?.upgrade()
}

// ---------------------------------------------------------------- the page

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakdown {
    Model,
    Time,
}

pub struct UsagePage {
    hub: Option<Entity<ChatHub>>,
    opener: Opener,
    pub prefs: Prefs,
    /// The answer shown, and its figures with the providers shown.
    pub snapshot: Option<Snapshot>,
    pub summary: Summary,
    /// Asked and not answered yet.
    reading: bool,
    pub breakdown: Breakdown,
    hover: Option<usize>,
    /// Chats shown past the first dozen.
    all_chats: bool,
    /// Limits' "now", moved only by opening them or refreshing (T3).
    limits_now: i64,
    /// Our chats by their provider's session id: (chat id, title).
    chats: HashMap<String, (String, String)>,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    _subscription: Option<Subscription>,
}

impl Focusable for UsagePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Opens the page (or brings it back up) and reads the window.
pub fn open(hub: Option<Entity<ChatHub>>, opener: Opener, window: &mut Window, cx: &mut App) {
    if let Some(page) = current(cx) {
        let handle = page.read(cx).focus_handle.clone();
        handle.focus(window, cx);
        return;
    }
    let service = service(cx);
    let page = cx.new(|cx| {
        let subscription = hub.as_ref().map(|hub| cx.subscribe(hub, |_, _, _: &super::HubUpdate, cx| cx.notify()));
        let mut page = UsagePage {
            hub,
            opener,
            prefs: Prefs::load(),
            snapshot: None,
            summary: Summary::default(),
            reading: false,
            breakdown: Breakdown::Model,
            hover: None,
            all_chats: false,
            limits_now: now_ms(),
            chats: HashMap::new(),
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            _subscription: subscription,
        };
        page.learn_chats(cx);
        page
    });
    cx.global_mut::<Reader>().page = Some(page.downgrade());
    page.update(cx, |page, cx| {
        page.read(&service, false);
        if page.prefs.metric == Metric::Limits {
            page.read_limits(cx);
        }
    });
    let view = page.clone();
    ::ui::open_dialog(window, cx, move |window, _| {
        // As large as the window allows, following it when it's resized.
        let viewport = window.viewport_size();
        let (width, height) = page_size(viewport);
        let closing = view.downgrade();
        ::ui::Dialog::new("chat-usage-page")
            .bare(px(0.))
            .width(px(width))
            .top(px(24.))
            .child(div().h(px(height)).child(view.clone()))
            .on_close(move |_, _, cx| {
                if let Some(page) = closing.upgrade() {
                    page.update(cx, |page, _| page.closed());
                }
                if cx.has_global::<Reader>() {
                    let reader = cx.global_mut::<Reader>();
                    reader.page = None;
                    // The cache is saved and its memory let go until next time.
                    if let Some(service) = &reader.service {
                        service.release();
                    }
                }
            })
    });
    let handle = page.read(cx).focus_handle.clone();
    handle.focus(window, cx);
}

/// The page's size in a window: 32 px from its sides (1180 px at most), 24 from its top.
fn page_size(viewport: Size<Pixels>) -> (f32, f32) {
    ((f32::from(viewport.width) - 64.).clamp(360., 1180.), (f32::from(viewport.height) - 72.).max(360.))
}

impl UsagePage {
    fn read(&mut self, service: &UsageService, refresh: bool) {
        self.reading = true;
        service.read(self.prefs.window_days, now_ms(), refresh);
    }

    fn reread(&mut self, refresh: bool, cx: &mut Context<Self>) {
        let service = service(cx);
        self.read(&service, refresh);
        cx.notify();
    }

    fn closed(&mut self) {
        self.snapshot = None;
    }

    /// An answer arrived.
    fn answered(&mut self, cx: &mut Context<Self>) {
        let service = service(cx);
        if let Some(snapshot) = service.take() {
            self.snapshot = Some(snapshot);
            self.learn_chats(cx);
            self.summarize();
        }
        self.reading = service.busy();
        cx.notify();
    }

    fn summarize(&mut self) {
        self.summary = match &self.snapshot {
            Some(snapshot) => report::summarize(&snapshot.buckets, Filter { hidden: &self.prefs.hidden_providers, model: None }),
            None => Summary::default(),
        };
    }

    fn learn_chats(&mut self, cx: &mut Context<Self>) {
        let Some(hub) = &self.hub else { return };
        self.chats =
            hub.read(cx).service.summaries().into_iter().filter_map(|s| Some((s.provider_thread_id.clone()?, (s.id, s.title)))).collect();
    }

    /// The window being read or shown.
    pub fn busy(&self) -> bool {
        self.reading
    }

    pub fn set_metric(&mut self, metric: Metric, cx: &mut Context<Self>) {
        if metric == Metric::Limits && self.prefs.metric != Metric::Limits {
            self.limits_now = now_ms();
            self.read_limits(cx);
        }
        self.prefs.metric = metric;
        self.prefs.save();
        cx.notify();
    }

    pub fn set_period(&mut self, days: u16, cx: &mut Context<Self>) {
        if !report::PERIODS.contains(&days) || self.prefs.metric == Metric::Limits {
            return;
        }
        self.prefs.window_days = days;
        self.prefs.save();
        self.hover = None;
        self.reread(false, cx);
    }

    pub fn toggle_provider(&mut self, provider: Provider, cx: &mut Context<Self>) {
        match self.prefs.hidden_providers.iter().position(|p| *p == provider) {
            Some(i) => {
                self.prefs.hidden_providers.remove(i);
            }
            None => self.prefs.hidden_providers.push(provider),
        }
        self.prefs.save();
        self.summarize();
        cx.notify();
    }

    pub fn show_all_providers(&mut self, cx: &mut Context<Self>) {
        self.prefs.hidden_providers.clear();
        self.prefs.save();
        self.summarize();
        cx.notify();
    }

    pub fn set_breakdown(&mut self, breakdown: Breakdown, cx: &mut Context<Self>) {
        self.breakdown = breakdown;
        cx.notify();
    }

    /// Refresh: the window read again (prices too, if a minute old), or the limits.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.prefs.metric == Metric::Limits {
            self.limits_now = now_ms();
            self.read_limits(cx);
            cx.notify();
        } else {
            self.reread(true, cx);
        }
    }

    fn read_limits(&mut self, cx: &mut Context<Self>) {
        let Some(hub) = self.hub.clone() else { return };
        let hidden = self.prefs.hidden_providers.clone();
        hub.update(cx, |hub, _| {
            for provider in Provider::ALL.into_iter().filter(|p| !hidden.contains(p)) {
                hub.service.read_limits(provider.id());
            }
        });
    }

    /// The page's keys (T3's `usageShortcuts`): C T L, 1–4, R.
    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let m = &event.keystroke.modifiers;
        if m.platform || m.control || m.alt || m.function || event.is_held {
            return false;
        }
        match event.keystroke.key.as_str() {
            "c" if !m.shift => self.set_metric(Metric::Cost, cx),
            "t" if !m.shift => self.set_metric(Metric::Tokens, cx),
            "l" if !m.shift => self.set_metric(Metric::Limits, cx),
            "r" if !m.shift => self.refresh(cx),
            "1" | "2" | "3" | "4" if !m.shift => {
                let i = event.keystroke.key.parse::<usize>().unwrap_or(1) - 1;
                self.set_period(report::PERIODS[i], cx);
            }
            _ => return false,
        }
        true
    }

    fn open_chat(&self, id: String, window: &mut Window, cx: &mut App) {
        ::ui::close_dialog(window, cx);
        (self.opener)(id, window, cx);
    }

    /// Scrolls to the page's end (By chat; for the checks).
    pub fn scroll_to_end(&self, cx: &mut Context<Self>) {
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// A session's chat of ours: (id, title).
    pub fn chat_of(&self, session: &str) -> Option<&(String, String)> {
        self.chats.get(session)
    }
}

// ---------------------------------------------------------------- drawing helpers

fn hours24(cx: &App) -> bool {
    super::pane::select::hours24(cx)
}

/// "3 PM" or "15:00" (T3's `formatHourShort`).
fn hour_label(at: i64, hours24: bool) -> String {
    use chrono::TimeZone as _;
    chrono::Local
        .timestamp_millis_opt(at)
        .single()
        .map(|d| d.format(if hours24 { "%H:00" } else { "%-I %p" }).to_string())
        .unwrap_or_default()
}

/// "Nov 4, 3 PM" (`formatDateTimeShort`).
fn date_hour(at: i64, hours24: bool) -> String {
    use chrono::TimeZone as _;
    chrono::Local
        .timestamp_millis_opt(at)
        .single()
        .map(|d| d.format(if hours24 { "%b %-d, %H:00" } else { "%b %-d, %-I %p" }).to_string())
        .unwrap_or_default()
}

/// "3 PM today", "3 PM yesterday", else the date (`formatRelativeHourShort`).
fn relative_hour(at: i64, reference: i64, hours24: bool) -> String {
    let (day, today) = (chat_model::usage::aggregate::local_day(at), chat_model::usage::aggregate::local_day(reference));
    let yesterday = chat_model::usage::aggregate::local_day(reference - 24 * 3_600_000);
    if day == today {
        format!("{} today", hour_label(at, hours24))
    } else if day == yesterday {
        format!("{} yesterday", hour_label(at, hours24))
    } else {
        date_hour(at, hours24)
    }
}

/// When a limit resets, in Settings → Chat's time format: "4:30 PM",
/// "Tue 4:30 PM", "Nov 12, 4:30 PM" (T3's `formatUpcomingTimestamp`).
pub fn upcoming(at: i64, now: i64, hours24: bool) -> String {
    use chrono::TimeZone as _;
    let Some(when) = chrono::Local.timestamp_millis_opt(at).single() else { return String::new() };
    let time = when.format(if hours24 { "%H:%M" } else { "%-I:%M %p" }).to_string();
    let days = (when.date_naive() - chrono::Local.timestamp_millis_opt(now).single().map(|n| n.date_naive()).unwrap_or(when.date_naive()))
        .num_days();
    match days {
        0 => time,
        1 => format!("tomorrow {time}"),
        2..=6 => format!("{} {time}", when.format("%a")),
        _ => format!("{} {time}", when.format("%b %-d,")),
    }
}

fn label(text: impl Into<SharedString>, pal: &::ui::Colors) -> Div {
    div().text_style(::ui::Type::Small).text_color(pal.muted_foreground).child(text.into())
}

fn heading(text: impl Into<SharedString>, pal: &::ui::Colors) -> Div {
    div().text_style(::ui::Type::BodyStrong).text_color(pal.foreground).child(text.into())
}

fn probed(name: &str, child: impl IntoElement) -> Div {
    div().relative().child(child).child(super::pane::probe::probe(name.to_owned()))
}

/// T3's ink steps for kinds of token: the text colour mixed into the surface.
fn ink(pal: &::ui::Colors, amount: f32) -> Hsla {
    ::ui::mix(pal.floating(), pal.foreground, amount)
}

fn series_color(provider: Provider, pal: &::ui::Colors) -> Hsla {
    provider_color(provider.id(), pal.foreground)
}

fn mark(provider: Provider, size: f32, pal: &::ui::Colors) -> Svg {
    provider_icon(provider.id(), size, pal.foreground)
}

fn money() -> ::ui::chart::Format {
    Rc::new(usd)
}

fn token_count() -> ::ui::chart::Format {
    Rc::new(|v: f64| tokens(v))
}

// ---------------------------------------------------------------- render

impl Render for UsagePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let wide = page_size(window.viewport_size()).0 >= 900.;
        let body: AnyElement = if self.prefs.metric == Metric::Limits {
            self.render_limits(wide, &pal, cx)
        } else if self.snapshot.is_none() {
            skeleton(&pal)
        } else {
            self.render_overview(wide, &pal, cx)
        };
        div()
            .id("chat-usage")
            .track_focus(&self.focus_handle)
            .key_context("UsagePage")
            .size_full()
            .flex()
            .flex_col()
            .font_family(::ui::FONT)
            .text_style(::ui::Type::Body)
            .text_color(pal.foreground)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.key(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(self.render_header(wide, &pal, cx))
            .child(
                div()
                    .id("chat-usage-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().px(px(if wide { 32. } else { 20. })).py(px(24.)).child(body)),
            )
    }
}

fn skeleton(pal: &::ui::Colors) -> AnyElement {
    let block = |w: f32, h: f32| div().w(px(w)).h(px(h)).rounded(px(6.)).bg(pal.foreground.opacity(0.06));
    div()
        .flex()
        .flex_col()
        .gap(px(24.))
        .child(
            div()
                .flex()
                .gap(px(24.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(block(160., 36.))
                        .child(block(120., 12.))
                        .child(block(240., 40.))
                        .child(block(240., 40.)),
                )
                .child(div().flex_1().child(block(600., 224.).w_full())),
        )
        .child(
            div()
                .flex()
                .gap(px(24.))
                .children((0..5).map(|_| div().flex().flex_col().gap(px(6.)).child(block(80., 10.)).child(block(64., 20.)))),
        )
        .child(probed("chat-usage-loading", div()))
        .into_any_element()
}

impl UsagePage {
    fn render_header(&self, wide: bool, pal: &::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let limits = self.prefs.metric == Metric::Limits;
        let hidden = self.prefs.hidden_providers.clone();
        let shown: Vec<Provider> = Provider::ALL.into_iter().filter(|p| !hidden.contains(p)).collect();
        let filter_label = match shown.as_slice() {
            [] => "No providers".to_owned(),
            [one] => one.label().to_owned(),
            _ => "All providers".to_owned(),
        };
        let page = cx.entity().downgrade();
        use ::ui::menu::DropdownMenu as _;
        let filter =
            ::ui::Button::new("chat-usage-providers").label(filter_label).trailing_icon("chevron-down").ghost().small().dropdown_menu(
                move |mut menu, _, _| {
                    let all = page.clone();
                    menu =
                        menu.item(::ui::menu::PopupMenuItem::new("All providers").checked(hidden.is_empty()).on_click(move |_, _, cx| {
                            let _ = all.update(cx, |page, cx| page.show_all_providers(cx));
                        }));
                    menu = menu.separator();
                    for provider in Provider::ALL {
                        let page = page.clone();
                        menu = menu.item(::ui::menu::PopupMenuItem::new(provider.label()).checked(!hidden.contains(&provider)).on_click(
                            move |_, _, cx| {
                                let _ = page.update(cx, |page, cx| page.toggle_provider(provider, cx));
                            },
                        ));
                    }
                    menu
                },
            );
        let snapshot_window = self.snapshot.as_ref().map(|s| s.window.clone());
        let window_label = snapshot_window.map(|w| match w.hours {
            Some((since, until)) => format!("{} to {}", date_hour(since, hours24(cx)), date_hour(until, hours24(cx))),
            None => format!("{} to {}", day_short(&w.since_day), day_short(&w.until_day)),
        });
        let period_index = report::PERIODS.iter().position(|d| *d == self.prefs.window_days).unwrap_or(2);
        let metric_index = Metric::ALL.iter().position(|m| *m == self.prefs.metric).unwrap_or(0);
        let periods: Vec<::ui::Segment> = report::PERIODS.iter().map(|d| ::ui::Segment::new(report::period_label(*d))).collect();
        let metrics: Vec<::ui::Segment> = Metric::ALL.iter().map(|m| ::ui::Segment::new(m.label())).collect();
        let period_control: AnyElement = if wide {
            probed(
                "chat-usage-period",
                ::ui::Segmented::new("chat-usage-period")
                    .segments(periods)
                    .selected(period_index)
                    .on_change(cx.listener(|this, i: &usize, _, cx| this.set_period(report::PERIODS[*i], cx))),
            )
            .into_any_element()
        } else {
            probed(
                "chat-usage-period",
                ::ui::Select::new("chat-usage-period")
                    .options(report::PERIODS.iter().map(|d| report::period_label(*d)))
                    .selected(Some(period_index))
                    .on_change(cx.listener(|this, i: &usize, _, cx| this.set_period(report::PERIODS[*i], cx))),
            )
            .into_any_element()
        };
        let metric_control: AnyElement = if wide {
            probed(
                "chat-usage-metric",
                ::ui::Segmented::new("chat-usage-metric")
                    .segments(metrics)
                    .selected(metric_index)
                    .on_change(cx.listener(|this, i: &usize, _, cx| this.set_metric(Metric::ALL[*i], cx))),
            )
            .into_any_element()
        } else {
            probed(
                "chat-usage-metric",
                ::ui::Select::new("chat-usage-metric")
                    .options(Metric::ALL.iter().map(|m| m.label()))
                    .selected(Some(metric_index))
                    .on_change(cx.listener(|this, i: &usize, _, cx| this.set_metric(Metric::ALL[*i], cx))),
            )
            .into_any_element()
        };
        let busy = self.reading || (limits && self.limits_loading(cx));
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_h(px(52.))
            .pl(px(20.))
            .pr(px(10.))
            .border_b_1()
            .border_color(pal.floating_edge())
            .child(div().text_style(::ui::Type::Title).text_color(pal.foreground).child("Usage"))
            .child(div().text_color(pal.muted_foreground).child("/"))
            .child(probed("chat-usage-providers", filter))
            .when(wide && !limits, |d| d.children(window_label.map(|l| label(l, pal).ml(px(4.)).truncate())))
            .child(div().flex_1())
            .when(!limits, |d| d.child(period_control))
            .child(metric_control)
            .child(probed(
                "chat-usage-refresh",
                ::ui::Button::new("chat-usage-refresh")
                    .icon("refresh-cw")
                    .quiet()
                    .small()
                    .busy(busy)
                    .tooltip_with(::ui::Tip::new(if limits { "Refresh limits" } else { "Refresh usage" }).shortcut("R"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.refresh(cx))),
            ))
            .child(
                ::ui::Button::new("chat-usage-close")
                    .icon("x")
                    .quiet()
                    .small()
                    .tooltip_with(::ui::Tip::new("Close").shortcut("Esc"))
                    .on_click(|_, window, cx| ::ui::close_dialog(window, cx)),
            )
            .into_any_element()
    }

    fn limits_loading(&self, cx: &App) -> bool {
        self.hub.as_ref().is_some_and(|hub| {
            hub.read(cx).service.limit_reads.values().any(|r| *r == LimitRead::Loading)
                || matches!(hub.read(cx).service.reset_credit, Some(None))
        })
    }

    // ---- overview

    fn render_overview(&self, wide: bool, pal: &::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let snapshot = self.snapshot.as_ref().unwrap();
        let s = &self.summary;
        let tokens_metric = self.prefs.metric == Metric::Tokens;
        let dim = if self.reading { 0.55 } else { 1. };
        let hidden = &self.prefs.hidden_providers;
        let active: Vec<Provider> =
            Provider::ALL.into_iter().filter(|p| !hidden.contains(p) && s.providers.iter().any(|t| t.provider == Some(*p))).collect();
        let messages: Vec<String> = snapshot
            .sources
            .iter()
            .filter(|src| !hidden.contains(&src.provider))
            .filter_map(|src| src.message.clone())
            .chain(
                (snapshot.pricing == PricingStatus::Unavailable)
                    .then(|| "Model prices couldn’t be fetched: costs use the transcripts’ own figures and your custom prices.".to_owned()),
            )
            .collect();

        // The total and each provider.
        let headline = if tokens_metric { tokens(s.tokens as f64) } else { usd(s.cost_usd) };
        let mut sub =
            div().flex().items_center().gap(px(4.)).text_style(::ui::Type::Small).text_color(pal.muted_foreground).child(format!(
                "{} sessions{}",
                count(s.sessions as f64),
                if tokens_metric { "" } else { " · API estimate" }
            ));
        if !tokens_metric && s.unpriced_share > 0. {
            sub = sub.child(
                div()
                    .id("chat-usage-unpriced")
                    .child(::ui::Icon::new("info").size_px(px(12.)).color(pal.muted_foreground))
                    .tooltip(::ui::tip(format!("API estimate excludes {} unpriced records.", percent(s.unpriced_share)))),
            );
        }
        let mut left = div().flex().flex_col().gap(px(20.)).min_w_0().when(wide, |d| d.w(px(288.)).flex_none()).child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(probed(
                    "chat-usage-total",
                    div()
                        .text_size(px(36.))
                        .line_height(px(40.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .opacity(dim)
                        .child(headline),
                ))
                .child(sub),
        );
        for provider in &active {
            let totals = s.providers.iter().find(|t| t.provider == Some(*provider)).cloned().unwrap_or_default();
            let share = if tokens_metric { totals.token_share } else { totals.cost_share };
            let value = if tokens_metric { tokens(totals.tokens as f64) } else { usd(totals.cost_usd) };
            let line = if tokens_metric {
                format!("{} of tokens · {}", percent(share), usd(totals.cost_usd))
            } else {
                format!("{} of cost · {} tokens", percent(share), tokens(totals.tokens as f64))
            };
            left = left.child(probed(
                &format!("chat-usage-provider-{}", provider.key()),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .child(div().size(px(8.)).rounded_full().flex_none().bg(series_color(*provider, pal)))
                                    .child(mark(*provider, 16., pal))
                                    .child(div().truncate().child(provider.label()))
                                    .child(
                                        label(
                                            format!(
                                                "{} {}",
                                                count(totals.sessions as f64),
                                                if totals.sessions == 1 { "session" } else { "sessions" }
                                            ),
                                            pal,
                                        )
                                        .text_size(px(11.)),
                                    ),
                            )
                            .child(div().font_weight(FontWeight::MEDIUM).tabular_nums().opacity(dim).child(value)),
                    )
                    .child(label(line, pal).opacity(dim)),
            ));
        }

        // The chart.
        let window = &snapshot.window;
        let hourly = window.hours.is_some();
        let h24 = hours24(cx);
        let (periods, hover_labels, keys): (Vec<SharedString>, Vec<SharedString>, Vec<(String, Option<i64>)>) = if hourly {
            let starts = window.hour_starts();
            let until = window.hours.map_or(0, |(_, u)| u);
            (
                starts.iter().map(|h| hour_label(*h, h24).into()).collect(),
                starts.iter().map(|h| relative_hour(*h, until, h24).into()).collect(),
                starts.iter().map(|h| (String::new(), Some(*h))).collect(),
            )
        } else {
            let days = window.days_list();
            (
                days.iter().map(|d| day_short(d).into()).collect(),
                days.iter().map(|d| day_short(d).into()).collect(),
                days.iter().map(|d| (d.clone(), None)).collect(),
            )
        };
        let by_period: HashMap<(String, Option<i64>), &report::Period> =
            s.periods.iter().map(|p| ((if hourly { String::new() } else { p.day.clone() }, p.hour_start_ms), p)).collect();
        let mut chart = ::ui::AreaChart::new("chat-usage-chart", if tokens_metric { token_count() } else { money() })
            .periods(periods)
            .hover_labels(hover_labels)
            .hover(self.hover)
            .on_hover(cx.listener(|this, hover: &Option<usize>, _, cx| {
                this.hover = *hover;
                cx.notify_visual();
            }));
        for provider in &active {
            let i = Provider::ALL.iter().position(|p| p == provider).unwrap_or(0);
            let values = keys
                .iter()
                .map(|k| by_period.get(k).map_or(0., |p| if tokens_metric { p.by_provider[i].1 as f64 } else { p.by_provider[i].0 }))
                .collect();
            chart =
                chart.series(::ui::Series { label: provider.label().into(), color: series_color(*provider, pal), values, loading: false });
        }
        let chart_title =
            format!("{} {}", if hourly { "Hourly" } else { "Daily" }, if tokens_metric { "processed tokens" } else { "cost" });
        let right = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .flex_1()
            .min_w_0()
            .child(heading(chart_title, pal))
            .child(probed("chat-usage-chart", div().opacity(dim).child(chart)));
        let top = if wide {
            div().flex().gap(px(24.)).child(left).child(right)
        } else {
            div().flex().flex_col().gap(px(24.)).child(left).child(right)
        };

        // Totals.
        let metric = |name: &str, value: String| {
            div().flex().flex_col().gap(px(2.)).min_w(px(120.)).child(label(name.to_owned(), pal)).child(
                div().text_size(px(18.)).line_height(px(24.)).font_weight(FontWeight::MEDIUM).tabular_nums().opacity(dim).child(value),
            )
        };
        let totals = div().flex().flex_col().gap(px(8.)).child(heading("Totals", pal)).child(probed(
            "chat-usage-totals",
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(24.))
                .gap_y(px(16.))
                .py(px(4.))
                .child(metric("Processed tokens", tokens(s.tokens as f64)))
                .child(metric("Cached input", tokens(s.totals.cached_input as f64)))
                .child(metric("Uncached input", tokens(s.totals.uncached_input as f64)))
                .child(metric("Output", tokens(s.totals.output as f64)))
                .child(metric("Cache savings", usd(s.cache_savings_usd))),
        ));

        // Shares.
        let shares = (s.tokens > 0).then(|| {
            let bars: Vec<AnyElement> = if tokens_metric {
                vec![token_types(&s.totals, pal).into_any_element()]
            } else {
                let mut bars = vec![cost_types(s, pal).into_any_element()];
                if s.speed.fast + s.speed.ultrafast > 0. {
                    bars.push(speed_costs(s, pal).into_any_element());
                }
                bars
            };
            probed(
                "chat-usage-shares",
                div()
                    .flex()
                    .when(!wide, |d| d.flex_col())
                    .gap_x(px(48.))
                    .gap_y(px(32.))
                    .opacity(dim)
                    .children(bars.into_iter().map(|b| div().flex_1().min_w_0().child(b))),
            )
            .into_any_element()
        });

        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .children(messages.into_iter().map(|m| label(m, pal)))
            .child(top)
            .child(totals)
            .children(shares)
            .child(self.render_breakdown(&active, tokens_metric, hourly, h24, pal, cx))
            .child(self.render_chats(tokens_metric, pal, cx))
            .child(self.render_footer(snapshot, pal, cx))
            .into_any_element()
    }

    fn render_breakdown(
        &self,
        active: &[Provider],
        tokens_metric: bool,
        hourly: bool,
        h24: bool,
        pal: &::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.summary;
        let toggle = probed(
            "chat-usage-breakdown",
            ::ui::Segmented::new("chat-usage-breakdown")
                .segment("Model")
                .segment(if hourly { "Hour" } else { "Day" })
                .selected(if self.breakdown == Breakdown::Model { 0 } else { 1 })
                .on_change(
                    cx.listener(|this, i: &usize, _, cx| this.set_breakdown(if *i == 0 { Breakdown::Model } else { Breakdown::Time }, cx)),
                ),
        );
        let head = |cells: Vec<(String, bool)>| {
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .px(px(8.))
                .py(px(8.))
                .border_b_1()
                .border_color(pal.floating_edge())
                .text_style(::ui::Type::Small)
                .text_color(pal.muted_foreground)
                .children(cells.into_iter().map(|(t, grow)| {
                    if grow { div().flex_1().min_w_0().child(t) } else { div().w(px(96.)).flex_none().flex().justify_end().child(t) }
                }))
        };
        let empty = || div().py(px(24.)).flex().justify_center().text_color(pal.muted_foreground).child("No activity in this window.");
        let table = if self.breakdown == Breakdown::Model {
            let models: Vec<ModelTotals> = if tokens_metric { report::models_by_tokens(&s.models) } else { s.models.clone() };
            let peak = models.iter().map(|m| if tokens_metric { m.tokens as f64 } else { m.cost_usd }).fold(0., f64::max);
            let mut rows = div().flex().flex_col().child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div().w(px(32.)).flex_none().pl(px(8.)).text_style(::ui::Type::Small).text_color(pal.muted_foreground).child("#"),
                    )
                    .child(
                        head(vec![("Model".into(), true), ("Cost".into(), false), ("Share".into(), false), ("Tokens".into(), false)])
                            .flex_1()
                            .px(px(0.))
                            .border_0(),
                    )
                    .border_b_1()
                    .border_color(pal.floating_edge()),
            );
            if models.is_empty() {
                rows = rows.child(empty());
            }
            for (index, model) in models.iter().enumerate() {
                let value = if tokens_metric { model.tokens as f64 } else { model.cost_usd };
                let share = model.share(tokens_metric);
                let provider = model.provider.unwrap_or(Provider::Codex);
                let (open_provider, open_model) = (provider, model.model.clone());
                let row_id = SharedString::from(format!("chat-usage-model-{index}"));
                rows = rows.child(
                    div()
                        .id(row_id.clone())
                        .relative()
                        .flex()
                        .items_center()
                        .py(px(8.))
                        .border_b_1()
                        .border_color(pal.floating_edge().opacity(0.5))
                        .cursor_pointer()
                        .hover(|d| d.bg(pal.hover))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.open_model(open_provider, open_model.clone(), window, cx)
                        }))
                        .child(
                            div()
                                .w(px(32.))
                                .flex_none()
                                .pl(px(8.))
                                .text_style(::ui::Type::Small)
                                .text_color(pal.muted_foreground)
                                .child((index + 1).to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(mark(provider, 14., pal))
                                        .child(div().truncate().child(model.model.clone())),
                                )
                                .when(value > 0. && peak > 0., |d| {
                                    d.child(
                                        div().h(px(2.)).max_w(px(192.)).w_full().child(
                                            div()
                                                .h_full()
                                                .rounded_full()
                                                .min_w(px(8.))
                                                .w(relative((value / peak) as f32))
                                                .bg(series_color(provider, pal)),
                                        ),
                                    )
                                }),
                        )
                        .child(div().w(px(96.)).flex_none().flex().justify_end().tabular_nums().child(if model.cost_unknown() {
                            div().text_color(pal.muted_foreground).child("Unpriced")
                        } else {
                            div().child(usd(model.cost_usd))
                        }))
                        .child(
                            div()
                                .w(px(96.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .tabular_nums()
                                .text_color(pal.muted_foreground)
                                .child(share.map(percent).unwrap_or_default()),
                        )
                        .child(
                            div()
                                .w(px(96.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .pr(px(8.))
                                .tabular_nums()
                                .text_color(pal.muted_foreground)
                                .child(tokens(model.tokens as f64)),
                        )
                        .child(super::pane::probe::probe(row_id.to_string())),
                );
            }
            rows.into_any_element()
        } else {
            let mut periods: Vec<&report::Period> = s.periods.iter().collect();
            periods.reverse();
            let mut header: Vec<(String, bool)> = vec![(if hourly { "Hour" } else { "Day" }.to_owned(), true)];
            header.extend(active.iter().map(|p| (p.label().to_owned(), false)));
            header.extend([("Total".to_owned(), false), ("Tokens".to_owned(), false)]);
            let mut rows = div().flex().flex_col().child(head(header));
            if periods.is_empty() {
                rows = rows.child(empty());
            }
            for period in periods {
                let name = match period.hour_start_ms {
                    Some(at) => hour_label(at, h24),
                    None => day_short(&period.day),
                };
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .px(px(8.))
                        .py(px(8.))
                        .border_b_1()
                        .border_color(pal.floating_edge().opacity(0.5))
                        .child(div().flex_1().child(name))
                        .children(active.iter().map(|p| {
                            let i = Provider::ALL.iter().position(|x| x == p).unwrap_or(0);
                            div()
                                .w(px(96.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .tabular_nums()
                                .text_color(pal.muted_foreground)
                                .child(usd(period.by_provider[i].0))
                        }))
                        .child(div().w(px(96.)).flex_none().flex().justify_end().tabular_nums().child(usd(period.cost_usd)))
                        .child(
                            div()
                                .w(px(96.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .tabular_nums()
                                .text_color(pal.muted_foreground)
                                .child(tokens(period.tokens as f64)),
                        ),
                );
            }
            rows.into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(div().flex().items_center().justify_between().gap(px(12.)).child(heading("Breakdown", pal)).child(toggle))
            .child(probed("chat-usage-table", table))
            .into_any_element()
    }

    /// Ours: each session, our chats by title (opening them), the rest as
    /// sessions outside the app.
    fn render_chats(&self, tokens_metric: bool, pal: &::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let sessions = &self.summary.sessions_list;
        let mut list: Vec<&report::SessionTotals> = sessions.iter().collect();
        if tokens_metric {
            list.sort_by(|a, b| b.tokens.cmp(&a.tokens));
        }
        let ours = list.iter().filter(|x| self.chats.contains_key(&x.session_id)).count();
        let shown = if self.all_chats { list.len() } else { list.len().min(12) };
        let h24 = hours24(cx);
        let now = now_ms();
        let mut rows = div().flex().flex_col();
        for (index, session) in list.iter().take(shown).enumerate() {
            let provider = session.provider.unwrap_or(Provider::Codex);
            let chat = self.chats.get(&session.session_id).cloned();
            let title = chat
                .as_ref()
                .map(|(_, t)| t.clone())
                .unwrap_or_else(|| format!("{} session {}", provider.label(), session.session_id.chars().take(8).collect::<String>()));
            let detail = format!("{}{}", if chat.is_some() { "" } else { "Outside Notolibra · " }, session.models.join(", "));
            let id = SharedString::from(format!("chat-usage-chat-{index}"));
            let last = if now - session.last_ms < 24 * 3_600_000 {
                super::pane::select::clock(session.last_ms, h24)
            } else {
                day_short(&chat_model::usage::aggregate::local_day(session.last_ms))
            };
            let mut row = div()
                .id(id.clone())
                .relative()
                .flex()
                .items_center()
                .gap(px(16.))
                .px(px(8.))
                .py(px(8.))
                .border_b_1()
                .border_color(pal.floating_edge().opacity(0.5))
                .child(mark(provider, 14., pal))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().text_color(if chat.is_some() { pal.foreground } else { pal.muted_foreground }).child(title))
                        .child(label(detail, pal).truncate()),
                )
                .child(div().w(px(96.)).flex_none().flex().justify_end().tabular_nums().child(if session.cost_unknown() {
                    "Unpriced".to_owned()
                } else {
                    usd(session.cost_usd)
                }))
                .child(
                    div()
                        .w(px(96.))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .tabular_nums()
                        .text_color(pal.muted_foreground)
                        .child(tokens(session.tokens as f64)),
                )
                .child(div().w(px(80.)).flex_none().flex().justify_end().text_color(pal.muted_foreground).child(last))
                .child(super::pane::probe::probe(id.to_string()));
            if let Some((chat, _)) = chat {
                row = row
                    .cursor_pointer()
                    .hover(|d| d.bg(pal.hover))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_chat(chat.clone(), window, cx)));
            }
            rows = rows.child(row);
        }
        if list.is_empty() {
            rows =
                rows.child(div().py(px(24.)).flex().justify_center().text_color(pal.muted_foreground).child("No activity in this window."));
        }
        let more = (list.len() > 12).then(|| {
            let text = if self.all_chats { "Show fewer".to_owned() } else { format!("Show all {}", list.len()) };
            ::ui::Button::new("chat-usage-chats-more").label(text).ghost().small().on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.all_chats = !this.all_chats;
                cx.notify();
            }))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .child(heading("By chat", pal))
                    .child(label(format!("{} of {} sessions are chats here", count(ours as f64), count(list.len() as f64)), pal)),
            )
            .child(probed("chat-usage-chats", rows))
            .children(more)
            .into_any_element()
    }

    fn render_footer(&self, snapshot: &Snapshot, pal: &::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let h24 = hours24(cx);
        let prices = match (snapshot.pricing, snapshot.rates_fetched_at) {
            (PricingStatus::Unavailable, _) => "Model prices unavailable".to_owned(),
            (_, Some(at)) => format!("Prices from LiteLLM’s public table, {}", super::pane::select::clock(at, h24)),
            _ => "Prices from LiteLLM’s public table".to_owned(),
        };
        let read = format!("Read from the CLIs’ transcripts on this Mac in {} ms", snapshot.scan_ms);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .pt(px(8.))
            .border_t_1()
            .border_color(pal.floating_edge())
            .child(label(format!("{read} · {prices}"), pal))
            .child(probed(
                "chat-usage-prices",
                ::ui::Button::new("chat-usage-prices")
                    .label("Custom model prices")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| super::usage_prices::open(None, window, cx))),
            ))
            .into_any_element()
    }

    fn open_model(&mut self, provider: Provider, model: String, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.entity();
        let view = cx.new(|cx| ModelDialog { page, provider, model, hover: None, focus_handle: cx.focus_handle() });
        let shown = view.clone();
        ::ui::open_dialog(window, cx, move |_, _| ::ui::Dialog::new("chat-usage-model").bare(px(0.)).width(px(760.)).child(shown.clone()));
        let handle = view.read(cx).focus_handle.clone();
        handle.focus(window, cx);
    }

    // ---- limits

    fn render_limits(&self, wide: bool, pal: &::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(hub) = self.hub.clone() else {
            return label("Limits show once a chat has started Codex or Claude Code.", pal).into_any_element();
        };
        let now = self.limits_now;
        let h24 = hours24(cx);
        let (reads, reset) = {
            let service = &hub.read(cx).service;
            (service.limit_reads.clone(), service.reset_credit.clone())
        };
        let mut cards = Vec::new();
        for provider in Provider::ALL.into_iter().filter(|p| !self.prefs.hidden_providers.contains(p)) {
            let limits = hub.read(cx).service.engine().limits(provider.id()).cloned();
            let read = reads.get(&provider.id()).cloned();
            let mut card = div().flex().flex_col().gap(px(12.)).p(px(16.)).rounded(px(10.)).border_1().border_color(pal.floating_edge());
            let plan = limits.as_ref().and_then(|l| l.plan.clone());
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(mark(provider, 16., pal))
                    .child(heading(provider.label(), pal))
                    .children(plan.map(|p| label(p, pal))),
            );
            match (&limits, &read) {
                (Some(limits), _) if !limits.windows.is_empty() => {
                    let rows = limits.windows.iter().map(|w| {
                        let left = report::remaining_percent(w);
                        let pace_left = report::pace_remaining_percent(w, now);
                        let pace = report::pace(w, now);
                        let resets = report::resets_in(w, now);
                        let mut tip = format!("{left}% left");
                        if let Some(p) = pace_left {
                            tip.push_str(&format!(" · {p}% of the window left\nThe line is where even spending would be."));
                        }
                        if let Some(at) = w.resets_at {
                            tip.push_str(&format!(
                                "\nResets {}{}",
                                upcoming(at, now, h24),
                                resets.as_ref().map(|r| format!(" · {r}")).unwrap_or_default()
                            ));
                        }
                        let pace_icon = pace.map(|p| {
                            let icon = match p {
                                Pace::Ahead => "trending-up",
                                Pace::On => "gauge",
                                Pace::Under => "trending-down",
                            };
                            div()
                                .id(SharedString::from(format!("chat-usage-pace-{}-{}", provider.key(), w.id)))
                                .child(::ui::Icon::new(icon).size_px(px(14.)).color(pal.muted_foreground))
                                .tooltip(::ui::tip(p.label()))
                        });
                        let bar =
                            ::ui::LimitBar::new(SharedString::from(format!("chat-usage-limit-{}-{}", provider.key(), w.id)), left as f32)
                                .pace(pace_left.map(|p| p as f32))
                                .color(series_color(provider, pal))
                                .tooltip(tip);
                        let head = div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_style(::ui::Type::Small)
                            .w(px(if wide { 176. } else { 140. }))
                            .flex_none()
                            .child(div().truncate().text_color(pal.muted_foreground).child(w.label()))
                            .child(div().ml_auto().font_weight(FontWeight::MEDIUM).tabular_nums().child(format!("{left}% left")));
                        let tail = div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .w(px(150.))
                            .flex_none()
                            .text_style(::ui::Type::Small)
                            .text_color(pal.muted_foreground)
                            .tabular_nums()
                            .children(pace_icon)
                            .child(div().ml_auto().whitespace_nowrap().child(resets.unwrap_or_default()));
                        probed(
                            &format!("chat-usage-limit-{}-{}", provider.key(), w.id),
                            div()
                                .flex()
                                .items_center()
                                .gap(px(16.))
                                .child(head)
                                .child(div().flex_1().min_w(px(48.)).child(bar))
                                .child(tail),
                        )
                    });
                    card = card.children(rows);
                    if provider == Provider::Codex {
                        card = card.children(self.reset_credits(limits.reset_credits, &reset, pal, cx));
                    }
                }
                (_, Some(LimitRead::Failed(message))) => card = card.child(label(message.clone(), pal)),
                (_, Some(LimitRead::Loading)) => card = card.child(label("Reading the account’s limits…", pal)),
                _ => card = card.child(label("No limits reported yet.", pal)),
            }
            if limits.as_ref().is_some_and(|l| l.checked_at > 0) {
                card = card.child(
                    label(format!("Checked {}", super::pane::select::clock(limits.as_ref().unwrap().checked_at, h24)), pal)
                        .text_size(px(11.)),
                );
            }
            cards.push(probed(&format!("chat-usage-limits-{}", provider.key()), card).into_any_element());
        }
        if cards.is_empty() {
            return label("No provider shown reports subscription limits.", pal).into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(cards)
            .child(label("Claude Code’s reset credits aren’t offered here: they’re redeemed through Anthropic’s web API with your login’s token, which Notolibra doesn’t hold.", pal).text_size(px(11.)))
            .into_any_element()
    }

    /// Codex's banked reset credits and "Use reset" (T3's `ResetCredits`).
    fn reset_credits(
        &self,
        credits: Option<i64>,
        reset: &Option<Option<Result<String, String>>>,
        pal: &::ui::Colors,
        _cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let available = credits.unwrap_or(0);
        let status = match reset {
            Some(Some(Ok(outcome))) => Some(
                match outcome.as_str() {
                    "reset" => "Reset applied. Your windows have cleared.",
                    "nothingToReset" => "Nothing to reset right now.",
                    "noCredit" => "No reset credit left.",
                    "alreadyRedeemed" => "That credit was already redeemed.",
                    _ => "Codex answered something unexpected.",
                }
                .to_owned(),
            ),
            Some(Some(Err(message))) => Some(message.clone()),
            _ => None,
        };
        if available == 0 && status.is_none() {
            return None;
        }
        let busy = matches!(reset, Some(None));
        let hub = self.hub.clone()?;
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(12.))
                .gap_y(px(4.))
                .text_style(::ui::Type::Small)
                .text_color(pal.muted_foreground)
                .child(div().tabular_nums().child(if available == 0 { "No reset credits banked".to_owned() } else { format!("{available} {} banked", if available == 1 { "reset credit" } else { "reset credits" }) }))
                .when(available > 0, |d| {
                    d.child(probed(
                        "chat-usage-use-reset",
                        ::ui::Button::new("chat-usage-use-reset").label(if busy { "Using…" } else { "Use reset" }).outline().xsmall().disabled(busy).on_click(move |_, window, cx| {
                            let hub = hub.clone();
                            ::ui::confirm(
                                window,
                                cx,
                                ::ui::Confirm::new("chat-usage-reset", "Use a reset credit?").description("This redeems one credit on your account and clears the current rate-limit windows. It cannot be undone.").confirm("Use credit"),
                                move |_, cx| hub.update(cx, |hub, cx| {
                                    hub.service.use_reset_credit();
                                    cx.notify();
                                }),
                            );
                        }),
                    ))
                })
                .children(status.map(|s| div().text_color(pal.foreground).child(s)))
                .into_any_element(),
        )
    }
}

// ---------------------------------------------------------------- share bars

fn token_types(t: &chat_model::usage::Totals, pal: &::ui::Colors) -> ::ui::ShareBar {
    ::ui::ShareBar::new("chat-usage-token-types", "Tokens by type", token_count())
        .part("Input", t.uncached_input as f64, ink(pal, 0.6))
        .part("Cache read", t.cached_input as f64, ink(pal, 0.3))
        .part("Cache write", t.cache_creation as f64, ink(pal, 0.72))
        .part("Output", t.output as f64, ink(pal, 1.))
}

fn cost_types(s: &Summary, pal: &::ui::Colors) -> ::ui::ShareBar {
    let c = &s.category;
    ::ui::ShareBar::new("chat-usage-cost-types", "Cost by type", money())
        .part("Input", c.split.input, ink(pal, 0.6))
        .part("Cache read", c.split.cache_read, ink(pal, 0.3))
        .part("Cache write", c.split.cache_write, ink(pal, 0.72))
        .part("Output", c.split.output, ink(pal, 1.))
        .part("Other", if c.unsplit >= 0.005 { c.unsplit } else { 0. }, ink(pal, 0.44))
}

fn speed_costs(s: &Summary, pal: &::ui::Colors) -> ::ui::ShareBar {
    ::ui::ShareBar::new("chat-usage-speed", "Cost by speed", money())
        .part("Standard", s.speed.standard, ink(pal, 0.34))
        .part("Fast", s.speed.fast, ink(pal, 0.66))
        .part("Ultrafast", s.speed.ultrafast, ink(pal, 1.))
        .aside(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_style(::ui::Type::Small)
                .text_color(pal.muted_foreground)
                .child("Premium")
                .child(div().text_color(pal.foreground).tabular_nums().child(usd(s.speed.premium))),
        )
}

// ---------------------------------------------------------------- a model

/// One model's figures (T3's `UsageModelDialog`).
pub struct ModelDialog {
    page: Entity<UsagePage>,
    pub provider: Provider,
    pub model: String,
    hover: Option<usize>,
    focus_handle: FocusHandle,
}

impl Render for ModelDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let page = self.page.read(cx);
        let Some(snapshot) = page.snapshot.as_ref() else { return div().into_any_element() };
        let usage = report::summarize(&snapshot.buckets, Filter { hidden: &[], model: Some((self.provider, &self.model)) });
        let all = page
            .summary
            .models
            .iter()
            .find(|m| m.provider == Some(self.provider) && m.model == self.model)
            .cloned()
            .unwrap_or_else(|| usage.models.first().cloned().unwrap_or_default());
        let unknown = all.cost_unknown();
        let tokens_metric = unknown || page.prefs.metric == Metric::Tokens;
        let mut stats =
            vec![("Cost", if unknown { "Unpriced".to_owned() } else { usd(all.cost_usd) }), ("Tokens", tokens(all.tokens as f64))];
        if let Some(per) = all.cost_per_million() {
            stats.push(("Per 1M tokens", usd(per)));
        }
        if let Some(hit) = all.cache_hit_rate() {
            stats.push(("Cache hit", percent(hit)));
        }
        let window = &snapshot.window;
        let h24 = hours24(cx);
        let (periods, keys): (Vec<SharedString>, Vec<(String, Option<i64>)>) = match window.hours {
            Some(_) => {
                let starts = window.hour_starts();
                (starts.iter().map(|h| hour_label(*h, h24).into()).collect(), starts.iter().map(|h| (String::new(), Some(*h))).collect())
            }
            None => {
                let days = window.days_list();
                (days.iter().map(|d| day_short(d).into()).collect(), days.iter().map(|d| (d.clone(), None)).collect())
            }
        };
        let hourly = window.hours.is_some();
        let by: HashMap<(String, Option<i64>), &report::Period> =
            usage.periods.iter().map(|p| ((if hourly { String::new() } else { p.day.clone() }, p.hour_start_ms), p)).collect();
        let values = keys.iter().map(|k| by.get(k).map_or(0., |p| if tokens_metric { p.tokens as f64 } else { p.cost_usd })).collect();
        let chart = ::ui::AreaChart::new("chat-usage-model-chart", if tokens_metric { token_count() } else { money() })
            .periods(periods)
            .hover(self.hover)
            .height(px(180.))
            .on_hover(cx.listener(|this, hover: &Option<usize>, _, cx| {
                this.hover = *hover;
                cx.notify_visual();
            }));
        let chart = chart.series(::ui::Series {
            label: self.provider.label().into(),
            color: series_color(self.provider, &pal),
            values,
            loading: false,
        });
        let mut bars: Vec<AnyElement> = Vec::new();
        if !unknown {
            bars.push(cost_types(&usage, &pal).into_any_element());
        }
        bars.push(token_types(&all.totals, &pal).into_any_element());
        if usage.speed.fast + usage.speed.ultrafast > 0. {
            bars.push(speed_costs(&usage, &pal).into_any_element());
        }
        let unpriced = all.unpriced_tokens;
        let model = self.model.clone();
        div()
            .id("chat-usage-model-dialog")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .gap(px(24.))
            .p(px(24.))
            .font_family(::ui::FONT)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(mark(self.provider, 20., &pal))
                            .child(div().text_style(::ui::Type::Heading).child(self.model.clone())),
                    )
                    .child(label(
                        format!(
                            "{}{}",
                            self.provider.label(),
                            if unknown { String::new() } else { format!(" · {} of cost", percent(all.cost_share)) }
                        ),
                        &pal,
                    )),
            )
            .child(probed(
                "chat-usage-model-stats",
                div().flex().flex_wrap().gap_x(px(24.)).gap_y(px(16.)).children(stats.into_iter().map(|(name, value)| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .min_w(px(140.))
                        .child(label(name, &pal))
                        .child(div().text_size(px(24.)).line_height(px(32.)).font_weight(FontWeight::SEMIBOLD).tabular_nums().child(value))
                })),
            ))
            .child(chart)
            .child(div().flex().flex_wrap().gap_x(px(40.)).gap_y(px(32.)).children(bars.into_iter().map(|b| div().w(px(320.)).child(b))))
            .when(unpriced > 0., |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pt(px(12.))
                        .border_t_1()
                        .border_color(pal.floating_edge())
                        .child(label(format!("{} tokens have no known price", tokens(unpriced)), &pal))
                        .child(probed(
                            "chat-usage-set-price",
                            ::ui::Button::new("chat-usage-set-price").label("Set price").primary().small().on_click(
                                move |_, window, cx| {
                                    ::ui::close_dialog(window, cx);
                                    super::usage_prices::open(Some(model.clone()), window, cx);
                                },
                            ),
                        )),
                )
            })
            .into_any_element()
    }
}

/// The open model dialog's (provider, model), for the checks.
pub fn shown_model(view: &Entity<ModelDialog>, cx: &App) -> (Provider, String) {
    let dialog = view.read(cx);
    (dialog.provider, dialog.model.clone())
}

/// The page's provider for a chat's (OpenCode and Antigravity keep no
/// transcripts this page reads).
#[allow(dead_code)]
fn provider_of(id: ProviderId) -> Option<Provider> {
    match id {
        ProviderId::Codex => Some(Provider::Codex),
        ProviderId::Claude => Some(Provider::Claude),
        ProviderId::OpenCode | ProviderId::Antigravity => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Metric, Prefs, Provider, upcoming};

    #[test]
    fn kept_choices_default_to_limits_and_thirty_days_and_reject_odd_periods() {
        assert_eq!(Prefs::default(), Prefs { metric: Metric::Limits, window_days: 30, hidden_providers: vec![] });
        let read: Prefs = serde_json::from_str(r#"{"metric":"tokens","windowDays":7,"hiddenProviders":["claude"]}"#).unwrap();
        assert_eq!((read.metric, read.window_days, read.hidden_providers), (Metric::Tokens, 7, vec![Provider::Claude]));
    }

    #[test]
    fn reset_times_read_as_the_time_format_says() {
        use chrono::TimeZone as _;
        let now = chrono::Local.with_ymd_and_hms(2026, 11, 5, 9, 0, 0).unwrap().timestamp_millis();
        let at = |d: u32, h: u32, m: u32| chrono::Local.with_ymd_and_hms(2026, 11, d, h, m, 0).unwrap().timestamp_millis();
        assert_eq!(upcoming(at(5, 16, 30), now, false), "4:30 PM");
        assert_eq!(upcoming(at(5, 16, 30), now, true), "16:30");
        assert_eq!(upcoming(at(6, 8, 5), now, true), "tomorrow 08:05");
        assert_eq!(upcoming(at(9, 8, 5), now, false), "Mon 8:05 AM");
        assert_eq!(upcoming(at(20, 8, 5), now, false), "Nov 20, 8:05 AM");
    }
}
