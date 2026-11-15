//! The Usage page (`NOTOLIBRA_CHAT_TEST=usage`; `chat_model::usage`,
//! `chat_runtime::usage`, `chat/usage_page.rs`, `chat/usage_prices.rs`),
//! through real key and mouse events, on fixture transcript folders this
//! check writes (never the real `~/.codex` or `~/.claude`) and a fixture
//! price table (never the network):
//! - ⌥⌘U opens it; Limits first (the kept default), the fake Codex's
//!   windows with their pace, and "Use reset" redeems a credit;
//! - C, T, L and 1–4 switch the measure and the period; every section is
//!   drawn; the figures are the fixtures' exactly: Claude's repeated blocks
//!   and forked copies count once, a resumed Codex rollout's copied request
//!   once, a fast request at its tier, an unknown model unpriced;
//! - a model's dialog, its "Set price", a refused and then a saved custom
//!   price, priced into the totals;
//! - a grown rollout read again from where it stopped, the rest from the
//!   cache; a chat of ours opened from By chat; Esc closes; the choices are
//!   kept; pictures wide and narrow, in a dark and a light theme.

use crate::checks::chat::check::*;
use chat_model::Role;
use chat_model::usage::Provider;
#[allow(unused_imports)]
use gpui_kit::*;
use std::path::Path;

use crate::checks::code::check::{ALT, CMD};
const U: u16 = 32;
const C: u16 = 8;
const T: u16 = 17;
const L: u16 = 37;
const R: u16 = 15;
const DIGITS: [u16; 4] = [18, 19, 20, 21];
const RETURN: u16 = 36;
const ESCAPE: u16 = 53;

/// The chat of ours whose Codex session is in the fixtures.
pub const FIXTURE_CHAT: &str = "05a9e000-0000-4000-8000-000000000001";
const CODEX_SESSION: &str = "usage-codex-1";

fn iso(at: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at).unwrap().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

const HOUR: i64 = 3_600_000;

fn counts(input: i64, cached: i64, output: i64) -> serde_json::Value {
    json!({ "input_tokens": input, "cached_input_tokens": cached, "output_tokens": output, "reasoning_output_tokens": 0, "total_tokens": input + output })
}

fn token_count(at: i64, last: serde_json::Value, total: serde_json::Value) -> String {
    json!({ "type": "event_msg", "timestamp": iso(at), "payload": { "type": "token_count", "info": { "last_token_usage": last, "total_token_usage": total } } }).to_string()
}

fn claude_line(at: i64, session: &str, message: &str, model: &str, usage: serde_json::Value) -> String {
    json!({ "type": "assistant", "timestamp": iso(at), "sessionId": session, "requestId": format!("req_{message}"), "message": { "id": format!("msg_{message}"), "model": model, "usage": usage } }).to_string()
}

/// The request appended for the incremental rescan.
pub fn grown_line(now: i64) -> String {
    token_count(now - HOUR / 2, counts(1000, 0, 100), counts(31_000, 19_000, 1600))
}

