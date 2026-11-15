//! The hidden check for importing sign-in state (cookies and sites' local
//! storage) from Zen into the engine's profile
//! (`NOTOLIBRA_CAPTURE=<dir/name.png> NOTOLIBRA_COOKIE_IMPORT_TEST=1`, then
//! `=restart`, both with the same scratch `NOTOLIBRA_ENGINE_PROFILE_DIR`).
//!
//! A synthetic Zen installation (`browser_data::fixtures::write_web_data`)
//! holds cookies, session cookies and local storage for
//! `http://app.notolibra.localhost:<port>`, which a server of the run's own
//! serves on 127.0.0.1 (Chromium resolves `*.localhost` to the loopback
//! address and treats it as a secure context). Nothing real is read or
//! written: discovery reads the synthetic home, and the engine profile is
//! the run's own. Steps, `=1`:
//! - before importing, the page has no cookies or storage;
//! - Import from another browser lists Zen's cookies and site data with
//!   their counts; importing just those two reports what was added and
//!   left out, and leaves the source's files unchanged;
//! - the page then sees the cookies an import should bring in
//!   `document.cookie`, and its requests carry them with the HttpOnly ones
//!   (which `document.cookie` doesn't show); a path cookie only under its
//!   path; nothing from containers, private windows, Total Cookie
//!   Protection's partitions or isolation, nor the expired one; its local
//!   storage has every value, UTF-8, Snappy-compressed, Latin-1, emoji,
//!   a lone surrogate and a TEXT-stored one, and not another origin's;
//! - importing again adds and replaces nothing.
//!
//! `=restart` (a new process on the same engine profile) imports nothing
//! and checks the page sees the same cookies and storage: they were
//! written to disk. `=launch` with `NOTOLIBRA_IMPORT_ZEN=1` (and a fresh
//! engine profile) checks the one-shot import at launch the same way. Each step logs `cookies: PASS` / `FAIL`, then a summary.
//! Only the fixture's invented names and values are ever logged.

use crate::workspace::PaneWorkspace;
use browser_data::import::{DataKind, ImportReport, Probe};
use gpui_kit::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The site the fixture's cookies and storage belong to.
const HOST: &str = "app.notolibra.localhost";

static PORT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();

fn origin() -> String {
    format!("http://{HOST}:{}", PORT.get().copied().unwrap_or(0))
}

fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-cookie-test-{}", std::process::id()))
}

/// Whether this run is the second, after a restart.
fn restart() -> bool {
    std::env::var("NOTOLIBRA_COOKIE_IMPORT_TEST").is_ok_and(|v| v == "restart")
}

/// Whether this run checks `NOTOLIBRA_IMPORT_ZEN`'s import at launch instead of the dialog's.
fn launch() -> bool {
    std::env::var("NOTOLIBRA_COOKIE_IMPORT_TEST").is_ok_and(|v| v == "launch")
}

/// The page that reports what it sees in its title, as JSON.
const CHECK_PAGE: &str = r#"<!doctype html><meta charset=utf-8><title>checking</title><body>cookies</body><script>
(async () => {
  const r = {};
  r.cookie = document.cookie;
  r.echo = await (await fetch('/echo', { cache: 'no-store' })).text();
  r.private = await (await fetch('/private/echo', { cache: 'no-store' })).text();
  r.storage = {};
  for (const k of ['nl_token', 'nl_latin1', 'nl_emoji', 'nl_text', 'nl_other', 'nl_container', 'nl_partitioned']) r.storage[k] = localStorage.getItem(k);
  r.big = localStorage.getItem('nl_big') === BIG;
  r.lone = Array.from(localStorage.getItem('nl_lone') || '', c => c.charCodeAt(0));
  r.length = localStorage.length;
  document.title = 'result:' + location.search.slice(1) + ':' + JSON.stringify(r);
})();
</script>"#;

fn response(path: &str, cookie: &str) -> (&'static str, String) {
    match path {
        "/echo" | "/private/echo" => ("text/plain", cookie.to_owned()),
        "/check" | "/private/check" => {
            ("text/html; charset=utf-8", CHECK_PAGE.replace("BIG", &format!("{:?}", browser_data::fixtures::big_storage_value())))
        }
        _ => ("text/html; charset=utf-8", "<!doctype html><title>blank</title>".into()),
    }
}

