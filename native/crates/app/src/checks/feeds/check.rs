//! The Feeds applet's off-screen check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_FEEDS_TEST=1`), a port of `archive/electron/scripts/test-feeds.mjs`: a hidden
//! window, a scratch vault (`/tmp/notolibra-feeds-test-<pid>/Vault`) and a
//! local web server standing in for the sites and for Feedly's and Apple's
//! directories (`NOTOLIBRA_FEED_SEARCH`). Nothing is fetched from the
//! internet; links are recorded instead of opened ([`crate::feeds::LINK_LOG`]).
//!
//! It opens Feeds from a new tab's launcher, then: Discover's collection and
//! topics, search with followers, the inactive badge and podcasts, a live
//! preview and its link before anything is followed, Follow and Following;
//! an address with no feed, followed as a page; unread counts and order;
//! reading (no scripts, absolute links and images, the source line), Open
//! original, read-and-stays-listed; `j`, `s` and Starred through real keys;
//! Save as note, checked against the Electron format; the episode's player;
//! refresh bringing a new post; a followed page's new link; Mark all as read
//! with Undo; OPML import into a folder view; the single-column layout with
//! Back; unloading and coming back; an idle pane drawing nothing; and
//! unsubscribing, which edits the note. Pictures go beside the capture path
//! (`native-feeds-<state>.png`).

use crate::checks::code::check::{Driver, SHIFT};
use crate::feeds::FeedsPane;
use crate::feeds::pane::View;
use crate::workspace::PaneWorkspace;
use ::feeds::testing::{Reply, Server};
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const HOUR: i64 = 3_600_000;
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
    0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63,
    0xfc, 0xcf, 0xc0, 0x50, 0x0f, 0x00, 0x04, 0x85, 0x01, 0x80, 0x84, 0xa9, 0x8c, 0x21, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44,
    0xae, 0x42, 0x60, 0x82,
];

/// What the stand-in sites say now.
#[derive(Default)]
struct Sites {
    extra: String,
    new_essay: String,
}

static SITES: Mutex<Sites> = Mutex::new(Sites { extra: String::new(), new_essay: String::new() });
static SERVER: OnceLock<Server> = OnceLock::new();

fn when(offset: i64) -> String {
    chrono::DateTime::from_timestamp_millis(::feeds::service::now_ms() - offset).unwrap().to_rfc2822()
}

