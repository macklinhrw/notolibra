//! How chats are organized (`src/shared/chat-threads.ts`, after T3 Code's
//! thread lifecycle, upstream ff1db03, MIT): pinned chats above the active
//! inbox, quiet chats settling after three days, and plain-text previews.

use crate::types::{Lifecycle, Millis, Settled, ThreadStatus, ThreadSummary};
use regex::Regex;
use std::sync::LazyLock;

pub const AUTO_SETTLE_AFTER: Millis = 3 * 24 * 60 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Pinned,
    Active,
    Settled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrganizeAction {
    Pin,
    Unpin,
    Settle,
    Unsettle,
}

/// What lifecycle rules read about a chat.
#[derive(Clone, Copy, Debug)]
pub struct Activity {
    pub status: ThreadStatus,
    pub last_activity_at: Millis,
    pub waiting: bool,
}

pub fn is_settled(lifecycle: &Lifecycle, activity: Activity, now: Millis) -> bool {
    if let Some(settled) = lifecycle.settled {
        return settled == Settled::Settled;
    }
    if lifecycle.pinned_at.is_some() || activity.status.busy() || activity.waiting {
        return false;
    }
    activity.last_activity_at < now - AUTO_SETTLE_AFTER
}

fn activity_of(summary: &ThreadSummary) -> Activity {
    Activity { status: summary.status, last_activity_at: summary.last_activity_at, waiting: summary.waiting }
}

pub fn section_of(summary: &ThreadSummary, now: Millis) -> Section {
    if is_settled(&summary.lifecycle, activity_of(summary), now) {
        Section::Settled
    } else if summary.lifecycle.pinned_at.is_some() {
        Section::Pinned
    } else {
        Section::Active
    }
}

pub fn settled_time(summary: &ThreadSummary) -> Millis {
    match (summary.lifecycle.settled, summary.lifecycle.settled_at) {
        (Some(Settled::Settled), Some(at)) if at != 0 => at,
        _ => summary.last_activity_at,
    }
}

fn unsettle(from: &Lifecycle, now: Millis) -> Lifecycle {
    Lifecycle { pinned_at: from.pinned_at, settled: Some(Settled::Active), settled_at: None, unsettled_at: Some(now) }
}

/// `organize`: the lifecycle after an action from the list.
pub fn organize(lifecycle: &Lifecycle, activity: Activity, action: OrganizeAction, now: Millis) -> Lifecycle {
    match action {
        OrganizeAction::Pin => {
            let pinned = Lifecycle { pinned_at: Some(now), ..lifecycle.clone() };
            if is_settled(lifecycle, activity, now) { unsettle(&pinned, now) } else { pinned }
        }
        OrganizeAction::Unpin => Lifecycle { pinned_at: None, ..lifecycle.clone() },
        OrganizeAction::Settle => Lifecycle { settled: Some(Settled::Settled), settled_at: Some(now), unsettled_at: None, ..lifecycle.clone() },
        OrganizeAction::Unsettle => unsettle(lifecycle, now),
    }
}

