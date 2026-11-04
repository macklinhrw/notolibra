# Feeds (0.2.209)

**Requested September 28, 2026.** Macklin asked for an RSS feed reader applet. His notes give the context:

- **2026-09-25:** he names Readwise Reader, Inoreader, Feedly and Instapaper as "closest product territory to my own". He is interested in AI working over feeds ("organize all the latest news, give me a list of anything AI related that I would find interesting") and in podcasts, since "RSS is the standard way that podcasts use to share".
- **The vault's Obsidian RSS Reader plugin** has no feeds left. Its template shows the saved-article shape he used: `link`, `author`, `published` and `tags` properties, then the title and content.
- **2026-09-27:** after the Pomodoro log, he set the pattern that an applet's notes live in their own folder, as Tasks and conversations do.

## Defaults chosen in this increment (open for review)

Macklin did not choose between these options. They are engineering defaults with their reasons.

1. **Subscriptions are a Markdown note**, `Feeds/Subscriptions.md`, with one `- [Title](feed address)` per feed and `##` headings as folders. Like the Tasks applet's Inbox, it is the authority: editing, reordering or deleting lines by hand changes the applet, and adding, importing or unsubscribing in the applet edits the note. The folder is set in Settings → Notes & templates → **Feeds folder** and moves with its folder in Files.
2. **Saved articles are notes in a folder per feed**, `Feeds/<Feed title>/<Article title>.md`. Each has the standard new-note properties plus `source`, `feed`, `author` and `published`, and a title that links to the original. The article text is converted to Markdown with its links and images. A second save of the same title gets a number.
3. **Fetched articles, and read and starred marks, are app data**, not notes. Articles are other people's content, fetched again whenever needed, like a search index. Read and starred marks are operational state, like notification state; starred is "keep in view", while saving is the durable action. The cache keeps each feed's newest 200 articles, plus starred ones.
4. **Feeds refresh while the app is open**: when the vault opens, then every 30 minutes per feed (checked every 5 minutes), and on demand. Requests are conditional (`ETag`/`Last-Modified`) and time out after 20 seconds; bodies over 8 MB are refused.
5. **Every newly fetched article starts unread**, including a new subscription's back catalogue; **Mark all as read** (with Undo) clears it. Opening an article marks it read. It stays in the Unread list until the view changes.
6. **Articles are shown sanitized in the app** rather than in a web view:
   - scripts, styles, forms, frames, embedded objects and inline styles are removed;
   - links and images are made absolute, and images load lazily without a referrer;
   - links open in the browser;
   - a feed that publishes only summaries shows the summary with a link to the original.

   Fetching the full page for such feeds is not in this increment.
7. **Podcast episodes play in the reader**, from the feed's audio enclosure. They are not downloaded.
8. **No notifications or AI features yet.** New articles don't ring the bell, and Chat can't read feeds.

## Discover (0.2.209, September 28, 2026)

**Requested.** Macklin asked for a discovery screen, as Feedly and other readers have, to search for feeds and choose ones to follow, using Paul Graham's blog as the example. That example shows why discovery needs more than a search box:

- **paulgraham.com has no feed.** Its RSS page points to a feed Aaron Swartz scraped, `aaronsw.com/2002/feeds/pgessays.rss`. It still has about 50,000 Feedly followers, but its newest essay is "Superlinear Returns" (October 2023). The essay list now has about ten newer essays.
- **Feedly also lists a third-party scraper**, `brianvia.blog/feeds/paul-graham.xml`, updated September 15, 2026 by Feedly's record. It did not answer when checked from here.
- **The dependable way to follow him is his essay list itself.**

**What Discover does.** It is the first sidebar entry, the **+** button, and what opens while you have no feeds. It replaces the add-feed popover.

- **Browsing.** With nothing typed, it shows a built-in collection by topic: Essays & ideas, Programming, AI, Science, Design, News and Podcasts. There are 37 sources, all checked on September 28, 2026 to parse and to have posted recently.
- **Searching by words.** Typing searches that collection, Feedly's public feed directory and Apple Podcasts together, and says so under the results.
- **A web address** finds that site's feeds: advertised ones, then common locations. Built-in entries for the same site are listed first. For `paulgraham.com`, discovery finds the scraped feed, because the site sends `/rss` there. That feed's items carry no dates, so it can't be badged, but its preview shows its newest essay is from 2023. The built-in page follow is listed above it.
- **Each result** shows its site, followers or episode count, and last update. A feed with no posts for six months, or one the directory marks dormant, is badged "No posts since …". **Latest posts** fetches the newest items live, before you follow.
- **Follow** adds the feed to the Subscriptions note, in the folder typed under **Add to folder**. A followed result says **Following**, which opens the feed.
- **OPML import** moved here.

**Following a page.** A site with no feed can be followed directly. If an address has no feed but its page lists links, Discover offers to follow the page. The built-in collection's Paul Graham entry does this with `paulgraham.com/articles.html`.