/// The fixture folders, prices and our chat, written before the app reads anything.
pub fn seed(root: &Path, store: &chat_store::ThreadStore, vault: &str) {
    let now = now_ms();
    let codex = root.join("codex/2026/11/05");
    let claude = root.join("claude/vault");
    let _ = std::fs::remove_dir_all(root);
    std::fs::create_dir_all(&codex).unwrap();
    std::fs::create_dir_all(&claude).unwrap();
    let (t1, t2, t3) = (now - 3 * HOUR, now - 3 * HOUR + 10 * 60_000, now - HOUR);
    let meta =
        json!({ "type": "session_meta", "timestamp": iso(t1), "payload": { "type": "session_meta", "id": CODEX_SESSION } }).to_string();
    let context =
        json!({ "type": "turn_context", "timestamp": iso(t1), "payload": { "type": "turn_context", "model": "gpt-5.5" } }).to_string();
    let a = token_count(t1 + 5000, counts(10_000, 4000, 500), counts(10_000, 4000, 500));
    let b = token_count(t2, counts(20_000, 15_000, 1000), counts(30_000, 19_000, 1500));
    std::fs::write(codex.join("rollout-a.jsonl"), [meta.clone(), context.clone(), a.clone(), b].join("\n") + "\n").unwrap();
    // The session resumed in a second rollout: its first request copied, then a new one.
    let c = token_count(t3, counts(5000, 0, 200), counts(5000, 0, 200));
    std::fs::write(codex.join("rollout-b.jsonl"), [meta, context, a, c].join("\n") + "\n").unwrap();
    // Claude: one message's two blocks, a fast request, an unpriced model; a fork's copy and one more, 30 hours ago.
    let t4 = now - 5 * HOUR;
    let opus =
        json!({ "input_tokens": 1000, "cache_read_input_tokens": 20_000, "cache_creation_input_tokens": 2000, "output_tokens": 800 });
    let lines = [
        claude_line(t4, "usage-claude-1", "1", "claude-opus-5-5", opus.clone()),
        claude_line(t4, "usage-claude-1", "1", "claude-opus-5-5", opus.clone()),
        claude_line(
            t4 + 60_000,
            "usage-claude-1",
            "2",
            "claude-opus-5-5",
            json!({ "input_tokens": 500, "output_tokens": 100, "speed": "fast" }),
        ),
        claude_line(t4 + 120_000, "usage-claude-1", "3", "kimi-k3", json!({ "input_tokens": 3000, "output_tokens": 400 })),
    ];
    std::fs::write(claude.join("usage-claude-1.jsonl"), lines.join("\n") + "\n").unwrap();
    let fork = [
        claude_line(t4, "usage-claude-2", "1", "claude-opus-5-5", opus),
        claude_line(now - 30 * HOUR, "usage-claude-2", "4", "claude-opus-5-5", json!({ "input_tokens": 100, "output_tokens": 50 })),
    ];
    std::fs::write(claude.join("usage-claude-2.jsonl"), fork.join("\n") + "\n").unwrap();
    // LiteLLM's shape, two models.
    let rates = json!({
        "gpt-5.5": { "input_cost_per_token": 1e-6, "output_cost_per_token": 8e-6, "cache_read_input_token_cost": 1e-7 },
        "claude-opus-5-5": { "input_cost_per_token": 5e-6, "output_cost_per_token": 25e-6, "cache_read_input_token_cost": 5e-7, "cache_creation_input_token_cost": 6.25e-6, "provider_specific_entry": { "fast": 2 } },
    });
    std::fs::write(root.join("rates.json"), rates.to_string()).unwrap();
    // A chat of ours on that Codex session.
    let meta: ThreadMeta = serde_json::from_value(json!({ "id": FIXTURE_CHAT, "vault": vault, "title": "Usage fixture chat", "createdAt": now - 4 * HOUR, "updatedAt": now - HOUR, "settings": { "provider": "codex", "mode": "approval-required" }, "status": "idle", "linksMigrated": true, "providerThreadId": CODEX_SESSION })).unwrap();
    let message = Arc::new(ChatMessage {
        id: "usage-u".into(),
        role: Role::User,
        text: "Plan the garden".into(),
        created_at: now - 4 * HOUR,
        turn_id: None,
        streaming: None,
        steer: None,
        context: None,
        workspace: None,
        images: None,
        files: None,
    });
    let _ = store.snapshot(&ThreadRecord { meta, messages: vec![message], activities: Vec::new(), turns: Vec::new() });
    // SAFETY: set before the chat runtime and the Usage page start.
    unsafe {
        std::env::set_var("NOTOLIBRA_USAGE_CODEX_DIR", root.join("codex"));
        std::env::set_var("NOTOLIBRA_USAGE_CLAUDE_DIR", root.join("claude"));
        std::env::set_var("NOTOLIBRA_USAGE_RATES", root.join("rates.json"));
    }
}