/// `wake`: real activity returns a chat to automatic handling, waking it if settled.
pub fn wake(lifecycle: &Lifecycle, activity: Activity, now: Millis) -> Lifecycle {
    let was_settled = is_settled(lifecycle, activity, now);
    Lifecycle {
        pinned_at: lifecycle.pinned_at,
        settled: None,
        settled_at: None,
        unsettled_at: if was_settled { Some(now) } else { lifecycle.unsettled_at },
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Groups {
    pub pinned: Vec<ThreadSummary>,
    pub active: Vec<ThreadSummary>,
    pub settled: Vec<ThreadSummary>,
}

/// `groupThreads`: pinned newest-pinned first; active by creation,
/// re-anchored on re-entry; settled by when they wrapped up.
pub fn group_threads(threads: &[ThreadSummary], now: Millis, query: &str) -> Groups {
    let terms: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let mut groups = Groups::default();
    for thread in threads {
        let text = format!("{} {}", thread.title, thread.preview).to_lowercase();
        if terms.iter().all(|term| text.contains(term.as_str())) {
            match section_of(thread, now) {
                Section::Pinned => groups.pinned.push(thread.clone()),
                Section::Active => groups.active.push(thread.clone()),
                Section::Settled => groups.settled.push(thread.clone()),
            }
        }
    }
    groups.pinned.sort_by_key(|t| std::cmp::Reverse(t.lifecycle.pinned_at.unwrap_or(0)));
    groups.active.sort_by_key(|t| std::cmp::Reverse(t.created_at.max(t.lifecycle.unsettled_at.unwrap_or(0))));
    groups.settled.sort_by_key(|t| std::cmp::Reverse(settled_time(t)));
    groups
}

/// `previewText`: a message as one line of plain text.
pub fn preview_text(markdown: &str) -> String {
    static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"```[^\n]*\n?").unwrap());
    static WIKI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!?\[\[([^\]|#]+)(?:#[^\]|]*)?(?:\|([^\]]*))?\]\]").unwrap());
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!?\[([^\]]*)\]\([^)]*\)").unwrap());
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\*\*|__|~~|`)").unwrap());
    static EMPHASIS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(^|[\s(])[*_]([^*_\s][^*_]*?)[*_]([\s).,!?:;]|$)").unwrap());
    static BLOCKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s{0,3}(?:#{1,6}\s+|>\s?|[-*+]\s+|\d+[.)]\s+)").unwrap());
    let text = FENCE.replace_all(markdown, " ");
    let text = WIKI.replace_all(&text, |c: &regex::Captures| {
        match c.get(2).map(|m| m.as_str()).filter(|l| !l.is_empty()) {
            Some(label) => label.to_owned(),
            None => {
                let target = &c[1];
                target.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(target).to_owned()
            }
        }
    });
    let text = LINK.replace_all(&text, "$1");
    let text = MARKS.replace_all(&text, "");
    // The JS lookahead keeps the closing character; here it is put back.
    let mut text = text.into_owned();
    loop {
        let next = EMPHASIS.replace_all(&text, "$1$2$3").into_owned();
        if next == text {
            break;
        }
        text = next;
    }
    let text = BLOCKS.replace_all(&text, "");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `shortTime`: now, 5m, 3h, 2d, 3w, then the date.
pub fn short_time(at: Millis, now: Millis) -> String {
    let minutes = (now - at).max(0) / 60_000;
    if minutes < 1 {
        return "now".into();
    }
    if minutes < 60 {
        return format!("{minutes}m");
    }
    if minutes < 24 * 60 {
        return format!("{}h", minutes / 60);
    }
    let days = minutes / (24 * 60);
    if days < 7 {
        return format!("{days}d");
    }
    if days < 35 {
        return format!("{}w", days / 7);
    }
    use chrono::{Datelike, Local, TimeZone};
    let date = Local.timestamp_millis_opt(at).single();
    let this_year = Local.timestamp_millis_opt(now).single().map(|d| d.year());
    match date {
        Some(date) if Some(date.year()) == this_year => date.format("%b %-d").to_string(),
        Some(date) => date.format("%b %-d, %Y").to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Millis = 3_600_000;
    const DAY: Millis = 24 * HOUR;

    fn now() -> Millis {
        use chrono::{Local, TimeZone};
        Local.with_ymd_and_hms(2026, 9, 29, 12, 0, 0).unwrap().timestamp_millis()
    }

    fn chat(id: &str) -> ThreadSummary {
        ThreadSummary {
            id: id.into(),
            title: id.into(),
            created_at: now() - HOUR,
            updated_at: now() - HOUR,
            status: ThreadStatus::Idle,
            preview: String::new(),
            last_activity_at: now() - HOUR,
            completed_at: None,
            running_since: None,
            waiting: false,
            provider: Default::default(),
            lifecycle: Lifecycle::default(),
        }
    }

    fn act(s: &ThreadSummary) -> Activity {
        activity_of(s)
    }

    #[test]
    fn settles_by_itself_after_three_quiet_days_unless_pinned_working_or_waiting() {
        let now = now();
        let quiet = ThreadSummary { last_activity_at: now - AUTO_SETTLE_AFTER - 1, ..chat("quiet") };
        assert!(!is_settled(&chat("recent").lifecycle, act(&chat("recent")), now));
        assert!(is_settled(&quiet.lifecycle, act(&quiet), now));
        let pinned = Lifecycle { pinned_at: Some(now - DAY), ..Default::default() };
        assert!(!is_settled(&pinned, act(&quiet), now));
        assert!(!is_settled(&quiet.lifecycle, Activity { status: ThreadStatus::Running, ..act(&quiet) }, now));
        assert!(!is_settled(&quiet.lifecycle, Activity { waiting: true, ..act(&quiet) }, now));
        assert!(!is_settled(&Lifecycle { settled: Some(Settled::Active), ..Default::default() }, act(&quiet), now));
        assert!(is_settled(&Lifecycle { settled: Some(Settled::Settled), settled_at: Some(now), ..Default::default() }, act(&chat("p")), now));
    }

    #[test]
    fn settles_and_unsettles_by_hand_keeping_the_pin() {
        let now = now();
        let pinned = Lifecycle { pinned_at: Some(now - DAY), ..Default::default() };
        let settled = organize(&pinned, act(&chat("a")), OrganizeAction::Settle, now);
        assert_eq!(settled, Lifecycle { pinned_at: Some(now - DAY), settled: Some(Settled::Settled), settled_at: Some(now), unsettled_at: None });
        let back = organize(&settled, act(&chat("a")), OrganizeAction::Unsettle, now + 1);
        assert_eq!(back, Lifecycle { pinned_at: Some(now - DAY), settled: Some(Settled::Active), settled_at: None, unsettled_at: Some(now + 1) });
        assert_eq!(section_of(&ThreadSummary { lifecycle: back, ..chat("a") }, now + 1), Section::Pinned);
    }

    #[test]
    fn pinning_is_a_promotion() {
        let now = now();
        let old = ThreadSummary { last_activity_at: now - 5 * DAY, ..chat("old") };
        assert_eq!(organize(&old.lifecycle, act(&old), OrganizeAction::Pin, now), Lifecycle { pinned_at: Some(now), settled: Some(Settled::Active), settled_at: None, unsettled_at: Some(now) });
        assert_eq!(organize(&Lifecycle::default(), act(&chat("fresh")), OrganizeAction::Pin, now), Lifecycle { pinned_at: Some(now), ..Default::default() });
        assert_eq!(organize(&Lifecycle { pinned_at: Some(1), ..Default::default() }, act(&chat("p")), OrganizeAction::Unpin, now), Lifecycle::default());
    }

    #[test]
    fn wakes_on_real_activity() {
        let now = now();
        let s = Lifecycle { settled: Some(Settled::Settled), settled_at: Some(now - DAY), pinned_at: Some(5), unsettled_at: None };
        assert_eq!(wake(&s, act(&chat("s")), now), Lifecycle { pinned_at: Some(5), unsettled_at: Some(now), ..Default::default() });
        let a = Lifecycle { settled: Some(Settled::Active), unsettled_at: Some(now - DAY), ..Default::default() };
        assert_eq!(wake(&a, act(&chat("a")), now), Lifecycle { unsettled_at: Some(now - DAY), ..Default::default() });
        let old = ThreadSummary { last_activity_at: now - 5 * DAY, ..chat("old") };
        assert_eq!(wake(&old.lifecycle, act(&old), now), Lifecycle { unsettled_at: Some(now), ..Default::default() });
    }

    #[test]
    fn groups_in_t3_orders_and_searches() {
        let now = now();
        let mk = |id: &str, f: &dyn Fn(&mut ThreadSummary)| {
            let mut c = chat(id);
            f(&mut c);
            c
        };
        let threads = vec![
            mk("older", &|c| c.created_at = now - 2 * DAY),
            mk("newer", &|c| c.created_at = now - HOUR),
            mk("woken", &|c| {
                c.created_at = now - 9 * DAY;
                c.lifecycle.unsettled_at = Some(now - 60_000);
                c.lifecycle.settled = Some(Settled::Active);
            }),
            mk("pin-1", &|c| c.lifecycle.pinned_at = Some(now - DAY)),
            mk("pin-2", &|c| c.lifecycle.pinned_at = Some(now - HOUR)),
            mk("quiet", &|c| c.last_activity_at = now - 5 * DAY),
            mk("parked", &|c| {
                c.lifecycle.settled = Some(Settled::Settled);
                c.lifecycle.settled_at = Some(now - 60_000);
                c.preview = "about gardens".into();
            }),
        ];
        let groups = group_threads(&threads, now, "");
        let ids = |list: &[ThreadSummary]| list.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&groups.pinned), ["pin-2", "pin-1"]);
        assert_eq!(ids(&groups.active), ["woken", "newer", "older"]);
        assert_eq!(ids(&groups.settled), ["parked", "quiet"]);
        let found = group_threads(&threads, now, "GARDEN");
        assert!(found.pinned.is_empty() && found.active.is_empty());
        assert_eq!(ids(&found.settled), ["parked"]);
    }

    #[test]
    fn shows_compact_times_and_plain_previews() {
        let now = now();
        let times: Vec<String> = [30_000, 5 * 60_000, 3 * HOUR, 2 * DAY, 15 * DAY].iter().map(|ago| short_time(now - ago, now)).collect();
        assert_eq!(times, ["now", "5m", "3h", "2d", "2w"]);
        assert!(short_time(now - 120 * DAY, now).starts_with("Jun"));
        assert_eq!(preview_text("The **Wenqu Star** is `literature`, see [[Notes/Stars|stars]] and [docs](https://x.y)."), "The Wenqu Star is literature, see stars and docs.");
        assert_eq!(preview_text("## Plan\n- *first* step\n> quoted"), "Plan first step quoted");
    }
}