/// Serves the check's pages; each request's `Cookie` header comes back from `/echo`.
fn serve(port: u16) -> std::io::Result<u16> {
    use std::io::{BufRead as _, BufReader, Write as _};
    let listener = std::net::TcpListener::bind(("127.0.0.1", port))?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let path = line.split_whitespace().nth(1).unwrap_or("/").split(['?', '#']).next().unwrap_or("/").to_owned();
                let mut cookie = String::new();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                        break;
                    }
                    if let Some((name, value)) = header.split_once(':')
                        && name.eq_ignore_ascii_case("cookie")
                    {
                        cookie = value.trim().to_owned();
                    }
                }
                let (kind, body) = response(&path, &cookie);
                let mut writer = &stream;
                let _ = write!(
                    writer,
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = writer.write_all(body.as_bytes());
            });
        }
    });
    Ok(port)
}

/// The port the first run used, kept in the engine profile folder so the
/// restart serves the same origin (local storage is per origin, port included).
fn port_file() -> Option<PathBuf> {
    std::env::var_os("NOTOLIBRA_ENGINE_PROFILE_DIR").map(|dir| PathBuf::from(dir).join("cookie-check-port"))
}

/// The scratch vault, the server and the synthetic Zen installation; points
/// the first page and discovery at them.
pub fn scratch_vault() -> PathBuf {
    let root = scratch_dir();
    let _ = std::fs::remove_dir_all(&root);
    let vault = root.join("vault");
    let _ = std::fs::create_dir_all(&vault);
    let _ = std::fs::write(vault.join("Welcome.md"), "# Welcome\n");
    let wanted = if restart() {
        port_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|p| p.trim().parse().ok()).unwrap_or(0)
    } else {
        0
    };
    match serve(wanted) {
        Ok(port) => {
            let _ = PORT.set(port);
            if let Some(file) = port_file() {
                let _ = std::fs::create_dir_all(file.parent().unwrap_or(Path::new("/")));
                let _ = std::fs::write(file, port.to_string());
            }
        }
        Err(error) => log::error!("cookies: FAIL can’t serve the pages: {error}"),
    }
    let home = root.join("home");
    match browser_data::fixtures::write_zen_install(&home) {
        Ok(profile) => {
            if let Err(error) = browser_data::fixtures::write_web_data(&profile, now_ms(), &origin()) {
                log::error!("cookies: FAIL can’t write the synthetic sign-in state: {error}");
            }
        }
        Err(error) => log::error!("cookies: FAIL can’t write the synthetic Zen profile: {error}"),
    }
    // SAFETY: set at startup, before the app's threads read the environment.
    unsafe {
        std::env::set_var("NOTOLIBRA_IMPORT_HOME", &home);
        std::env::set_var("NOTOLIBRA_URL", format!("{}/blank", origin()));
    }
    vault
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[derive(Default)]
struct Check {
    passed: usize,
    failed: Vec<String>,
}