fn page(cx: &mut AsyncApp) -> Option<Entity<crate::chat::usage_page::UsagePage>> {
    cx.update(|cx| crate::chat::usage_page::current(cx))
}

/// The page's figures: (cost, tokens, sessions, unpriced share, read files per provider).
fn figures(cx: &mut AsyncApp) -> Option<(f64, i64, usize, f64, Vec<u32>)> {
    let page = page(cx)?;
    cx.update(|cx| {
        let page = page.read(cx);
        let s = &page.summary;
        let reads = page.snapshot.as_ref()?.sources.iter().map(|s| s.read_files).collect();
        Some((s.cost_usd, s.tokens, s.sessions, s.unpriced_share, reads))
    })
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

async fn press(r: &Run, code: u16, chars: &str, modifiers: usize, cx: &mut AsyncApp) {
    r.d.key(code, chars, modifiers);
    r.d.frames(150, cx).await;
}

async fn click(r: &Run, name: &str, cx: &mut AsyncApp) -> bool {
    r.d.frames(120, cx).await;
    match crate::chat::pane::probe::probed(name) {
        Some(at) => {
            crate::checks::chat::check::keys::click(r, at.center(), cx).await;
            r.d.frames(120, cx).await;
            true
        }
        None => false,
    }
}

/// Waits for an answer after `asked`, the page done reading.
async fn answered(r: &Run, cx: &mut AsyncApp, check: impl Fn(&crate::chat::usage_page::UsagePage) -> bool) -> bool {
    r.d.until(10_000, cx, |cx| {
        page(cx).is_some_and(|p| {
            cx.update(|cx| {
                let p = p.read(cx);
                !p.busy() && p.snapshot.is_some() && check(p)
            })
        })
    })
    .await
    .is_some()
}

pub async fn usage_steps(r: &mut Run, pane: &Entity<ChatPane>, root: &Path, cx: &mut AsyncApp) {
    let dirs = chat_runtime::usage::Dirs::from_env();
    r.d.ok(
        "the hidden run reads only the fixture folders",
        dirs.codex.as_deref() == Some(&root.join("codex")) && dirs.claude.as_deref() == Some(&root.join("claude")),
        format!("{dirs:?}"),
    );
    let support = crate::vaults::support_dir().map(Path::to_owned).unwrap_or_default();
    let _ = std::fs::remove_dir_all(support.join("usage"));

    // ---- ⌥⌘U, Limits first ----
    r.focus(pane, cx);
    press(r, U, "u", CMD | ALT, cx).await;
    let opened = r.d.until(5000, cx, |cx| page(cx).is_some()).await.is_some();
    let metric = page(cx).map(|p| cx.update(|cx| p.read(cx).prefs.metric));
    r.d.ok(
        "⌥⌘U opens the Usage page, on Limits at first (T3's default)",
        opened && metric == Some(crate::chat::usage_page::Metric::Limits),
        format!("{metric:?}"),
    );
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    let windows =
        r.d.until(8000, cx, |cx| {
            cx.update(|cx| {
                hub.read(cx)
                    .service
                    .engine()
                    .limits(chat_model::ProviderId::Codex)
                    .is_some_and(|l| l.windows.len() == 2 && l.reset_credits == Some(1))
            })
        })
        .await
        .is_some();
    r.d.frames(200, cx).await;
    let bars = crate::chat::pane::probe::probed("chat-usage-limit-codex-primary").is_some()
        && crate::chat::pane::probe::probed("chat-usage-limit-codex-secondary").is_some();
    r.d.ok("Limits shows the Codex account's two windows with their bars", windows && bars, format!("windows {windows} bars {bars}"));
    r.d.shot("usage-limits", None, cx).await;
    let pressed = click(r, "chat-usage-use-reset", cx).await;
    r.d.frames(300, cx).await;
    press(r, RETURN, "\r", 0, cx).await;
    let reset =
        r.d.until(8000, cx, |cx| cx.update(|cx| matches!(&hub.read(cx).service.reset_credit, Some(Some(Ok(o))) if o == "reset")))
            .await
            .is_some();
    let logged = std::fs::read_to_string(&r.log).unwrap_or_default().contains("account/rateLimitResetCredit/consume");
    r.d.ok(
        "Use reset asks first, then redeems one credit with an idempotency key",
        pressed && reset && logged,
        format!("pressed {pressed} reset {reset} logged {logged}"),
    );

    // ---- C: cost, every section ----
    r.focus_page(cx);
    press(r, C, "c", 0, cx).await;
    let read = answered(r, cx, |_| true).await;
    let shown = figures(cx);
    // Codex: 10,500 + 21,000 + 5,200 tokens, $0.0315; Claude: 23,800 + 600 (fast) + 3,400 (unpriced) + 150, $0.05925.
    let exact = shown.as_ref().is_some_and(|(cost, tokens, sessions, unpriced, _)| {
        close(*cost, 0.09075) && *tokens == 64_650 && *sessions == 3 && close(*unpriced, 1. / 7.)
    });
    r.d.ok(
        "C shows cost: the fixtures' figures exactly, repeats and copies counted once, the fast request at its tier, kimi unpriced",
        read && exact,
        format!("{shown:?}"),
    );
    r.d.frames(200, cx).await;
    let sections = [
        "chat-usage-total",
        "chat-usage-provider-codex",
        "chat-usage-provider-claude",
        "chat-usage-chart",
        "chat-usage-totals",
        "chat-usage-shares",
        "chat-usage-table",
        "chat-usage-chats",
        "chat-usage-prices",
    ];
    let missing: Vec<&str> = sections.iter().copied().filter(|s| crate::chat::pane::probe::probed(s).is_none()).collect();
    r.d.ok(
        "every section is drawn: total, providers, chart, totals, shares, breakdown, by chat, prices",
        missing.is_empty(),
        format!("missing {missing:?}"),
    );
    r.d.shot("usage-cost", None, cx).await;

    // ---- T, then the periods ----
    r.focus_page(cx);
    press(r, T, "t", 0, cx).await;
    let tokens = page(cx).map(|p| cx.update(|cx| p.read(cx).prefs.metric));
    r.d.ok("T shows tokens", tokens == Some(crate::chat::usage_page::Metric::Tokens), format!("{tokens:?}"));
    r.d.shot("usage-tokens", None, cx).await;
    r.focus_page(cx);
    press(r, DIGITS[0], "1", 0, cx).await;
    let hourly = answered(r, cx, |p| p.snapshot.as_ref().is_some_and(|s| s.window.hours.is_some())).await;
    let day = figures(cx);
    r.d.ok(
        "1: the past 24 hours by hour, the 30-hour-old request left out",
        hourly && day.as_ref().is_some_and(|f| f.1 == 64_500 && close(f.0, 0.089)),
        format!("{day:?}"),
    );
    r.d.shot("usage-24h", None, cx).await;
    r.focus_page(cx);
    press(r, DIGITS[1], "2", 0, cx).await;
    let week = answered(r, cx, |p| p.snapshot.as_ref().is_some_and(|s| s.window.days == 7)).await;
    r.d.ok("2: seven days", week && figures(cx).is_some_and(|f| f.1 == 64_650), String::new());
    r.focus_page(cx);
    press(r, C, "c", 0, cx).await;

    // ---- providers, breakdown ----
    if let Some(p) = page(cx) {
        p.update(cx, |p, cx| p.toggle_provider(Provider::Claude, cx));
    }
    r.d.frames(100, cx).await;
    let codex_only = figures(cx);
    if let Some(p) = page(cx) {
        p.update(cx, |p, cx| p.show_all_providers(cx));
    }
    r.d.ok(
        "hiding Claude Code leaves Codex's figures alone",
        codex_only.as_ref().is_some_and(|f| f.1 == 36_700 && close(f.0, 0.0315)),
        format!("{codex_only:?}"),
    );
    if let Some(p) = page(cx) {
        p.update(cx, |p, cx| p.set_breakdown(crate::chat::usage_page::Breakdown::Time, cx));
    }
    r.d.frames(150, cx).await;
    let by_day = crate::chat::pane::probe::probed("chat-usage-table").is_some()
        && page(cx).is_some_and(|p| cx.update(|cx| p.read(cx).breakdown == crate::chat::usage_page::Breakdown::Time));
    r.d.shot("usage-by-day", None, cx).await;
    if let Some(p) = page(cx) {
        p.update(cx, |p, cx| p.set_breakdown(crate::chat::usage_page::Breakdown::Model, cx));
    }
    r.d.frames(150, cx).await;
    r.d.ok("Breakdown switches between models and days", by_day, String::new());

    // ---- a model's dialog, Set price, a custom price ----
    let kimi = page(cx).and_then(|p| cx.update(|cx| p.read(cx).summary.models.iter().position(|m| m.model == "kimi-k3")));
    let opened_model = match kimi {
        Some(i) => click(r, &format!("chat-usage-model-{i}"), cx).await,
        None => false,
    };
    r.d.frames(250, cx).await;
    let stats = crate::chat::pane::probe::probed("chat-usage-model-stats").is_some();
    r.d.ok("a model's row opens its dialog: stats, chart, shares", opened_model && stats, format!("row {kimi:?} stats {stats}"));
    r.d.shot("usage-model", None, cx).await;
    let set = click(r, "chat-usage-set-price", cx).await;
    r.d.frames(250, cx).await;
    let dialog = crate::chat::usage_prices::current();
    let first = dialog.as_ref().and_then(|d| cx.update(|cx| d.read(cx).entered(cx).first().map(|e| e.1.0.clone())));
    r.d.ok("Set price opens Custom model prices with the model's row", set && first.as_deref() == Some("kimi-k3"), format!("{first:?}"));
    r.d.shot("usage-prices", None, cx).await;
    if let Some(dialog) = &dialog {
        let d = dialog.clone();
        r.d.with_window(cx, |window, cx| d.update(cx, |d, cx| d.fill(0, ["kimi-k3", "", "-1", "10", "", ""], window, cx)));
        r.d.frames(80, cx).await;
        let saved = r.d.with_window(cx, |window, cx| d.update(cx, |d, cx| d.save(window, cx))).unwrap_or(true);
        let error = cx.update(|cx| d.read(cx).errors.values().next().cloned());
        r.d.ok(
            "a negative price is refused, the row says why",
            !saved && error.as_deref() == Some("Use non-negative numbers for prices."),
            format!("{error:?}"),
        );
        r.d.with_window(cx, |window, cx| d.update(cx, |d, cx| d.fill(0, ["kimi-k3", "", "2", "10", "", ""], window, cx)));
        r.d.frames(80, cx).await;
    }
    let saved = click(r, "chat-usage-price-save", cx).await;
    let priced = answered(r, cx, |p| p.summary.unpriced_share == 0.).await;
    let after = figures(cx);
    let file = std::fs::read_to_string(support.join("usage/prices.json")).unwrap_or_default();
    r.d.ok(
        "Save changes keeps the price and prices kimi-k3 into the totals (+$0.01)",
        saved && priced && after.as_ref().is_some_and(|f| close(f.0, 0.10075)) && file.contains("kimi-k3"),
        format!("{after:?} {file}"),
    );

    // ---- a grown rollout, read from where it stopped ----
    use std::io::Write as _;
    let rollout = root.join("codex/2026/11/05/rollout-a.jsonl");
    let _ = std::fs::OpenOptions::new()
        .append(true)
        .open(&rollout)
        .and_then(|mut f| f.write_all(format!("{}\n", grown_line(now_ms())).as_bytes()));
    r.focus_page(cx);
    press(r, R, "r", 0, cx).await;
    let grown = answered(r, cx, |p| p.summary.tokens == 64_650 + 1100).await;
    let reads = figures(cx).map(|f| f.4);
    r.d.ok(
        "R reads again: only the grown rollout is read, the rest from the cache",
        grown && reads.as_deref() == Some(&[1, 0][..]),
        format!("{reads:?}"),
    );
    r.d.ok("the scan cache is kept in the support folder", support.join("usage/scan-cache.json").exists(), String::new());

    // ---- pictures: narrow, and a light theme ----
    let before = r.d.with_window(cx, |window, _| window.viewport_size()).unwrap_or(size(px(1400.), px(900.)));
    r.d.with_window(cx, |window, _| window.resize(size(px(760.), before.height)));
    r.d.frames(400, cx).await;
    let narrow = crate::chat::pane::probe::probed("chat-usage-period").is_some_and(|b| f32::from(b.size.width) < 220.);
    r.d.shot("usage-narrow", None, cx).await;
    r.d.with_window(cx, |window, _| window.resize(before));
    r.d.frames(300, cx).await;
    let _ = cx.update(|cx| {
        crate::appearance::save("theme", note_model::settings::SettingValue::Id(note_model::palette::ThemeId::Solarized.id().into()), cx)
    });
    r.d.frames(400, cx).await;
    r.d.shot("usage-cost-solarized", None, cx).await;
    r.focus_page(cx);
    press(r, L, "l", 0, cx).await;
    r.d.frames(300, cx).await;
    r.d.shot("usage-limits-solarized", None, cx).await;
    let _ = cx.update(|cx| {
        crate::appearance::save("theme", note_model::settings::SettingValue::Id(note_model::palette::ThemeId::SecondBrain.id().into()), cx)
    });
    r.focus_page(cx);
    press(r, C, "c", 0, cx).await;
    r.d.frames(300, cx).await;
    r.d.ok("narrow, the period and measure become menus", narrow, String::new());

    // ---- By chat: ours opens ----
    if let Some(p) = page(cx) {
        p.update(cx, |p, cx| p.scroll_to_end(cx));
    }
    r.d.frames(300, cx).await;
    r.d.shot("usage-by-chat", None, cx).await;
    let row = page(cx).and_then(|p| {
        cx.update(|cx| {
            let p = p.read(cx);
            p.summary.sessions_list.iter().position(|s| p.chat_of(&s.session_id).is_some_and(|(id, _)| id == FIXTURE_CHAT))
        })
    });
    let pressed = match row {
        Some(i) => click(r, &format!("chat-usage-chat-{i}"), cx).await,
        None => false,
    };
    let closed = r.d.until(5000, cx, |cx| page(cx).is_none()).await.is_some();
    let shown = r.d.until(5000, cx, |cx| cx.update(|cx| pane.read(cx).thread_id() == Some(FIXTURE_CHAT))).await.is_some();
    r.d.ok(
        "a chat of ours in By chat opens it, the page closing",
        pressed && closed && shown,
        format!("row {row:?} closed {closed} shown {shown}"),
    );

    // ---- kept choices, Esc ----
    r.focus(pane, cx);
    press(r, U, "u", CMD | ALT, cx).await;
    let again = r.d.until(5000, cx, |cx| page(cx).is_some()).await.is_some();
    let kept = page(cx).map(|p| cx.update(|cx| (p.read(cx).prefs.metric, p.read(cx).prefs.window_days)));
    r.d.ok(
        "opened again, it keeps the measure and the period",
        again && kept == Some((crate::chat::usage_page::Metric::Cost, 7)),
        format!("{kept:?}"),
    );
    press(r, ESCAPE, "\u{1b}", 0, cx).await;
    let gone = r.d.until(3000, cx, |cx| page(cx).is_none()).await.is_some();
    r.d.ok("Esc closes it", gone, String::new());
}

impl Run {
    /// Focus inside the page (its keys).
    fn focus_page(&self, cx: &mut AsyncApp) {
        if let Some(p) = page(cx) {
            self.d.with_window(cx, |window, cx| {
                let handle = p.read(cx).focus_handle(cx);
                handle.focus(window, cx);
            });
        }
    }
}
