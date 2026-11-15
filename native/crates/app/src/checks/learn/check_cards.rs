//! Decks, phase 2's screens (docs/learn-language-courses.md, section 4),
//! run from the Learn check's deck section with real clicks and keys: the
//! course page's Cards tab (counts, a search, a filter, a card selected
//! with its reviews, suspend and the card leaving the queue), the map's
//! moons of cards (a count, opened past zoom 1.2, a 41-card deck's moon
//! linking to the Cards tab), the Settings tab (a limit edited and written
//! as set by you, then reset), and 20,000 reviews scrolled and filtered.

use std::path::Path;

use gpui_kit::*;

use crate::checks::code::check::Driver;
use crate::learn::LearnPane;
use crate::learn::pane::Page;
use learn::cards::CardState;
use learn::settings::SetBy;

fn look<R>(view: &Entity<LearnPane>, cx: &mut AsyncApp, f: impl FnOnce(&LearnPane, &App) -> R) -> R {
    cx.update(|cx| f(view.read(cx), cx))
}

fn with<R>(
    d: &Driver,
    view: &Entity<LearnPane>,
    cx: &mut AsyncApp,
    f: impl FnOnce(&mut LearnPane, &mut Window, &mut Context<LearnPane>) -> R,
) -> Option<R> {
    let view = view.clone();
    d.with_window(cx, |window, cx| view.update(cx, |pane, cx| f(pane, window, cx)))
}

async fn scanned(d: &Driver, view: &Entity<LearnPane>, after: u64, cx: &mut AsyncApp) -> bool {
    d.until(8000, cx, |cx| look(view, cx, |p, _| p.scans > after)).await.is_some()
}

fn read(vault: &Path, path: &str) -> String {
    std::fs::read_to_string(vault.join(path)).unwrap_or_default()
}

fn mouse(d: &Driver, event: PlatformInput, cx: &mut AsyncApp) {
    d.with_window(cx, |window, cx| {
        window.dispatch_event(event, cx);
    });
    d.draw();
}

async fn click(d: &Driver, at: Point<Pixels>, clicks: usize, cx: &mut AsyncApp) {
    crate::checks::learn::explainer::checks::click_at(d, at, clicks, false, cx).await;
}

/// A wheel turn at `at` (`dy` points; down is negative).
fn wheel(d: &Driver, at: Point<Pixels>, dy: f32, cx: &mut AsyncApp) {
    mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
    mouse(
        d,
        PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        }),
        cx,
    );
}

fn target(view: &Entity<LearnPane>, name: &str, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
    look(view, cx, |p, _| p.cards_target_for_test(name))
}

/// A control scrolled into the pane's view (the course page scrolls), then where it is.
async fn into_view(d: &Driver, view: &Entity<LearnPane>, name: &str, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
    let pane = look(view, cx, |p, _| p.bounds.get());
    for _ in 0..12 {
        let b = target(view, name, cx)?;
        if b.bottom() <= pane.bottom() - px(16.) && b.origin.y >= pane.origin.y + px(16.) {
            return Some(b);
        }
        let dy = if b.bottom() > pane.bottom() { -240. } else { 240. };
        wheel(d, point(pane.origin.x + px(40.) + pane.size.width / 2., pane.origin.y + px(200.)), dy, cx);
        d.frames(60, cx).await;
    }
    target(view, name, cx)
}

/// The course page's tabs as drawn: the row of hinted targets holding the most side by side.
fn tab_row(d: &Driver, view: &Entity<LearnPane>, cx: &mut AsyncApp) -> Vec<Bounds<Pixels>> {
    let within = look(view, cx, |p, _| p.bounds.get());
    let targets: Vec<Bounds<Pixels>> =
        d.with_window(cx, |window, _| window.hint_targets(within).into_iter().map(|(b, _, _)| b).collect()).unwrap_or_default();
    targets
        .iter()
        .map(|b| {
            let mut band: Vec<Bounds<Pixels>> = targets
                .iter()
                .filter(|o| o.size.height < px(48.) && b.size.height < px(48.) && o.origin.y < b.bottom() && b.origin.y < o.bottom())
                .copied()
                .collect();
            band.sort_by(|a, b| a.origin.x.partial_cmp(&b.origin.x).unwrap());
            band
        })
        .max_by_key(|band| band.len())
        .unwrap_or_default()
}