- The feed service reads the page's same-site links: in page order, outside navigation, headers and footers, and skipping non-titles such as "RSS" or "Home". Each becomes an article that links to the original.
- Everything the page lists when first followed starts unread, as a feed's back catalogue does (0.2.210; see below). Links that appear later arrive unread and list first.
- The subscription is an ordinary line in the note; the service remembers that the address is a page.
- An address that was a feed and starts returning a web page is reported as an error, not silently followed as a page.

**Defaults chosen (open for review):**
- **Search providers.** Search goes to Feedly's public search endpoint (`cloud.feedly.com/v3/search/feeds`, no account) and Apple's iTunes Search API, so the words you search are sent to both. Whether Feedly's terms allow this use in a proprietary product has not been reviewed; the endpoints are isolated in `FeedService.search`, so another provider, or a directory of our own, can replace them.
- **Follow page.** Pages are followed without fetching each linked article's text; the reader offers "Read on …".
- **The built-in collection** is a starting point chosen here, not Macklin's list.

## Using it

**Open it** from the ribbon (the RSS icon) or New tab → Applets → Explore → Feeds.

**Add feeds** in **Discover** (the sidebar's first entry, or **+**): search by name or topic, paste a website or feed address, or browse the collection; see [Discover](#discover-0209-september-28-2026). **Import OPML…** there brings subscriptions from another reader (Feedly, Inoreader, NetNewsWire and others export OPML), keeping their folders.

**The sidebar** shows:
- All articles and Starred;
- feeds, with folders that collapse and act as views;
- unread counts, and a warning icon when a feed fails;
- each feed's **⋯** menu: Refresh, Mark all as read, Open website, and Unsubscribe (which asks you to confirm);
- **Subscriptions note**, which opens the note.

**The list** shows Unread or All, newest first, with the feed, time, title, a short summary and a thumbnail. The check-mark button marks the view as read, with Undo.

**The reader** uses your note typography (font, size, line spacing and width). It offers Star, Mark as read/unread, **Save as note** (then **Open note**) and Open original.

**Keys:** `j`/`k` or ↓/↑ move and open, `s` stars, `m` toggles read, `o` or `v` opens the original, `⇧A` marks all read, and `r` refreshes.

**Narrow panes** show the list and the reader in turn, with Back. Below 700px the sidebar becomes an overlay.

Links in Discover and in articles use the interface link color, which stays readable in every theme; see [Feeds and the contrast sweep](theme-contrast.md#feeds-and-the-contrast-sweep-02210).

## Architecture

| File | Role |
| --- | --- |
| `src/feeds/parse.ts` | RSS 2.0, RSS 1.0/RDF, Atom and JSON Feed into one shape: ids, links made absolute, dates, authors, plain-text summaries, first images and audio enclosures. Also feed discovery in HTML, a page's links for following it, and OPML. Uses fast-xml-parser, with no DOM |
| `src/feeds/directory.ts` | The built-in collection by topic, and its local search |
| `src/feeds/Discover.tsx` | The Discover screen: collection, search, site addresses, previews, Follow |
| `src/feeds/subscriptions.ts` | The Subscriptions note: parse (skipping frontmatter and code), add to a folder, remove, rename |
| `electron/feeds.ts` | `FeedService` in the main process. It fetches (four at a time, conditionally, and decodes the declared charset), merges items by id, and caches per vault in `userData/feeds/<vault hash>/`, one JSON file per feed plus `marks.json`. It serves list and article queries, marks, mark-all, discovery, directory search (Feedly, Apple Podcasts), previews and page following, and emits `feeds:changed` |
| `src/feeds/store.ts` | The note as a shared draft; `useFeedSync`, app-wide, keeps the main process's list in step with the note; note edits go through the Tasks applet's edit queue; list queries refresh on changes |
| `src/feeds/article.ts` | The sanitizer (DOMPurify), and `articleNote`, which builds the saved note with Turndown |
| `src/feeds/FeedsPane.tsx` | The applet |

Supporting changes:

- **Note creation.** It gains the `feeds` kind: the Subscriptions note, or with `feed`, a saved article in that feed's folder. Titles become file names without filename punctuation, and are shortened at a word boundary past 120 characters.
- **Registration.** The ribbon item `feeds` is shown by default. The pane kind `feeds` opens among the documents.
- **Dependencies.** fast-xml-parser 5.11.1 and Turndown 7.2.4 (both MIT) were added and listed in `THIRD_PARTY_NOTICES.md`.

## Not included

- Fetching the full text of summary-only feeds (for example with a readability extractor).
- Highlights in articles, as the Ebook reader has.
- AI summaries or filtering of feeds, and a Chat tool that reads them.
- Notifications for new articles.
- Downloading podcasts, and playback that continues after leaving the article.
- OPML export.
- Refreshing while the app is closed.
- Feeds that need a login or a cookie.

## Validation

- `tests/feeds.test.ts` covers:
  - page links, the built-in collection, directory search mapping (dormant feeds, podcasts, duplicates and non-feeds), previews, and following a page (first links read, new links unread);
  - parsing each format, including podcast enclosures, relative links, entities and non-feeds;
  - discovery and OPML;
  - editing the Subscriptions note;
  - the feed service with a fake network: fetch, cache on disk, 304 answers, new items keeping marks, errors, mark all, and discovery from a site address;
  - naming saved articles and creating them in the feed's folder;
  - the setting.
- `npm run test:feeds` is a hidden desktop test against a local web server, which also stands in for the directories. It covers:
  - Discover: the collection and topics, search with followers, the inactive badge, podcasts and the attribution, a live preview, and Follow and Following;
  - an address without a feed, followed as a page: first links read, a new link unread, and Read on;
  - following, which writes the note;
  - unread counts, and the list order;
  - reading, including that scripts, inline styles and handlers are gone, links and images are absolute, and the page title is untouched;
  - read-and-stays-listed, `j` and `s`, and the Starred view;
  - Save as note, with the Markdown and properties checked;
  - podcast audio;
  - refresh bringing a new post, and mark all read with Undo;
  - OPML import into a folder view;
  - the narrow single-column layout with Back;
  - unsubscribing.

  Screenshots go to `.impeccable/review/feeds-*.png`.

## Links before the first feed (0.2.209, September 28, 2026)

**Reported.** Macklin clicked a post in a Discover preview (Farnam Street) before following any feed, and got `ENOENT: no such file or directory, lstat '…/roam/Feeds'` instead of the article.

**Cause.** The applet opened web links through the note-link handler with the Subscriptions note as the source. That handler resolves links relative to their note, and first checks that the note's folder exists. With nothing followed yet, `Feeds/` did not exist, so every link in Discover, and in the reader, failed before reaching the browser.

**Fix.**
- Web links in Feeds now use their own handler (`openExternal`, IPC `link:external`). It involves no note and accepts only http, https and mailto addresses.
- **Keyboard focus.** The same test run found a focus loss. After using the reader's toolbar, `j`/`k` left keyboard focus on the page body while the next article loaded, so further keys stopped working. Keyboard moves now focus the new article's row, or the applet in single-column mode.

`npm run test:feeds` now clicks a preview link before anything is followed, clicks an article link and Open original, and checks that focus stays in the applet. The test records opened links in place of the browser.

## A followed page starts unread (0.2.210, September 28, 2026)

**Reported.** After Macklin followed Paul Graham's essays, the feed showed nothing unread, and its Unread view said "You're all caught up".

**Cause.** This was the Discover default rather than a bug: the links a page listed when first followed were marked read, so only essays added later would arrive unread. A feed's back catalogue, by contrast, starts unread.

**Decision.** Macklin chose that a followed page behave like a feed: every link it lists when first followed starts unread. For Paul Graham that is about 230 essays. Mark all as read clears them. The alternatives offered were the newest 10 unread, or keeping them read but opening the page on All.

**Existing subscriptions.** Read marks outlive unsubscribing, so re-following would not have helped. When a vault's feeds load, the service clears the marks the old rule wrote. Those marks all carry the moment of the first fetch, which is also when the page's first link was added. Marks from actually reading an essay carry other times and are kept.

**Validation.** In `tests/feeds.test.ts`, a new follow starts unread and a later link lists first, and the old marks are cleared while a genuine read is kept. `npm run test:feeds` checks the same in the app.

## Native app (October 19, 2026)

The native app (`native/`) has the applet too, with the same notes and behaviour; see [native/README.md, Feeds applet](../native/README.md#feeds-applet).

- **Shared with Electron:** the Subscriptions note (same parser and line edits) and saved articles. A saved note's Markdown is the same bytes: the native sanitizer and Turndown port are checked against DOMPurify and Turndown run in the Electron app's own window (`archive/electron/scripts/native-editor/capture-electron-feeds-articles.mjs`, 17 cases).
- **Not shared:** the fetched-article cache and read, starred and saved marks, which are app data in each app's own support folder (the native one keeps Electron's JSON shapes).
- **Reader:** the native reader shows the article as the Markdown it would save, in the note editor's Reading view, rather than as sanitized HTML; the decision and the alternative (the EPUB reader's Blitz engine) are recorded in the native README.
- **Links** open in the native app's browser pane (mail links in the mail app).
- **Podcasts** play through the native player in the reader's header (Play/Pause, time, seeking), loading nothing until Play.
- **Validation:** `cargo test -p feeds` and the hidden `NOTOLIBRA_FEEDS_TEST=1` check (a port of `npm run test:feeds` against a local server).

## Vim mode (November 3, 2026)

Feeds keep their own letters; Space, which they never used, is the leader in Vim mode as in every pane. See [keymaps.md → One leader everywhere](keymaps.md#one-leader-everywhere).