fn item(n: u32, offset: i64, body: Option<&str>) -> String {
    let body = body.map(str::to_owned).unwrap_or_else(|| format!(r#"<p>Paragraph {n} with <a href="/about">a link</a>.</p>"#));
    format!(
        "<item><title>Post {n}</title><link>/posts/{n}</link><guid>post-{n}</guid><pubDate>{}</pubDate><dc:creator>Ada</dc:creator><description>Summary {n}</description><content:encoded><![CDATA[{body}]]></content:encoded></item>",
        when(offset)
    )
}

fn feed(extra: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/"><channel><title>Local Blog</title><link>/</link>
{extra}{}{}
<item><title>Episode 3</title><link>/ep/3</link><guid>ep-3</guid><pubDate>{}</pubDate><description>Listen</description><enclosure url="/ep3.mp3" type="audio/mpeg" length="10"/></item></channel></rss>"#,
        item(
            1,
            HOUR,
            Some(
                r#"<p>First <strong>bold</strong> with <a href="/about">a link</a>.</p><script>document.title="hacked"</script><img src="/img.png" alt="Pixel" onerror="alert(1)"><p style="position:fixed">Styled</p>"#
            )
        ),
        item(2, 2 * HOUR, None),
        when(3 * HOUR)
    )
}

fn atom() -> String {
    let updated = chrono::DateTime::from_timestamp_millis(::feeds::service::now_ms() - HOUR).unwrap().to_rfc3339();
    format!(
        r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Atom Science</title><link href="/science"/><entry><id>sci-1</id><title>Cells</title><link href="/science/cells"/><updated>{updated}</updated><content type="html">&lt;p&gt;Mitochondria&lt;/p&gt;</content></entry></feed>"#
    )
}

fn essays(new_essay: &str) -> String {
    format!(
        r#"<html><head><title>Essays</title></head><body><nav><a href="/">Home</a></nav>{new_essay}<a href="/essays/one.html">The First Essay</a><a href="/essays/two.html">A Second Essay</a><a href="/essays/three.html">Third Thoughts</a></body></html>"#
    )
}

fn start_server() -> &'static Server {
    SERVER.get_or_init(|| {
        let origin_cell: std::sync::Arc<OnceLock<String>> = Default::default();
        let origin_for_routes = origin_cell.clone();
        let server = Server::start(move |request| {
            let origin = origin_for_routes.get().cloned().unwrap_or_default();
            let sites = SITES.lock().unwrap();
            // localhost is a separate site with no feed: only its essays page.
            if request.host.starts_with("localhost") && request.path() != "/essays.html" {
                return Reply::missing();
            }
            match request.path() {
                "/feeds" => {
                    let results = if request.query("query").is_some_and(|q| q.to_lowercase().contains("local")) {
                        serde_json::json!([
                            { "feedId": format!("feed/{origin}/feed.xml"), "title": "Local Blog", "website": format!("{origin}/"), "description": "Posts from the local blog.", "subscribers": 1234, "lastUpdated": ::feeds::service::now_ms() - HOUR },
                            { "feedId": format!("feed/{origin}/old.xml"), "title": "Old Local", "website": format!("{origin}/old"), "subscribers": 50000, "lastUpdated": 1_697_587_200_000_i64, "state": "dormant" }
                        ])
                    } else {
                        serde_json::json!([])
                    };
                    Reply::ok("application/json", serde_json::json!({ "results": results }).to_string())
                }
                "/podcasts" => {
                    let results = if request.query("term").is_some_and(|q| q.to_lowercase().contains("local")) {
                        serde_json::json!([{ "collectionName": "Local Pod", "artistName": "Local Voices", "feedUrl": format!("{origin}/feed.xml?pod"), "trackCount": 12, "releaseDate": chrono::Utc::now().to_rfc3339() }])
                    } else {
                        serde_json::json!([])
                    };
                    Reply::ok("application/json", serde_json::json!({ "results": results }).to_string())
                }
                "/essays.html" => Reply::ok("text/html", essays(&sites.new_essay)),
                "/old.xml" => Reply::ok("application/rss+xml", r#"<rss version="2.0"><channel><title>Old Local</title><item><title>Last words</title><link>/old/1</link><pubDate>Wed, 18 Oct 2023 00:00:00 GMT</pubDate></item></channel></rss>"#),
                "/" => Reply::ok("text/html", r#"<html><head><title>Local</title><link rel="alternate" type="application/rss+xml" href="/feed.xml"></head><body>Hi</body></html>"#),
                "/feed.xml" => Reply::ok("application/rss+xml", feed(&sites.extra)),
                "/atom.xml" => Reply::ok("application/atom+xml", atom()),
                "/img.png" => Reply::ok("image/png", PNG.to_vec()),
                "/ep3.mp3" => Reply::ok("audio/mpeg", vec![0u8; 10]),
                _ => Reply::missing(),
            }
        });
        let _ = origin_cell.set(server.origin());
        server
    })
}

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-feeds-test-{}", std::process::id()))
}

/// The scratch vault, and the stand-in sites (started before the app, so
/// the feed service is opened with their directories).
pub fn scratch_vault() -> PathBuf {
    let dir = scratch_dir();
    let _ = std::fs::remove_dir_all(&dir);
    let vault = dir.join("Vault");
    let _ = std::fs::create_dir_all(&vault);
    let _ = std::fs::write(vault.join("Welcome.md"), "# Welcome\n");
    let server = start_server();
    // SAFETY: set before the app starts its threads.
    unsafe { std::env::set_var("NOTOLIBRA_FEED_SEARCH", server.origin()) };
    *crate::feeds::LINK_LOG.lock().unwrap() = Some(Vec::new());
    vault
}

fn links() -> Vec<String> {
    crate::feeds::LINK_LOG.lock().unwrap().clone().unwrap_or_default()
}

fn read(vault: &Path, path: &str) -> String {
    std::fs::read_to_string(vault.join(path)).unwrap_or_default()
}

fn pane(d: &Driver, id: &str, cx: &mut AsyncApp) -> Option<Entity<FeedsPane>> {
    d.read(cx, |ws, _| ws.feeds_view(id))
}

fn with<R>(view: &Entity<FeedsPane>, cx: &mut AsyncApp, f: impl FnOnce(&mut FeedsPane, &mut Context<FeedsPane>) -> R) -> R {
    cx.update(|cx| view.update(cx, f))
}

fn look<R>(view: &Entity<FeedsPane>, cx: &mut AsyncApp, f: impl FnOnce(&FeedsPane, &App) -> R) -> R {
    cx.update(|cx| f(view.read(cx), cx))
}

fn unread(view: &Entity<FeedsPane>, title: &str, cx: &mut AsyncApp) -> Option<usize> {
    look(view, cx, |p, _| p.feeds_for_test().into_iter().find(|f| f.title == title).map(|f| f.unread))
}

fn results(view: &Entity<FeedsPane>, cx: &mut AsyncApp) -> Vec<(::feeds::service::SearchResult, bool)> {
    let discover = look(view, cx, |p, _| p.discover());
    cx.update(|cx| discover.read(cx).results_for_test(cx))
}

fn result(view: &Entity<FeedsPane>, title: &str, cx: &mut AsyncApp) -> Option<(::feeds::service::SearchResult, bool)> {
    results(view, cx).into_iter().find(|(r, _)| r.title == title)
}

async fn search(d: &Driver, view: &Entity<FeedsPane>, text: &str, cx: &mut AsyncApp) {
    let discover = look(view, cx, |p, _| p.discover());
    let _ = d.with_window(cx, |window, cx| discover.update(cx, |discover, cx| discover.set_query_for_test(text, window, cx)));
    d.frames(100, cx).await;
    d.until(5000, cx, |cx| !cx.update(|cx| discover.read(cx).busy_for_test())).await;
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(mut d) = Driver::new("feeds", workspace, window, path, cx) else {
        log::error!("feeds: no window");
        return;
    };
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    let origin = start_server().origin();
    let port = start_server().port;
    let essay_site = format!("http://localhost:{port}");
    d.frames(600, cx).await;

    // Open from a new tab's launcher, by typing its name.
    d.act(cx, |ws, window, cx| {
        ws.open_launcher_tab(None, window, cx);
    });
    d.frames(200, cx).await;
    d.type_text("feeds");
    d.frames(150, cx).await;
    d.key(36, "\r", 0);
    let opened = d.until(3000, cx, |cx| d.active(cx).1 == "feeds").await.is_some();
    let (id, kind, _) = d.active(cx);
    d.ok("the launcher's Feeds applet opens in its tab", opened && kind == "feeds", &kind);
    let Some(view) = d.until(3000, cx, |cx| d.read(cx, |ws, _| ws.feeds_view(&id)).is_some()).await.and_then(|_| pane(&d, &id, cx)) else {
        d.summary();
        return;
    };
    let ready = d.until(5000, cx, |cx| cx.update(|cx| crate::feeds::Feeds::get(cx).read(cx).service.is_some())).await.is_some();
    d.ok("the feed service opens", ready, "no service");
    d.frames(300, cx).await;
    let intro = look(&view, cx, |p, _| p.view_for_test()) == View::Discover;
    d.ok("with no feeds, Discover opens", intro, format!("{:?}", look(&view, cx, |p, _| p.view_for_test())));

    // The built-in collection: Paul Graham's essay list is followed as a page.
    let pg = result(&view, "Paul Graham: Essays", cx);
    d.ok(
        "the collection opens on Essays & ideas, Paul Graham followed as a page",
        pg.as_ref().is_some_and(|(r, _)| r.page),
        format!("{pg:?}"),
    );
    let discover = look(&view, cx, |p, _| p.discover());
    cx.update(|cx| discover.update(cx, |discover, cx| discover.set_topic_for_test("Podcasts", cx)));
    d.frames(100, cx).await;
    d.ok("the Podcasts topic", result(&view, "Dwarkesh Podcast", cx).is_some(), "missing");
    d.shot("discover-collection", None, cx).await;

    // Words search the directories: followers, inactive feeds, podcasts.
    search(&d, &view, "local", cx).await;
    let local = result(&view, "Local Blog", cx);
    let meta_ok = local.as_ref().is_some_and(|(r, _)| {
        r.subscribers == Some(1234.) && crate::feeds::compact(1234.) == "1.2K" && r.site.as_deref() == Some(&format!("{origin}/"))
    });
    d.ok("search finds Local Blog with 1.2K followers", meta_ok, format!("{local:?}"));
    let old = result(&view, "Old Local", cx);
    d.ok(
        "a dormant feed shows No posts since Oct 2023",
        old.as_ref().is_some_and(|(r, _)| r.dormant && r.updated.map(crate::feeds::month_year).as_deref() == Some("Oct 2023")),
        format!("{old:?}"),
    );
    let pod = result(&view, "Local Pod", cx);
    d.ok("podcasts from Apple's directory", pod.as_ref().is_some_and(|(r, _)| r.podcast && r.episodes == Some(12.)), format!("{pod:?}"));
    // A live preview, and its link, before anything is followed.
    if let Some((local, _)) = &local {
        cx.update(|cx| discover.update(cx, |discover, cx| discover.toggle_preview_for_test(local, cx)));
        let previewed = d.until(5000, cx, |cx| cx.update(|cx| discover.read(cx).preview_for_test(local).is_some())).await.is_some();
        let preview = cx.update(|cx| discover.read(cx).preview_for_test(local));
        d.ok(
            "Latest posts fetches the newest items live",
            previewed && preview.as_ref().is_some_and(|p| p.as_ref().is_ok_and(|titles| titles.contains(&"Post 1".to_owned()))),
            format!("{preview:?}"),
        );
        cx.update(|cx| discover.update(cx, |_, cx| cx.emit(crate::feeds::FeedsEvent::OpenUrl(format!("{origin}/posts/1")))));
        d.frames(100, cx).await;
        d.ok(
            "a preview link opens in the browser before the Feeds folder exists",
            links().contains(&format!("{origin}/posts/1")) && look(&view, cx, |p, _| p.notice_for_test()).is_none(),
            format!("{:?}", links()),
        );
        d.shot("discover", None, cx).await;
        cx.update(|cx| discover.update(cx, |discover, cx| discover.follow(local, cx)));
    }
    d.frames(200, cx).await;
    let note = read(&vault, "Feeds/Subscriptions.md");
    d.ok(
        "Follow writes Feeds/Subscriptions.md",
        note.contains(&format!("# Subscriptions\n\n- [Local Blog]({origin}/feed.xml)\n")) && note.starts_with("---\ndate: "),
        &note,
    );
    d.ok("a followed result says Following", result(&view, "Local Blog", cx).is_some_and(|(_, followed)| followed), "not following");

    // An address without a feed offers to follow the page.
    search(&d, &view, &format!("{essay_site}/essays.html"), cx).await;
    let page = result(&view, "Essays", cx);
    d.ok("an address with no feed is offered as a page", page.as_ref().is_some_and(|(r, _)| r.page), format!("{page:?}"));
    if let Some((page, _)) = &page {
        cx.update(|cx| discover.update(cx, |discover, cx| discover.follow(page, cx)));
    }
    d.frames(200, cx).await;
    d.ok(
        "the page is followed",
        read(&vault, "Feeds/Subscriptions.md").contains(&format!("- [Essays]({essay_site}/essays.html)\n")),
        read(&vault, "Feeds/Subscriptions.md"),
    );

    // Following opens the feed: three unread posts, newest first.
    cx.update(|cx| view.update(cx, |p, cx| p.choose_for_test(View::Feed(format!("{origin}/feed.xml")), cx)));
    let counted = d.until(8000, cx, |cx| unread(&view, "Local Blog", cx) == Some(3)).await.is_some();
    d.ok("three unread articles", counted, format!("{:?}", unread(&view, "Local Blog", cx)));
    let titles = look(&view, cx, |p, _| p.titles_for_test());
    d.ok("the list is newest first", titles == ["Post 1", "Post 2", "Episode 3"], format!("{titles:?}"));

    // Reading: sanitized, absolute, marked read but still listed.
    with(&view, cx, |p, cx| p.open_for_test("Post 1", cx));
    let loaded = d.until(3000, cx, |cx| look(&view, cx, |p, cx| p.reader_text_for_test(cx).contains("bold"))).await.is_some();
    let text = look(&view, cx, |p, cx| p.reader_text_for_test(cx));
    d.ok("the reader shows the article", loaded, &text);
    d.ok(
        "no scripts, inline styles or handlers",
        !text.contains("hacked") && !text.contains("onerror") && !text.contains("position"),
        &text,
    );
    d.ok(
        "links and images are absolute",
        text.contains(&format!("[a link]({origin}/about)")) && text.contains(&format!("![Pixel]({origin}/img.png)")),
        &text,
    );
    let (source, title, _, _) = look(&view, cx, |p, cx| p.header_for_test(cx));
    d.ok("the source line and title", source.starts_with("Local Blog · Ada · ") && title == "Post 1", format!("{source} | {title}"));
    if let Some(link) = look(&view, cx, |p, _| p.shown_for_test()).and_then(|a| a.item.link) {
        cx.update(|cx| view.update(cx, |_, cx| cx.emit(crate::feeds::FeedsEvent::OpenUrl(link))));
    }
    d.frames(100, cx).await;
    d.ok("Open original opens in the browser", links().contains(&format!("{origin}/posts/1")), format!("{:?}", links()));
    let still = d.until(3000, cx, |cx| unread(&view, "Local Blog", cx) == Some(2)).await.is_some();
    let rows = look(&view, cx, |p, _| p.items_for_test());
    d.ok(
        "opening marks it read; it stays in the unread view; the count drops",
        still && rows.len() == 3 && rows[0].read,
        format!("{:?}", rows.iter().map(|r| (&r.title, r.read)).collect::<Vec<_>>()),
    );
    d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    d.frames(200, cx).await;
    d.shot("reader", None, cx).await;

    // j moves on, through a real key; s stars; the Starred view lists it.
    let _ = d.with_window(cx, |window, cx| view.update(cx, |p, cx| window.focus(&p.focus_handle, cx)));
    d.key(38, "j", 0);
    let moved = d.until(3000, cx, |cx| look(&view, cx, |p, cx| p.header_for_test(cx).1 == "Post 2")).await.is_some();
    d.ok("j opens the next article", moved, look(&view, cx, |p, cx| p.header_for_test(cx).1));
    let focused = d.with_window(cx, |window, cx| view.read(cx).focus_handle.contains_focused(window, cx)).unwrap_or(false);
    d.ok("focus stays in the applet", focused, "focus left");
    d.key(1, "s", 0);
    let starred = d.until(3000, cx, |cx| look(&view, cx, |p, _| p.shown_for_test().is_some_and(|a| a.item.starred))).await.is_some();
    d.ok("s stars", starred, "not starred");
    with(&view, cx, |p, cx| p.choose_for_test(View::Starred, cx));
    let starred_list = d.until(3000, cx, |cx| look(&view, cx, |p, _| p.titles_for_test() == ["Post 2"])).await.is_some();
    d.ok("the Starred view", starred_list, format!("{:?}", look(&view, cx, |p, _| p.titles_for_test())));
    with(&view, cx, |p, cx| p.choose_for_test(View::All, cx));
    let fresh = d
        .until(3000, cx, |cx| {
            look(&view, cx, |p, _| p.titles_for_test().join(",") == "The First Essay,A Second Essay,Third Thoughts,Episode 3")
        })
        .await
        .is_some();
    d.ok(
        "read articles leave a fresh unread view; the followed page's essays are newest",
        fresh,
        format!("{:?}", look(&view, cx, |p, _| p.titles_for_test())),
    );
    with(&view, cx, |p, cx| p.set_filter_for_test("all", cx));
    d.frames(100, cx).await;

    // Save as note: the Electron app's format, in a folder named after the feed.
    with(&view, cx, |p, cx| p.open_for_test("Post 1", cx));
    d.until(3000, cx, |cx| look(&view, cx, |p, cx| p.header_for_test(cx).1 == "Post 1")).await;
    with(&view, cx, |p, cx| p.save_for_test(cx));
    let saved = d
        .until(3000, cx, |cx| look(&view, cx, |p, _| p.notice_for_test()).as_deref() == Some("Saved to Feeds/Local Blog/Post 1.md"))
        .await
        .is_some();
    d.ok("Save as note says where", saved, format!("{:?}", look(&view, cx, |p, _| p.notice_for_test())));
    let note = read(&vault, "Feeds/Local Blog/Post 1.md");
    let pattern = regex::Regex::new(&format!(
        r#"^---\ndate: "\d{{4}}-\d{{2}}-\d{{2}}"\ntags: \[\]\naliases: \[\]\nrelated:\n  - "\[\[\d{{4}}-\d{{2}}-\d{{2}}\]\]"\nsource: "{}/posts/1"\nfeed: "Local Blog"\nauthor: "Ada"\npublished: "\d{{4}}-\d{{2}}-\d{{2}}"\n---\n# \[Post 1\]\({}/posts/1\)\n\n"#,
        regex::escape(&origin),
        regex::escape(&origin)
    ))
    .unwrap();
    d.ok("the saved note's properties and title", pattern.is_match(&note), &note);
    d.ok(
        "the saved note's Markdown",
        note.contains(&format!("First **bold** with [a link]({origin}/about)."))
            && note.contains(&format!("![Pixel]({origin}/img.png)"))
            && !note.contains("hacked")
            && note.contains("Styled"),
        &note,
    );
    let open_note = d
        .until(2000, cx, |cx| {
            look(&view, cx, |p, _| p.shown_for_test().is_some_and(|a| a.item.saved.as_deref() == Some("Feeds/Local Blog/Post 1.md")))
        })
        .await
        .is_some();
    d.ok("the reader offers Open note", open_note, "no saved mark");

    // A podcast episode's player: present, never started here.
    with(&view, cx, |p, cx| p.open_for_test("Episode 3", cx));
    d.until(3000, cx, |cx| look(&view, cx, |p, cx| p.header_for_test(cx).1 == "Episode 3")).await;
    let (_, _, audio, playing) = look(&view, cx, |p, cx| p.header_for_test(cx));
    d.ok("the episode's audio", audio.as_deref() == Some(&format!("{origin}/ep3.mp3")) && !playing, format!("{audio:?} {playing}"));

    // Refresh brings a new post in at the top (posted a second ago, after
    // the page's essays were followed: dates have whole seconds).
    d.wait(2000, cx).await;
    SITES.lock().unwrap().extra = item(0, 1_000, None);
    with(&view, cx, |p, cx| p.refresh_for_test(cx));
    let arrived =
        d.until(8000, cx, |cx| look(&view, cx, |p, _| p.titles_for_test().first().map(String::as_str) == Some("Post 0"))).await.is_some();
    d.ok("refresh brings the new post", arrived, format!("{:?}", look(&view, cx, |p, _| p.titles_for_test())));

    // The followed page: everything it listed starts unread; a new link arrives unread, first.
    d.ok("a followed page starts unread", unread(&view, "Essays", cx) == Some(3), format!("{:?}", unread(&view, "Essays", cx)));
    SITES.lock().unwrap().new_essay = r#"<a href="/essays/new.html">A Brand New Essay</a>"#.into();
    with(&view, cx, |p, cx| p.refresh_for_test(cx));
    let fourth = d.until(8000, cx, |cx| unread(&view, "Essays", cx) == Some(4)).await.is_some();
    d.ok("the new link is unread", fourth, format!("{:?}", unread(&view, "Essays", cx)));
    with(&view, cx, |p, cx| p.choose_for_test(View::Feed(format!("{essay_site}/essays.html")), cx));
    with(&view, cx, |p, cx| p.set_filter_for_test("unread", cx));
    let order = d
        .until(3000, cx, |cx| {
            look(&view, cx, |p, _| p.titles_for_test().join(",") == "A Brand New Essay,The First Essay,A Second Essay,Third Thoughts")
        })
        .await
        .is_some();
    d.ok("the new link lists first", order, format!("{:?}", look(&view, cx, |p, _| p.titles_for_test())));
    with(&view, cx, |p, cx| p.open_for_test("A Brand New Essay", cx));
    let read_on = d
        .until(3000, cx, |cx| {
            look(&view, cx, |p, cx| p.reader_text_for_test(cx).contains(&format!("[Read on localhost]({essay_site}/essays/new.html)")))
        })
        .await
        .is_some();
    d.ok("a page's link offers Read on", read_on, look(&view, cx, |p, cx| p.reader_text_for_test(cx)));

    // Mark all as read, then Undo.
    with(&view, cx, |p, cx| p.choose_for_test(View::All, cx));
    d.frames(100, cx).await;
    with(&view, cx, |p, cx| p.mark_all_for_test(cx));
    let marked = d
        .until(3000, cx, |cx| {
            look(&view, cx, |p, _| p.notice_for_test()).is_some_and(|n| n.starts_with("Marked ") && n.ends_with(" as read"))
        })
        .await
        .is_some();
    d.ok("Mark all as read says how many", marked, format!("{:?}", look(&view, cx, |p, _| p.notice_for_test())));
    let none = d.until(3000, cx, |cx| unread(&view, "Local Blog", cx) == Some(0)).await.is_some();
    d.ok("nothing unread", none, format!("{:?}", unread(&view, "Local Blog", cx)));
    with(&view, cx, |p, cx| p.notice_action_for_test(cx));
    let undone = d.until(3000, cx, |cx| unread(&view, "Local Blog", cx).is_some_and(|n| n > 0)).await.is_some();
    d.ok("Undo restores unread", undone, format!("{:?}", unread(&view, "Local Blog", cx)));

    // OPML import adds a folder of feeds; the folder is a view.
    let opml = scratch_dir().join("subscriptions.opml");
    let _ = std::fs::write(
        &opml,
        format!(
            r#"<?xml version="1.0"?><opml version="2.0"><body><outline text="Science"><outline type="rss" text="Atom Science" xmlUrl="{origin}/atom.xml"/></outline></body></opml>"#
        ),
    );
    *crate::feeds::TEST_OPML.lock().unwrap() = Some(opml);
    with(&view, cx, |p, cx| p.choose_for_test(View::Discover, cx));
    let _ = d.with_window(cx, |window, cx| discover.update(cx, |discover, cx| discover.import_for_test_now(window, cx)));
    let imported = d.until(3000, cx, |cx| cx.update(|cx| discover.read(cx).import_for_test().0 == Some(1))).await.is_some();
    d.ok("Imported 1 feed.", imported, format!("{:?}", cx.update(|cx| discover.read(cx).import_for_test())));
    let note = read(&vault, "Feeds/Subscriptions.md");
    d.ok("imported under a folder heading", note.ends_with(&format!("\n\n## Science\n- [Atom Science]({origin}/atom.xml)\n")), &note);
    with(&view, cx, |p, cx| p.choose_for_test(View::Folder("Science".into()), cx));
    let folder = d.until(8000, cx, |cx| look(&view, cx, |p, _| p.titles_for_test() == ["Cells"])).await.is_some();
    d.ok("the folder lists its feed", folder, format!("{:?}", look(&view, cx, |p, _| p.titles_for_test())));
    d.shot("folder", None, cx).await;
    d.act(cx, |ws, window, cx| ws.maximize_active(false, window, cx));

    // A narrow window shows the list and the reader in turn, with Back.
    let _ = d.with_window(cx, |window, _| window.resize(size(px(900.), px(900.))));
    crate::capture::mac::set_content_size(d.ns(), 900., 900.);
    let single = d.until(3000, cx, |cx| look(&view, cx, |p, _| p.layout_for_test().1)).await.is_some();
    d.ok("single-column layout", single, format!("{:?}", look(&view, cx, |p, _| p.layout_for_test())));
    with(&view, cx, |p, cx| p.open_for_test("Cells", cx));
    d.until(3000, cx, |cx| look(&view, cx, |p, cx| p.header_for_test(cx).1 == "Cells")).await;
    d.shot("narrow", None, cx).await;
    with(&view, cx, |p, cx| p.back_for_test(cx));
    d.frames(100, cx).await;
    d.ok("Back returns to the list", look(&view, cx, |p, _| p.shown_for_test().is_none()), "still reading");
    let _ = d.with_window(cx, |window, _| window.resize(size(px(1400.), px(900.))));
    crate::capture::mac::set_content_size(d.ns(), 1400., 900.);
    d.frames(200, cx).await;

    // An idle pane draws nothing.
    let before = look(&view, cx, |p, _| p.renders);
    d.frames(1000, cx).await;
    let after = look(&view, cx, |p, _| p.renders);
    d.ok("an idle Feeds pane doesn't redraw", after == before, format!("{} renders in a second", after - before));

    // Unloading lets go of the view; showing the tab again comes back where it was.
    with(&view, cx, |p, cx| p.open_for_test("Cells", cx));
    d.frames(200, cx).await;
    d.act(cx, |ws, window, cx| {
        ws.open_launcher_tab(None, window, cx);
    });
    d.frames(200, cx).await;
    let unloaded = d.act(cx, |ws, _, cx| ws.unload_for_test(&id, cx)).unwrap_or(false);
    d.ok("a hidden Feeds tab unloads", unloaded && !d.read(cx, |ws, _| ws.mounted_for_test(&id)), "kept");
    d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    let back = d.until(3000, cx, |cx| d.read(cx, |ws, _| ws.feeds_view(&id)).is_some()).await.is_some();
    let view = pane(&d, &id, cx).unwrap_or(view);
    let restored = d
        .until(3000, cx, |cx| {
            look(&view, cx, |p, cx| p.view_for_test() == View::Folder("Science".into()) && p.header_for_test(cx).1 == "Cells")
        })
        .await
        .is_some();
    d.ok(
        "showing it again comes back to its view and article",
        back && restored,
        format!("{:?}", look(&view, cx, |p, _| p.view_for_test())),
    );

    // Unsubscribe removes the line.
    with(&view, cx, |p, cx| p.unsubscribe_for_test(&format!("{origin}/atom.xml"), cx));
    d.frames(200, cx).await;
    d.ok(
        "Unsubscribe edits the note",
        !read(&vault, "Feeds/Subscriptions.md").contains("atom.xml"),
        read(&vault, "Feeds/Subscriptions.md"),
    );
    // An edit by hand is the authority too.
    let by_hand = read(&vault, "Feeds/Subscriptions.md").replace("- [Essays]", "- [Paul's Essays]");
    let _ = std::fs::write(vault.join("Feeds/Subscriptions.md"), by_hand);
    let renamed =
        d.until(5000, cx, |cx| look(&view, cx, |p, _| p.feeds_for_test().iter().any(|f| f.title == "Paul's Essays"))).await.is_some();
    d.ok(
        "an edit to the note by hand renames the feed",
        renamed,
        format!("{:?}", look(&view, cx, |p, _| p.feeds_for_test().iter().map(|f| f.title.clone()).collect::<Vec<_>>())),
    );
    // Requests carried the reader's Accept header; nothing went beyond 127.0.0.1.
    let requests = start_server().requests();
    d.ok(
        "feeds are fetched with the reader's Accept header",
        requests.iter().any(|r| r.path() == "/feed.xml" && r.header("accept").is_some_and(|a| a.starts_with("application/rss+xml"))),
        format!("{} requests", requests.len()),
    );
    d.summary();
    let _ = SHIFT;
}