/// Clicks the course page's tab `name`.
async fn click_tab(d: &mut Driver, view: &Entity<LearnPane>, name: &str, cx: &mut AsyncApp) -> bool {
    let index = crate::learn::course_page::TABS.iter().position(|t| *t == name).unwrap_or(0);
    let row = tab_row(d, view, cx);
    if row.len() < crate::learn::course_page::TABS.len() {
        d.ok(
            &format!("cards: the course page's tab row shows every tab ({name})"),
            false,
            format!("{} of {}", row.len(), crate::learn::course_page::TABS.len()),
        );
        return false;
    }
    click(d, row[index].center(), 1, cx).await;
    d.frames(150, cx).await;
    look(view, cx, |p, _| p.chrome_for_test().2) == index
}

fn rows(view: &Entity<LearnPane>, cx: &mut AsyncApp) -> Vec<(String, Vec<CardState>)> {
    look(view, cx, |p, _| p.cards_for_test().map(|c| c.0).unwrap_or_default())
}

fn queued(view: &Entity<LearnPane>, li: usize, cx: &mut AsyncApp) -> Vec<String> {
    look(view, cx, |p, _| {
        let library = p.library_for_test();
        let data = &library.lessons[li];
        library
            .queue(&p.scheduler, chrono::Utc::now(), Some(li))
            .into_iter()
            .filter_map(|q| if let learn::library::Item::Memory(i) = q.item { Some(data.atoms[i].title.clone()) } else { None })
            .collect()
    })
}

/// Types into the focused field after clearing it (Delete, from its end).
async fn retype(d: &Driver, text: &str, cx: &mut AsyncApp) {
    // Every character deleted (the field was clicked at its end).
    for _ in 0..24 {
        d.key(51, "\u{7f}", 0);
    }
    if !text.is_empty() {
        d.type_text(text);
    }
    d.frames(200, cx).await;
}

/// The middle of a stepper's + (its right end).
fn plus(b: Bounds<Pixels>) -> Point<Pixels> {
    point(b.right() - px(12.), b.center().y)
}