impl Check {
    fn ok(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.passed += 1;
            log::info!("cookies: PASS {name}");
        } else {
            log::error!("cookies: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }
}

/// The window's `NSWindow`: hidden, so nothing redraws by itself; waits draw
/// frames as the display link would (native/README.md, Background verification).
static NS_WINDOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

async fn until(ms: u64, cx: &mut AsyncApp, mut done: impl FnMut(&mut AsyncApp) -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(ms) {
        if done(cx) {
            return true;
        }
        let ns = NS_WINDOW.load(std::sync::atomic::Ordering::Relaxed);
        if ns != 0 {
            crate::capture::mac::draw_frame(ns as *mut _);
        }
        cx.background_executor().timer(Duration::from_millis(10)).await;
    }
    done(cx)
}

fn browser(workspace: &Entity<PaneWorkspace>, cx: &mut AsyncApp) -> Option<Entity<crate::browser_pane::BrowserPane>> {
    cx.update(|cx| {
        let ws = workspace.read(cx);
        ws.recent_browser().or_else(|| ws.first_browser())
    })
}

/// What the check page saw.
#[derive(Debug, Default)]
struct Seen {
    cookie: BTreeMap<String, String>,
    echo: BTreeMap<String, String>,
    private: BTreeMap<String, String>,
    storage: BTreeMap<String, Option<String>>,
    big: bool,
    lone: Vec<u64>,
    length: u64,
}

fn cookie_map(header: &str) -> BTreeMap<String, String> {
    header.split(';').filter_map(|pair| pair.trim().split_once('=')).map(|(n, v)| (n.to_owned(), v.to_owned())).collect()
}

/// Loads the check page (`path`, a fresh query each time, so an earlier
/// load's title can't answer) and reads its report.
async fn look(workspace: &Entity<PaneWorkspace>, window: AnyWindowHandle, cx: &mut AsyncApp) -> Option<Seen> {
    static LOOKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = LOOKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let browser = browser(workspace, cx)?;
    let url = format!("{}/check?{n}", origin());
    window.update(cx, |_, _, cx| browser.update(cx, |b, _| b.navigate(&url))).ok()?;
    let prefix = format!("result:{n}:");
    let title = |cx: &mut AsyncApp| cx.update(|cx| browser.read(cx).page_state().lock().unwrap().title.clone());
    until(15_000, cx, |cx| title(cx).starts_with(&prefix)).await;
    let title = title(cx);
    if !title.starts_with(&prefix) {
        let shown = cx.update(|cx| browser.read(cx).page_state().lock().unwrap().url.clone());
        log::warn!("cookies: the check page didn’t report: {shown} titled {title:?}");
    }
    let value: serde_json::Value = serde_json::from_str(title.strip_prefix(&prefix)?).ok()?;
    let text = |key: &str| value.get(key).and_then(|v| v.as_str()).unwrap_or("").to_owned();
    Some(Seen {
        cookie: cookie_map(&text("cookie")),
        echo: cookie_map(&text("echo")),
        private: cookie_map(&text("private")),
        storage: value
            .get("storage")
            .and_then(|s| s.as_object())
            .map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().map(str::to_owned))).collect())
            .unwrap_or_default(),
        big: value.get("big").and_then(|b| b.as_bool()).unwrap_or(false),
        lone: value.get("lone").and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|n| n.as_u64()).collect()).unwrap_or_default(),
        length: value.get("length").and_then(|n| n.as_u64()).unwrap_or(0),
    })
}

/// Cookies the page's script sees, by name and value.
const SCRIPT_COOKIES: &[(&str, &str)] = &[
    ("nl_plain", "plain-value"),
    ("nl_secure", "secure-value"),
    ("nl_strict", "strict-value"),
    ("nl_none_insecure", "none-value"),
    ("nl_both", "from-database"),
    ("nl_long", "long-value"),
    ("nl_session_plain", "session-plain-value"),
];
/// HttpOnly cookies: in requests only.
const HTTP_ONLY_COOKIES: &[(&str, &str)] = &[("nl_http", "http-only-value"), ("nl_session", "session-value")];
/// Never anywhere on this page.
const ABSENT: &[&str] = &[
    "nl_chips",
    "nl_chips_aba",
    "nl_expired",
    "nl_container",
    "nl_private",
    "nl_tcp",
    "nl_fpi",
    "nl_file",
    "nl_session_container",
    "nl_session_partitioned",
];

fn expect_seen(check: &mut Check, seen: &Seen, when: &str) {
    let has = |map: &BTreeMap<String, String>, list: &[(&str, &str)]| list.iter().all(|(n, v)| map.get(*n).map(String::as_str) == Some(*v));
    let none = |map: &BTreeMap<String, String>, names: &[&str]| names.iter().all(|n| !map.contains_key(*n));
    let http_names: Vec<&str> = HTTP_ONLY_COOKIES.iter().map(|(n, _)| *n).collect();
    check.ok(&format!("{when}: document.cookie has the imported cookies"), has(&seen.cookie, SCRIPT_COOKIES), format!("{:?}", seen.cookie));
    check.ok(&format!("{when}: document.cookie hides the HttpOnly ones"), none(&seen.cookie, &http_names), format!("{:?}", seen.cookie));
    check.ok(
        &format!("{when}: requests carry them, HttpOnly included"),
        has(&seen.echo, SCRIPT_COOKIES) && has(&seen.echo, HTTP_ONLY_COOKIES),
        format!("{:?}", seen.echo),
    );
    check.ok(
        &format!("{when}: a path cookie only under its path"),
        !seen.echo.contains_key("nl_path") && seen.private.get("nl_path").map(String::as_str) == Some("path-value"),
        format!("{:?} / {:?}", seen.echo, seen.private),
    );
    check.ok(
        &format!("{when}: nothing from containers, private windows, partitions, isolation or expired"),
        none(&seen.cookie, ABSENT) && none(&seen.echo, ABSENT) && none(&seen.private, ABSENT),
        format!("{:?}", seen.echo),
    );
    let storage = |key: &str| seen.storage.get(key).cloned().flatten();
    check.ok(
        &format!("{when}: local storage has every value"),
        storage("nl_token").as_deref() == Some("token-123")
            && storage("nl_latin1").as_deref() == Some("café")
            && storage("nl_emoji").as_deref() == Some("🔑 key")
            && storage("nl_text").as_deref() == Some("stored as text")
            && seen.big
            && seen.lone == [0xD800, 0x41],
        format!("{:?} big {} lone {:?}", seen.storage, seen.big, seen.lone),
    );
    check.ok(
        &format!("{when}: and nothing of other origins or contexts"),
        storage("nl_other").is_none() && storage("nl_container").is_none() && storage("nl_partitioned").is_none() && seen.length == 6,
        format!("{:?}, {} keys", seen.storage, seen.length),
    );
}