pub async fn deck_screens(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, title: &str, cx: &mut AsyncApp) {
    let folder = format!("Learning/{title}");
    let lesson_path = format!("{folder}/{title}.md");
    let li = look(view, cx, |p, _| p.library_for_test().lessons.iter().position(|l| l.lesson.title == title)).unwrap_or(0);

    // ---------- the Cards tab, clicked open: every card, with counts ----------
    with(d, view, cx, |p, _, cx| p.show_course(&lesson_path, cx));
    d.frames(200, cx).await;
    let opened = click_tab(d, view, "Cards", cx).await;
    d.frames(200, cx).await;
    let listed = look(view, cx, |p, _| p.cards_for_test());
    let shown = rows(view, cx);
    d.ok(
        "cards: the Cards tab opens on every card of the lesson's decks, with counts by state",
        opened
            && shown.iter().any(|r| r.0 == "書く")
            && shown.iter().any(|r| r.0 == "食べる")
            && listed.as_ref().is_some_and(|l| l.1.total() >= 6 && l.1.learning > 0),
        format!("opened {opened}, {shown:?} {:?}", listed.as_ref().map(|l| l.1)),
    );
    d.shot("cards-tab", None, cx).await;

    // ---------- a search typed into the field: any field (the meaning "to write") ----------
    if let Some(search) = into_view(d, view, "search", cx).await {
        click(d, point(search.right() - px(10.), search.center().y), 1, cx).await;
    }
    d.type_text("write");
    d.frames(250, cx).await;
    let found = rows(view, cx);
    d.ok(
        "cards: a search finds a card by any field (\"write\" in its meaning)",
        found.iter().map(|r| r.0.as_str()).collect::<Vec<_>>() == ["書く"],
        format!("{found:?}"),
    );

    // ---------- a card selected: shown as its first look, with each review's schedule ----------
    let list = target(view, "list", cx);
    if let Some(list) = list {
        click(d, point(list.origin.x + px(160.), list.origin.y + px(23.)), 1, cx).await;
    }
    d.frames(200, cx).await;
    let (_, selected, _) = look(view, cx, |p, _| p.cards_state_for_test());
    let detail = target(view, "detail", cx).is_some();
    let fields = look(view, cx, |p, _| p.docs.borrow().keys().any(|k| k.contains("#cards-tab#kaku") && k.contains("to write")));
    d.ok(
        "cards: a click on a row selects the card: its fields as its first look shows them, and its reviews",
        selected.as_ref().is_some_and(|s| s.1 == "kaku") && detail && fields,
        format!("{selected:?}, detail {detail}, fields {fields}"),
    );
    d.shot("cards-tab-selected", None, cx).await;

    // ---------- suspend: a card in today's queue leaves it ----------
    // The card: one with a review queued now, found by its heading.
    let queued_card = look(view, cx, |p, _| {
        let library = p.library_for_test();
        let data = &library.lessons[li];
        library.queue(&p.scheduler, chrono::Utc::now(), Some(li)).into_iter().find_map(|q| match q.item {
            learn::library::Item::Memory(i) => data.atoms[i].card.as_ref().map(|c| {
                (c.deck.clone(), c.id.clone(), data.deck_card(i).map_or_else(|| data.atoms[i].title.clone(), |k| k.heading.clone()))
            }),
            _ => None,
        })
    });
    let Some((deck, id, heading)) = queued_card else {
        d.ok("cards: a card is in today's queue to suspend", false, format!("{:?}", queued(view, li, cx)));
        return;
    };
    let search_for = if heading.is_ascii() { heading.clone() } else { id.clone() };
    if let Some(search) = into_view(d, view, "search", cx).await {
        click(d, point(search.right() - px(10.), search.center().y), 1, cx).await;
    }
    retype(d, &search_for, cx).await;
    let shown = rows(view, cx);
    if let (Some(list), Some(at)) = (target(view, "list", cx), shown.iter().position(|r| r.0 == heading)) {
        click(d, point(list.origin.x + px(160.), list.origin.y + px(23. + 46. * at as f32)), 1, cx).await;
    }
    d.frames(150, cx).await;
    let (_, selected, _) = look(view, cx, |p, _| p.cards_state_for_test());
    let is_card = |t: &String, p: &LearnPane| {
        let data = &p.library_for_test().lessons[li];
        data.atom_named(t).and_then(|i| data.atoms[i].card.as_ref()).is_some_and(|c| c.deck == deck && c.id == id)
    };
    let in_queue = |view: &Entity<LearnPane>, cx: &mut AsyncApp| {
        let titles = queued(view, li, cx);
        look(view, cx, |p, _| titles.iter().any(|t| is_card(t, p)))
    };
    let before = in_queue(view, cx);
    if let Some(button) = into_view(d, view, "learn-cards-suspend", cx).await {
        click(d, button.center(), 1, cx).await;
    }
    d.frames(150, cx).await;
    let schedule = learn::deck::schedule_path(&deck);
    let marker = format!("- {id} ·");
    let written = d
        .until(5000, cx, |_| {
            let text = read(vault, &schedule);
            text.contains(&marker) && text.lines().filter(|l| l.starts_with(&marker)).all(|l| l.contains("suspended=yes"))
        })
        .await
        .is_some();
    let after = in_queue(view, cx);
    let states = rows(view, cx);
    d.ok(
        "cards: Suspend writes suspended=yes on each of the card's schedule lines, and it leaves today's queue",
        selected.as_ref().is_some_and(|s| s.1 == id)
            && written
            && before
            && !after
            && states.iter().find(|r| r.0 == heading).is_some_and(|r| r.1.iter().all(|s| *s == CardState::Suspended)),
        format!(
            "{heading} ({id}): searched {:?}, selected {selected:?}, queued before {before}, after {after}; {states:?}; {}",
            look(view, cx, |p, _| p.cards_state_for_test().0.text),
            read(vault, &schedule)
        ),
    );

    // ---------- a filter chosen (the search cleared first) ----------
    if let Some(search) = into_view(d, view, "search", cx).await {
        click(d, point(search.right() - px(10.), search.center().y), 1, cx).await;
    }
    retype(d, "", cx).await;
    let all = rows(view, cx).len();
    if let Some(chip) = into_view(d, view, "filter:Suspended", cx).await {
        click(d, chip.center(), 1, cx).await;
    }
    d.frames(150, cx).await;
    let suspended = rows(view, cx);
    let (query, _, _) = look(view, cx, |p, _| p.cards_state_for_test());
    d.ok(
        "cards: a state filter chosen lists only its cards (Suspended: the one just suspended)",
        query.filter == Some(learn::cards::CardFilter::State(CardState::Suspended))
            && suspended.len() == 1
            && suspended[0].0 == heading
            && all > 1,
        format!("{suspended:?} of {all}"),
    );
    // Back: unsuspended from the detail, the filter on All.
    if let Some(button) = into_view(d, view, "learn-cards-suspend", cx).await {
        click(d, button.center(), 1, cx).await;
    }
    let restored = d
        .until(5000, cx, |_| read(vault, &schedule).lines().filter(|l| l.starts_with(&marker)).all(|l| !l.contains("suspended=yes")))
        .await
        .is_some();
    let back = in_queue(view, cx);
    d.ok("cards: Unsuspend puts it back in today's queue", restored && back, read(vault, &schedule));
    if let Some(chip) = into_view(d, view, "filter:All", cx).await {
        click(d, chip.center(), 1, cx).await;
    }
    d.frames(100, cx).await;

    // ---------- the map: a skill's cards as one moon with its count ----------
    let skill_path = format!("{folder}/Atoms/Skills/New skill.md");
    with(d, view, cx, |p, _, cx| p.show_lesson(&lesson_path, cx));
    d.frames(300, cx).await;
    let graph = look(view, cx, |p, _| p.graph.clone());
    let _ = d.until(5000, cx, |cx| cx.update(|cx| !graph.read(cx).nodes_for_test().1)).await;
    let groups = cx.update(|cx| graph.read(cx).groups_for_test());
    let skill_moon = groups.iter().find(|g| g.0.contains("#cards/skill/") && g.0.ends_with("New skill.md")).cloned();
    let deck_moon = groups.iter().find(|g| g.0.ends_with("Taught deck.md")).cloned();
    let (titles, _) = cx.update(|cx| graph.read(cx).nodes_for_test());
    d.ok(
        "map: a skill's cards are one moon with their count (and a deck's that wait for no skill a moon of the skill teaching them), not a moon each",
        skill_moon.as_ref().is_some_and(|g| g.2 == 2 && g.3) && deck_moon.as_ref().is_some_and(|g| g.2 >= 2 && g.3) && !titles.iter().any(|t| t.0 == "食べる · production"),
        format!("{groups:?}"),
    );
    d.shot("map-moon", None, cx).await;

    // ---------- the skill selected and zoomed past 1.2: its cards one by one ----------
    let at = cx.update(|cx| graph.read(cx).node_point_for_test(&skill_path));
    if let Some(at) = at {
        click(d, at, 1, cx).await;
    }
    d.frames(100, cx).await;
    let picked = look(view, cx, |p, _| p.selected.clone());
    for _ in 0..12 {
        if cx.update(|cx| graph.read(cx).scale()) > 1.4 {
            break;
        }
        let at = cx.update(|cx| graph.read(cx).node_point_for_test(&skill_path)).unwrap_or_default();
        wheel(d, at, 120., cx);
        d.frames(40, cx).await;
    }
    d.frames(300, cx).await;
    let scale = cx.update(|cx| graph.read(cx).scale());
    let (titles, _) = cx.update(|cx| graph.read(cx).nodes_for_test());
    let singles: Vec<String> = titles
        .iter()
        .filter(|t| t.1 == crate::learn::graph_view::NodeKind::Memory && (t.0 == "食べる" || t.0 == "taberu"))
        .map(|t| t.0.clone())
        .collect();
    d.ok(
        "map: its skill selected and the zoom past 1.2, the moon opens into its cards",
        picked.as_deref() == Some(skill_path.as_str()) && scale > 1.2 && singles.len() == 2,
        format!("selected {picked:?}, scale {scale:.2}, {singles:?}"),
    );
    d.shot("map-moon-open", None, cx).await;
    // Zoomed back out, it closes again.
    for _ in 0..12 {
        if cx.update(|cx| graph.read(cx).scale()) < 0.9 {
            break;
        }
        let at = cx.update(|cx| graph.read(cx).node_point_for_test(&skill_path)).unwrap_or_default();
        wheel(d, at, -120., cx);
        d.frames(40, cx).await;
    }
    d.frames(200, cx).await;
    let (titles, _) = cx.update(|cx| graph.read(cx).nodes_for_test());
    d.ok(
        "map: zoomed out again, the moon closes",
        !titles.iter().any(|t| t.1 == crate::learn::graph_view::NodeKind::Memory && t.0 == "taberu"),
        format!("scale {:.2}", cx.update(|cx| graph.read(cx).scale())),
    );

    // ---------- a 41-card deck: never opened on the map; its moon links to the Cards tab ----------
    let big_path = format!("{folder}/Atoms/Decks/Big deck.md");
    let mut big = format!(
        "---\ntype: memory-deck\nlesson: \"[[{title}]]\"\ntaught_in: \"[[Check book.pdf#page=400]]\"\nfields: [word, meaning]\n---\n"
    );
    for k in 0..41 {
        big.push_str(&format!("\n## card {k}\nid: big-{k}\nword: word {k}\nmeaning: meaning {k}\n"));
    }
    let scans = look(view, cx, |p, _| p.scans);
    let _ = std::fs::write(vault.join(&big_path), &big);
    crate::index::of(vault).touched([big_path.clone()]);
    scanned(d, view, scans, cx).await;
    d.frames(300, cx).await;
    cx.update(|cx| graph.update(cx, |g, cx| g.fit(cx)));
    d.frames(300, cx).await;
    let big_moon = cx.update(|cx| graph.read(cx).groups_for_test()).into_iter().find(|g| g.0.ends_with("Big deck.md"));
    let opened_big = if let Some((path, ..)) = &big_moon {
        let at = cx.update(|cx| graph.read(cx).node_point_for_test(path));
        if let Some(at) = at {
            click(d, at, 1, cx).await;
        }
        for _ in 0..12 {
            if cx.update(|cx| graph.read(cx).scale()) > 1.4 {
                break;
            }
            let at = cx.update(|cx| graph.read(cx).node_point_for_test(path)).unwrap_or_default();
            wheel(d, at, 120., cx);
            d.frames(40, cx).await;
        }
        d.frames(200, cx).await;
        let (titles, _) = cx.update(|cx| graph.read(cx).nodes_for_test());
        titles.iter().any(|t| t.0.starts_with("card "))
    } else {
        true
    };
    d.ok(
        "map: a deck of 41 cards is one moon (41) that never opens, even selected and zoomed past 1.2",
        big_moon.as_ref().is_some_and(|g| g.2 == 41) && !opened_big && cx.update(|cx| graph.read(cx).scale()) > 1.2,
        format!("{big_moon:?}, opened {opened_big}"),
    );
    // A double click on it: the Cards tab, filtered to that deck.
    if let Some(at) = big_moon.as_ref().and_then(|(path, ..)| cx.update(|cx| graph.read(cx).node_point_for_test(path))) {
        click(d, at, 2, cx).await;
    }
    d.frames(250, cx).await;
    let (page, tab) = look(view, cx, |p, _| (p.page.clone(), p.chrome_for_test().2));
    let (query, _, _) = look(view, cx, |p, _| p.cards_state_for_test());
    let listed = rows(view, cx);
    let in_library = look(view, cx, |p, _| {
        let library = p.library_for_test();
        let direct = library
            .cards(li, &p.scheduler, chrono::Utc::now(), &learn::cards::CardQuery { deck: Some(big_path.clone()), ..Default::default() })
            .rows
            .len();
        let atoms = library.lessons[li].atoms.iter().filter(|a| a.card.as_ref().is_some_and(|c| c.deck == big_path)).count();
        (direct, atoms, p.course_for_test().is_some())
    });
    d.ok(
        "map: the 41-card moon links to the Cards tab, filtered to its deck",
        page == Page::Course(lesson_path.clone())
            && tab == crate::learn::course_page::CARDS
            && query.deck.as_deref() == Some(big_path.as_str())
            && listed.len() == 41,
        format!("{page:?} tab {tab}, {query:?}, {} rows; the library lists {in_library:?}", listed.len()),
    );
    let scans = look(view, cx, |p, _| p.scans);
    let _ = std::fs::remove_file(vault.join(&big_path));
    crate::index::of(vault).touched([big_path.clone()]);
    scanned(d, view, scans, cx).await;

    // ---------- the Settings tab: a limit edited (set by you), then reset ----------
    let set = click_tab(d, view, "Settings", cx).await;
    d.frames(150, cx).await;
    let before = look(view, cx, |p, _| p.settings_for_test());
    if let Some(stepper) = into_view(d, view, "learn-settings-new", cx).await {
        click(d, plus(stepper), 1, cx).await;
    }
    let want = before.map(|((n, _), _)| n + 1).unwrap_or(0);
    let written = d
        .until(5000, cx, |_| {
            let text = read(vault, &lesson_path);
            text.contains(&format!("new_per_day: {want}\n")) && text.contains("new_per_day: you")
        })
        .await
        .is_some();
    let now = look(view, cx, |p, _| p.settings_for_test());
    d.ok(
        "settings: + on the lesson's new cards a day writes it, set by you, and the page shows who set it",
        set && written && now.is_some_and(|((n, by), _)| n == want && by == SetBy::You),
        format!(
            "{before:?} -> {now:?}; {}",
            read(vault, &lesson_path).lines().filter(|l| l.contains("per_day") || l.contains("set_by")).collect::<Vec<_>>().join(" | ")
        ),
    );
    // Learn's own limits across lessons: Learning/Settings.md.
    if let Some(stepper) = into_view(d, view, "learn-settings-all-new", cx).await {
        click(d, plus(stepper), 1, cx).await;
    }
    let path = learn::settings::path();
    let across = d
        .until(5000, cx, |_| read(vault, &path).contains("new_per_day: 35") && read(vault, &path).contains("new_per_day: you"))
        .await
        .is_some();
    d.ok("settings: + on Learn's new cards a day (all lessons) writes Learning/Settings.md, set by you", across, read(vault, &path));
    d.frames(100, cx).await;
    d.shot("learn-settings", None, cx).await;
    // Reset to default, both.
    if let Some(reset) = into_view(d, view, "learn-settings-new:reset", cx).await {
        click(d, reset.center(), 1, cx).await;
    }
    d.frames(100, cx).await;
    if let Some(reset) = into_view(d, view, "learn-settings-all-new:reset", cx).await {
        click(d, reset.center(), 1, cx).await;
    }
    let reset = d
        .until(5000, cx, |_| {
            !read(vault, &lesson_path).contains("new_per_day: you")
                && !read(vault, &path).contains("new_per_day: you")
                && read(vault, &path).contains("new_per_day: 30")
        })
        .await
        .is_some();
    let now = look(view, cx, |p, _| p.settings_for_test());
    d.ok(
        "settings: Reset to default puts both back, no longer set by you",
        reset
            && now.is_some_and(|((n, by), (all, all_by))| {
                Some(n) == before.map(|b| b.0.0) && by == SetBy::Default && all == 30 && all_by == SetBy::Default
            }),
        format!("{now:?}"),
    );

    // ---------- the dashboard's memory counts ----------
    with(d, view, cx, |p, _, cx| p.set_course_tab_for_test(crate::learn::course_page::HOME, cx));
    d.frames(200, cx).await;
    let counts = ["memory:Taught, not started", "memory:Leeches"].map(|k| target(view, k, cx).is_some());
    let summary = look(view, cx, |p, _| p.course_for_test().map(|r| (r.summary.taught_not_started, r.summary.leeches.len())));
    d.ok(
        "dashboard: Home's rail counts taught-not-started cards and leeches",
        counts.iter().all(|c| *c) && summary.is_some(),
        format!("{counts:?} {summary:?}"),
    );

    at_scale(d, view, vault, title, cx).await;
}