fn outcome(report: &ImportReport, kind: DataKind) -> Option<browser_data::import::Outcome> {
    report.kinds.iter().find(|k| k.kind == kind).and_then(|k| k.result.clone().ok())
}

/// Every file under a folder with its bytes.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            out.extend(snapshot(&entry.path()));
        } else if let Ok(bytes) = std::fs::read(entry.path()) {
            out.push((entry.path(), bytes));
        }
    }
    out.sort();
    out
}

/// Imports cookies and site data through the import dialog.
async fn import_through_dialog(
    workspace: &Entity<PaneWorkspace>,
    window: AnyWindowHandle,
    check: &mut Check,
    first: bool,
    picture: Option<&Path>,
    cx: &mut AsyncApp,
) -> Option<ImportReport> {
    // What Import from Another Browser… (the `ImportBrowserData` action) does.
    let _ = window.update(cx, |_, window, cx| crate::browser_import::open(workspace.downgrade(), window, cx));
    until(3_000, cx, |_| crate::browser_import::current().is_some()).await;
    let Some(dialog) = crate::browser_import::current() else {
        check.ok("the import dialog opens", false, "no dialog");
        return None;
    };
    until(15_000, cx, |cx| cx.update(|cx| dialog.read(cx).probes().is_some())).await;
    if first {
        let probes = cx.update(|cx| dialog.read(cx).probes().map(|p| p.to_vec()).unwrap_or_default());
        let probe = |kind: DataKind| probes.iter().find(|(k, _)| *k == kind).map(|(_, p)| p.clone());
        check.ok(
            "Import from another browser offers Zen's cookies and site data",
            probe(DataKind::Cookies)
                == Some(Probe::Available { detail: Some(format!("{} cookies", browser_data::fixtures::IMPORTED_COOKIES)) })
                && probe(DataKind::SiteStorage) == Some(Probe::Available { detail: Some("Local storage of 2 sites".into()) }),
            format!("{probes:?}"),
        );
    }
    cx.update(|cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.choose_kinds_for_test(&[DataKind::Cookies, DataKind::SiteStorage]);
            dialog.start(cx);
        })
    });
    until(60_000, cx, |cx| cx.update(|cx| matches!(dialog.read(cx).stage, crate::browser_import::Stage::Done(_)))).await;
    if let Some(picture) = picture {
        until(200, cx, |_| false).await;
        let ns = NS_WINDOW.load(std::sync::atomic::Ordering::Relaxed);
        match crate::capture::mac::save_window_png(ns as *mut _, picture) {
            Ok(()) => log::info!("cookies: saved {}", picture.display()),
            Err(error) => log::error!("cookies: cannot save {}: {error:#}", picture.display()),
        }
    }
    let report = cx.update(|cx| match &dialog.read(cx).stage {
        crate::browser_import::Stage::Done(report) => Some(report.clone()),
        _ => None,
    });
    let _ = window.update(cx, |_, window, cx| dialog.update(cx, |dialog, cx| dialog.close(window, cx)));
    if report.is_none() {
        check.ok("the import finishes", false, "still running after 60 s");
    }
    report
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let mut check = Check::default();
    match window.update(cx, |_, window, _| crate::capture::mac::ns_window(window).map(|p| p as usize)).ok().flatten() {
        Some(ns) => NS_WINDOW.store(ns, std::sync::atomic::Ordering::Relaxed),
        None => log::error!("cookies: no window"),
    }
    let first = format!("{}/blank", origin());
    let ready = until(30_000, cx, |cx| {
        browser(&workspace, cx).is_some_and(|b| {
            cx.update(|cx| {
                let state = b.read(cx).page_state();
                let state = state.lock().unwrap();
                state.url == first && !state.loading
            })
        })
    })
    .await;
    check.ok("the first page loads from the check's server", ready, "not loaded in 30 s");
    if launch() {
        let done = until(60_000, cx, |_| crate::browsing::import::LAUNCH_IMPORT_DONE.load(std::sync::atomic::Ordering::Acquire)).await;
        check.ok("NOTOLIBRA_IMPORT_ZEN imports at launch", done, "not finished in 60 s");
        match look(&workspace, window, cx).await {
            Some(seen) => expect_seen(&mut check, &seen, "after the import at launch"),
            None => check.ok("the page reports after the import at launch", false, "no report"),
        }
    } else if restart() {
        match look(&workspace, window, cx).await {
            Some(seen) => expect_seen(&mut check, &seen, "after a restart"),
            None => check.ok("the page reports after a restart", false, "no report"),
        }
    } else {
        let before = look(&workspace, window, cx).await;
        check.ok(
            "before importing, the page has no cookies or storage",
            before.as_ref().is_some_and(|s| s.cookie.is_empty() && s.echo.is_empty() && s.length == 0),
            format!("{before:?}"),
        );
        let source = std::env::var_os("NOTOLIBRA_IMPORT_HOME").map(PathBuf::from).unwrap_or_default();
        let files = snapshot(&source);
        if let Some(report) = import_through_dialog(
            &workspace,
            window,
            &mut check,
            true,
            Some(&path.with_file_name(format!("{}-import-report.png", path.file_stem().and_then(|s| s.to_str()).unwrap_or("native")))),
            cx,
        )
        .await
        {
            log::info!("cookies: report: {}", report.summary().join("; "));
            let cookies = outcome(&report, DataKind::Cookies);
            let storage = outcome(&report, DataKind::SiteStorage);
            for note in cookies.iter().chain(storage.iter()).flat_map(|o| o.notes.iter()) {
                log::info!("cookies: note: {note}");
            }
            check.ok(
                "the import adds 12 cookies, leaving out the expired one and 7 of other contexts",
                cookies.as_ref().is_some_and(|o| {
                    o.added == 12 && o.updated == 0 && o.skipped == 8 && o.notes.iter().any(|n| n == "1 cookie expired, left out")
                }),
                format!("{cookies:?}"),
            );
            check.ok(
                "and 7 local storage values on 2 sites",
                storage.as_ref().is_some_and(|o| {
                    o.added == browser_data::fixtures::IMPORTED_STORAGE_ITEMS
                        && o.notes.iter().any(|n| n.starts_with("Local storage of 2 sites"))
                }),
                format!("{storage:?}"),
            );
        }
        check.ok("the source profile is unchanged", snapshot(&source) == files, "files changed");
        match look(&workspace, window, cx).await {
            Some(seen) => expect_seen(&mut check, &seen, "after importing"),
            None => check.ok("the page reports after importing", false, "no report"),
        }
        if let Some(report) = import_through_dialog(&workspace, window, &mut check, false, None, cx).await {
            let cookies = outcome(&report, DataKind::Cookies);
            let storage = outcome(&report, DataKind::SiteStorage);
            check.ok(
                "importing again adds and replaces nothing",
                cookies.as_ref().is_some_and(|o| o.added == 0 && o.updated == 0 && o.notes.iter().any(|n| n == "12 cookies already here"))
                    && storage
                        .as_ref()
                        .is_some_and(|o| o.added == 0 && o.updated == 0 && o.skipped == browser_data::fixtures::IMPORTED_STORAGE_ITEMS),
                format!("{cookies:?} {storage:?}"),
            );
        }
        match look(&workspace, window, cx).await {
            Some(seen) => expect_seen(&mut check, &seen, "after importing again"),
            None => check.ok("the page reports after importing again", false, "no report"),
        }
    }
    if check.failed.is_empty() {
        log::info!("cookies: all {} checks passed", check.passed);
    } else {
        log::error!("cookies: {} passed, {} failed: {}", check.passed, check.failed.len(), check.failed.join(", "));
    }
    let _ = std::fs::remove_dir_all(scratch_dir());
}