/// 20,000 reviews (10,000 cards, two reviews each, every one scheduled):
/// the Cards tab listed, searched, filtered and scrolled; the map drawn.
async fn at_scale(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, title: &str, cx: &mut AsyncApp) {
    let folder = format!("Learning/{title}");
    let lesson_path = format!("{folder}/{title}.md");
    let deck_path = format!("{folder}/Atoms/Decks/Scale deck.md");
    let schedule_path = learn::deck::schedule_path(&deck_path);
    let now = chrono::Utc::now();
    let scheduler = learn::schedule::Scheduler::default();
    let mut deck = format!(
        "---\ntype: memory-deck\nlesson: \"[[{title}]]\"\nrequires: [\"[[New skill]]\"]\nfields: [word, reading, meaning]\nreviews:\n  - name: recognition\n    front: [word]\n    back: [reading, meaning]\n  - name: production\n    front: [meaning]\n    back: [word]\n---\n"
    );
    let mut schedule = learn::deck::new_schedule("Scale deck");
    for c in 0..10_000 {
        deck.push_str(&format!(
            "\n## word {c}\nid: s{c}\nword: 語{c}\nreading: ご{c}\n\n### Meaning\nmeaning {c}, with a longer gloss to read\n"
        ));
        // Spread over the last weeks: some due, some not, a few lapsed.
        let at = now - chrono::Duration::hours(1 + (c % 400) as i64);
        let mut memory = scheduler.review(&Default::default(), learn::schedule::Rating::Good, at).unwrap_or_default();
        memory.lapses = (c % 13) as u32;
        for review in ["recognition", "production"] {
            schedule.push_str(&learn::deck::line(
                &format!("s{c}"),
                review,
                &learn::deck::Entry { memory, score: Some(1.), ..Default::default() },
            ));
            schedule.push('\n');
        }
    }
    let scans = look(view, cx, |p, _| p.scans);
    let started = std::time::Instant::now();
    let _ = std::fs::write(vault.join(&deck_path), &deck);
    let _ = std::fs::write(vault.join(&schedule_path), &schedule);
    crate::index::of(vault).touched([deck_path.clone(), schedule_path.clone()]);
    let read_in = scanned(d, view, scans, cx).await;
    let scan_ms = started.elapsed().as_secs_f32() * 1000.;
    with(d, view, cx, |p, _, cx| p.show_cards(&lesson_path, None, None, None, cx));
    d.frames(400, cx).await;
    let listed = look(view, cx, |p, _| p.cards_for_test());
    let (all_ms, render_ms, page_ms) = listed.as_ref().map_or((0., 0., 0.), |l| (l.2, l.3, l.4));
    let total = listed.as_ref().map_or(0, |l| l.0.len());
    // A search, typed.
    if let Some(search) = into_view(d, view, "search", cx).await {
        click(d, point(search.right() - px(10.), search.center().y), 1, cx).await;
    }
    retype(d, "42", cx).await;
    let searched = look(view, cx, |p, _| p.cards_for_test());
    let search_ms = searched.as_ref().map_or(0., |l| l.2);
    let found = searched.as_ref().map_or(0, |l| l.0.len());
    retype(d, "", cx).await;
    // A filter.
    if let Some(chip) = into_view(d, view, "filter:Leeches", cx).await {
        click(d, chip.center(), 1, cx).await;
    }
    d.frames(150, cx).await;
    let filtered = look(view, cx, |p, _| p.cards_for_test());
    let filter_ms = filtered.as_ref().map_or(0., |l| l.2);
    let leeches = filtered.as_ref().map_or(0, |l| l.0.len());
    if let Some(chip) = into_view(d, view, "filter:All", cx).await {
        click(d, chip.center(), 1, cx).await;
    }
    d.frames(150, cx).await;
    // Scrolled: each wheel turn handled and drawn.
    let list = target(view, "list", cx);
    let mut frames = Vec::new();
    let mut handled_ms: Vec<f32> = Vec::new();
    let mut page_renders = 0;
    let mut idle_renders = 0;
    let (mut page_before, mut page_after_wheel) = ((0., 0.), (0., 0.));
    if let Some(list) = list {
        let at = point(list.origin.x + px(200.), list.origin.y + px(120.));
        mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
        d.frames(100, cx).await;
        // Idle first: how often the page renders with nothing happening.
        let idle = look(view, cx, |p, _| p.course_renders_for_test());
        d.frames(600, cx).await;
        idle_renders = look(view, cx, |p, _| p.course_renders_for_test()) - idle;
        let renders = look(view, cx, |p, _| p.course_renders_for_test());
        page_before = look(view, cx, |p, _| p.course_scroll_for_test());
        for _ in 0..40 {
            let t = std::time::Instant::now();
            d.with_window(cx, |window, cx| {
                window.dispatch_event(
                    PlatformInput::ScrollWheel(ScrollWheelEvent {
                        position: at,
                        delta: ScrollDelta::Pixels(point(px(0.), px(-300.))),
                        modifiers: Modifiers::default(),
                        touch_phase: TouchPhase::Moved,
                    }),
                    cx,
                );
            });
            let handled = t.elapsed().as_secs_f32() * 1000.;
            d.draw();
            frames.push(t.elapsed().as_secs_f32() * 1000.);
            handled_ms.push(handled);
            d.frames(16, cx).await;
        }
        page_renders = look(view, cx, |p, _| p.course_renders_for_test()) - renders;
        page_after_wheel = look(view, cx, |p, _| p.course_scroll_for_test());
    }
    handled_ms.sort_by(f32::total_cmp);
    let handled = handled_ms.get(handled_ms.len() / 2).copied().unwrap_or(0.);
    let scrolled = look(view, cx, |p, _| p.cards_scroll_for_test());
    let page_after = look(view, cx, |p, _| p.cards_for_test().map_or(0., |l| l.4));
    frames.sort_by(f32::total_cmp);
    let (median, worst) = (frames.get(frames.len() / 2).copied().unwrap_or(0.), frames.last().copied().unwrap_or(0.));
    log::info!(
        "learn: 20,000 reviews: read in {scan_ms:.0} ms; the Cards tab listed {total} cards in {all_ms:.1} ms (the tab's render {render_ms:.1} ms, the page's {page_ms:.1} ms, {page_after:.1} ms after scrolling); a search {search_ms:.1} ms ({found} found); leeches {filter_ms:.1} ms ({leeches}); a wheel turn handled and drawn: median {median:.1} ms (handled {handled:.1} ms), worst {worst:.1} ms of {}, the course page rendered {page_renders} times meanwhile ({idle_renders} in 600 ms idle; its last render in parts, ms: {:?}); scrolled {scrolled:.0} pt",
        frames.len(),
        look(view, cx, |p, _| p.course_parts_for_test())
    );
    d.ok(
        "cards at scale: 20,000 reviews list, search and filter in under 150 ms, and a wheel turn draws in under 35 ms (median), the page's render under 15 ms",
        read_in && total >= 10_000 && found >= 100 && leeches > 0 && all_ms < 150. && search_ms < 150. && filter_ms < 150. && median < 35. && page_after < 15. && scrolled > 1000.,
        format!("listed {total} in {all_ms:.1} ms, search {search_ms:.1} ms ({found}), leeches {filter_ms:.1} ms ({leeches}), wheel median {median:.1} ms worst {worst:.1} ms, scrolled {scrolled:.0}"),
    );
    // The innermost scroll area under the pointer takes the wheel
    // (gpui-fast's twenty-fifth patch): the list scrolls, the page doesn't.
    d.ok(
        "cards: a wheel over the list scrolls the list only, not the course page around it",
        scrolled > 1000. && page_before.1 > 0. && page_after_wheel.0 == page_before.0,
        format!(
            "list scrolled {scrolled:.0} pt; the page at {:.0} of {:.0} pt before, {:.0} after",
            page_before.0, page_before.1, page_after_wheel.0
        ),
    );
    // The map: its moons, drawn.
    with(d, view, cx, |p, _, cx| p.show_lesson(&lesson_path, cx));
    d.frames(400, cx).await;
    let graph = look(view, cx, |p, _| p.graph.clone());
    let mut draws = Vec::new();
    for _ in 0..20 {
        let t = std::time::Instant::now();
        cx.update(|cx| graph.update(cx, |g, cx| g.zoom_centre(1.01, cx)));
        d.draw();
        draws.push(t.elapsed().as_secs_f32() * 1000.);
        d.frames(16, cx).await;
    }
    draws.sort_by(f32::total_cmp);
    let groups = cx.update(|cx| graph.read(cx).groups_for_test());
    let map_median = draws.get(draws.len() / 2).copied().unwrap_or(0.);
    log::info!("learn: 20,000 reviews on the map: {} moons of cards, a frame drawn: median {map_median:.1} ms", groups.len());
    d.ok(
        "map at scale: 10,000 cards are one moon, and a frame draws in under 50 ms (median)",
        groups.iter().any(|g| g.2 >= 10_000) && map_median < 50.,
        format!("{groups:?}, median {map_median:.1} ms"),
    );
    // Gone again, for the steps after.
    let scans = look(view, cx, |p, _| p.scans);
    let _ = std::fs::remove_file(vault.join(&deck_path));
    let _ = std::fs::remove_file(vault.join(&schedule_path));
    crate::index::of(vault).touched([deck_path, schedule_path]);
    scanned(d, view, scans, cx).await;
}
