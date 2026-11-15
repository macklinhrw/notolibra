//! How chats are organized (`src/shared/chat-threads.ts`, after T3 Code's
//! thread lifecycle, upstream ff1db03, MIT): pinned chats above the active
//! inbox, quiet chats settling after three days, and plain-text previews.

use crate::types::{Lifecycle, Millis, Settled, ThreadStatus, ThreadSummary};
use regex::Regex;
use std::sync::LazyLock;

pub const AUTO_SETTLE_AFTER: Millis = 3 * 24 * 60 * 60_000;
const DAY: Millis = 24 * 60 * 60_000;

/// Settings → Chat, "Settle idle chats after" (T3's
/// `sidebarAutoSettleAfterDays`): days, 0 for never. The app sets it from
/// the vault's settings; every rule here reads it.
static SETTLE_AFTER_DAYS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(3);

pub fn set_settle_after_days(days: u32) {
    SETTLE_AFTER_DAYS.store(days, std::sync::atomic::Ordering::Relaxed);
}

/// How long a quiet chat waits before it settles, `None` for never.
pub fn settle_after() -> Option<Millis> {
    match SETTLE_AFTER_DAYS.load(std::sync::atomic::Ordering::Relaxed) {
        0 => None,
        days => Some(days as Millis * DAY),
    }
}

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
    /// This chat stops (or starts again) settling by itself.
    AutoSettleOff,
    AutoSettleOn,
    /// Hidden until then, back among the active chats after (T3's Snooze).
    Snooze(Millis),
}

/// What lifecycle rules read about a chat.
#[derive(Clone, Copy, Debug)]
pub struct Activity {
    pub status: ThreadStatus,
    pub last_activity_at: Millis,
    pub waiting: bool,
}

pub fn is_settled(lifecycle: &Lifecycle, activity: Activity, now: Millis) -> bool {
    is_settled_after(lifecycle, activity, now, settle_after())
}

/// [`is_settled`] with the wait given (`None`: quiet chats never settle by themselves).
pub fn is_settled_after(lifecycle: &Lifecycle, activity: Activity, now: Millis, after: Option<Millis>) -> bool {
    // Snoozed: hidden until its time, unless it needs you (T3).
    if lifecycle.snoozed_until.is_some_and(|until| now < until) && !activity.waiting {
        return true;
    }
    if let Some(settled) = lifecycle.settled {
        return settled == Settled::Settled;
    }
    if lifecycle.pinned_at.is_some() || activity.status.busy() || activity.waiting || lifecycle.auto_settle == Some(false) {
        return false;
    }
    after.is_some_and(|after| activity.last_activity_at < now - after)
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
    if summary.lifecycle.snoozed_until.is_some()
        && let Some(at) = summary.lifecycle.settled_at
    {
        return at;
    }
    match (summary.lifecycle.settled, summary.lifecycle.settled_at) {
        (Some(Settled::Settled), Some(at)) if at != 0 => at,
        _ => summary.last_activity_at,
    }
}

fn unsettle(from: &Lifecycle, now: Millis) -> Lifecycle {
    Lifecycle {
        pinned_at: from.pinned_at,
        settled: Some(Settled::Active),
        settled_at: None,
        unsettled_at: Some(now),
        auto_settle: from.auto_settle,
        snoozed_until: None,
    }
}

/// The snooze menu's choices at `now` (T3's default snooze options): in an
/// hour, in three hours, this evening at 18:00 (before 17:00), tomorrow at
/// 9:00 and next Monday at 9:00, local time, soonest first.
pub fn snooze_presets(now: Millis) -> Vec<(String, Millis)> {
    use chrono::{Datelike, Duration, Local, NaiveTime, TimeZone};
    let local = Local.timestamp_millis_opt(now).single().unwrap_or_else(Local::now);
    let at = |days: i64, hour: u32| -> Option<Millis> {
        let date = local.date_naive() + Duration::days(days);
        Local.from_local_datetime(&date.and_time(NaiveTime::from_hms_opt(hour, 0, 0)?)).earliest().map(|t| t.timestamp_millis())
    };
    let mut presets = vec![("In 1 hour".to_owned(), now + 3_600_000), ("In 3 hours".to_owned(), now + 3 * 3_600_000)];
    if let Some(evening) = at(0, 18).filter(|t| *t - now > 3_600_000) {
        presets.push(("This evening, 18:00".to_owned(), evening));
    }
    if let Some(tomorrow) = at(1, 9) {
        presets.push(("Tomorrow, 9:00".to_owned(), tomorrow));
    }
    let to_monday = (7 - local.weekday().num_days_from_monday() as i64) % 7;
    if let Some(monday) = at(if to_monday == 0 { 7 } else { to_monday }, 9) {
        presets.push(("Next Monday, 9:00".to_owned(), monday));
    }
    presets.sort_by_key(|(_, t)| *t);
    presets.dedup_by_key(|(_, t)| *t);
    presets
}

/// Snooze → Custom…: a duration (`90m`, `3h`, `2d`; a day is 24 hours) or a
/// local date and time (`2026-11-06 14:30`, `tomorrow 9:00`, or a time today);
/// `None` when it can't be read or isn't in the future.
pub fn parse_snooze(text: &str, now: Millis) -> Option<Millis> {
    use chrono::{Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
    let text = text.trim().to_lowercase();
    let unit = |s: &str| -> Option<Millis> {
        let (n, u) = s.split_at(s.find(|c: char| !c.is_ascii_digit() && c != '.')?);
        let n: f64 = n.parse().ok()?;
        let ms = match u.trim() {
            "m" | "min" | "mins" | "minute" | "minutes" => 60_000.,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000.,
            "d" | "day" | "days" => 86_400_000.,
            _ => return None,
        };
        Some((n * ms) as Millis)
    };
    if let Some(ms) = unit(&text.replace(' ', "")) {
        return (ms > 0).then_some(now + ms);
    }
    let local = Local.timestamp_millis_opt(now).single()?;
    let time = |s: &str| NaiveTime::parse_from_str(s.trim(), "%H:%M").ok();
    let when = if let Some(rest) = text.strip_prefix("tomorrow") {
        (local.date_naive() + Duration::days(1)).and_time(time(rest).or_else(|| NaiveTime::from_hms_opt(9, 0, 0))?)
    } else if let Ok(at) = NaiveDateTime::parse_from_str(&text, "%Y-%m-%d %H:%M") {
        at
    } else if let Ok(day) = NaiveDate::parse_from_str(&text, "%Y-%m-%d") {
        day.and_time(NaiveTime::from_hms_opt(9, 0, 0)?)
    } else {
        local.date_naive().and_time(time(&text)?)
    };
    let at = Local.from_local_datetime(&when).earliest()?.timestamp_millis();
    (at > now).then_some(at)
}

/// `organize`: the lifecycle after an action from the list.
pub fn organize(lifecycle: &Lifecycle, activity: Activity, action: OrganizeAction, now: Millis) -> Lifecycle {
    match action {
        OrganizeAction::Pin => {
            let pinned = Lifecycle { pinned_at: Some(now), ..lifecycle.clone() };
            if is_settled(lifecycle, activity, now) { unsettle(&pinned, now) } else { pinned }
        }
        OrganizeAction::Unpin => Lifecycle { pinned_at: None, ..lifecycle.clone() },
        OrganizeAction::Settle => {
            Lifecycle { settled: Some(Settled::Settled), settled_at: Some(now), unsettled_at: None, ..lifecycle.clone() }
        }
        OrganizeAction::Unsettle => unsettle(lifecycle, now),
        OrganizeAction::AutoSettleOff => Lifecycle { auto_settle: Some(false), ..lifecycle.clone() },
        OrganizeAction::AutoSettleOn => Lifecycle { auto_settle: None, ..lifecycle.clone() },
        // Back as active when it wakes, at the top (its re-entry time).
        OrganizeAction::Snooze(until) => Lifecycle {
            settled: Some(Settled::Active),
            settled_at: Some(now),
            unsettled_at: Some(until),
            snoozed_until: Some(until),
            ..lifecycle.clone()
        },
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
        auto_settle: lifecycle.auto_settle,
        // A message sent wakes it early (T3).
        snoozed_until: None,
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

/// The order you dragged chats into, within Pinned and the active chats
/// (after T3 Code's sidebar, which keeps an order key per thread). Chats
/// not in it keep their place above the arranged ones, so a newly pinned or
/// new chat still comes first.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ListOrder {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active: Vec<String>,
}

fn arrange(list: &mut Vec<ThreadSummary>, order: &[String]) {
    if order.is_empty() {
        return;
    }
    let rank = |id: &str| order.iter().position(|o| o == id);
    // A stable sort: unarranged chats first, in their own order; then the arranged ones.
    list.sort_by_key(|t| rank(&t.id).map_or(0, |r| r + 1));
}

/// `group_threads` with the order you dragged chats into.
pub fn group_threads_ordered(threads: &[ThreadSummary], now: Millis, query: &str, order: &ListOrder) -> Groups {
    let mut groups = group_threads(threads, now, query);
    arrange(&mut groups.pinned, &order.pinned);
    arrange(&mut groups.active, &order.active);
    groups
}

/// Where a dragged chat can land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropVerb {
    Pin,
    Unpin,
    Settle,
    Unsettle,
}

impl DropVerb {
    pub fn label(self) -> &'static str {
        match self {
            DropVerb::Pin => "Pin",
            DropVerb::Unpin => "Unpin",
            DropVerb::Settle => "Settle",
            DropVerb::Unsettle => "Un-settle",
        }
    }
}

/// What dropping a chat from section `from` into `to` does to it (T3's
/// `resolveSidebarDropVerb`); `None` within a section.
pub fn drop_verb(from: Section, to: Section) -> Option<DropVerb> {
    match (from, to) {
        (a, b) if a == b => None,
        (_, Section::Pinned) => Some(DropVerb::Pin),
        (_, Section::Settled) => Some(DropVerb::Settle),
        (Section::Pinned, Section::Active) => Some(DropVerb::Unpin),
        (Section::Settled, Section::Active) => Some(DropVerb::Unsettle),
        _ => None,
    }
}

/// The organize actions a drop takes: Un-settle before Pin from the shelf,
/// Unpin before Settle so a settled chat doesn't come back pinned.
pub fn drop_actions(from: Section, to: Section, pinned: bool) -> Vec<OrganizeAction> {
    match (from, to) {
        (a, b) if a == b => Vec::new(),
        (Section::Settled, Section::Pinned) => vec![OrganizeAction::Pin],
        (_, Section::Pinned) => vec![OrganizeAction::Pin],
        (_, Section::Settled) if pinned => vec![OrganizeAction::Unpin, OrganizeAction::Settle],
        (_, Section::Settled) => vec![OrganizeAction::Settle],
        (Section::Pinned, Section::Active) => vec![OrganizeAction::Unpin],
        (Section::Settled, Section::Active) if pinned => vec![OrganizeAction::Unsettle, OrganizeAction::Unpin],
        (Section::Settled, Section::Active) => vec![OrganizeAction::Unsettle],
        _ => Vec::new(),
    }
}

/// The order after `moved` lands at `index` of `section`'s chats as shown
/// (the others in their shown order).
pub fn reordered(shown: &[String], moved: &str, index: usize) -> Vec<String> {
    let mut list: Vec<String> = shown.iter().filter(|id| *id != moved).cloned().collect();
    list.insert(index.min(list.len()), moved.to_owned());
    list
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
    let text = WIKI.replace_all(&text, |c: &regex::Captures| match c.get(2).map(|m| m.as_str()).filter(|l| !l.is_empty()) {
        Some(label) => label.to_owned(),
        None => {
            let target = &c[1];
            target.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(target).to_owned()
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
            parent: None,
            background: 0,
            agents_running: 0,
            forked_from: None,
            provider_thread_id: None,
            usage_limit: None,
            origin: None,
            lifecycle: Lifecycle::default(),
        }
    }

    fn act(s: &ThreadSummary) -> Activity {
        activity_of(s)
    }

    #[test]
    fn dragged_order_keeps_new_chats_first_and_drops_change_sections() {
        let mut threads = vec![chat("a"), chat("b"), chat("c"), chat("d")];
        for (i, t) in threads.iter_mut().enumerate() {
            t.created_at = now() - (i as Millis + 1) * HOUR;
        }
        let natural: Vec<String> = group_threads(&threads, now(), "").active.iter().map(|t| t.id.clone()).collect();
        assert_eq!(natural, ["a", "b", "c", "d"]);
        let order = ListOrder { pinned: Vec::new(), active: reordered(&natural, "d", 0) };
        assert_eq!(order.active, ["d", "a", "b", "c"]);
        let ids = |g: &Groups| g.active.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&group_threads_ordered(&threads, now(), "", &order)), ["d", "a", "b", "c"]);
        // A new chat isn't in the order: it comes first.
        let mut new = chat("e");
        new.created_at = now();
        threads.push(new);
        assert_eq!(ids(&group_threads_ordered(&threads, now(), "", &order)), ["e", "d", "a", "b", "c"]);
        assert_eq!(drop_verb(Section::Active, Section::Pinned), Some(DropVerb::Pin));
        assert_eq!(drop_verb(Section::Pinned, Section::Active), Some(DropVerb::Unpin));
        assert_eq!(drop_verb(Section::Settled, Section::Active), Some(DropVerb::Unsettle));
        assert_eq!(drop_verb(Section::Active, Section::Active), None);
        assert_eq!(drop_actions(Section::Pinned, Section::Settled, true), [OrganizeAction::Unpin, OrganizeAction::Settle]);
        assert_eq!(drop_actions(Section::Settled, Section::Pinned, false), [OrganizeAction::Pin]);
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
        assert!(is_settled(
            &Lifecycle { settled: Some(Settled::Settled), settled_at: Some(now), ..Default::default() },
            act(&chat("p")),
            now
        ));
    }

    #[test]
    fn settles_and_unsettles_by_hand_keeping_the_pin() {
        let now = now();
        let pinned = Lifecycle { pinned_at: Some(now - DAY), ..Default::default() };
        let settled = organize(&pinned, act(&chat("a")), OrganizeAction::Settle, now);
        assert_eq!(
            settled,
            Lifecycle {
                pinned_at: Some(now - DAY),
                settled: Some(Settled::Settled),
                settled_at: Some(now),
                unsettled_at: None,
                auto_settle: None,
                snoozed_until: None
            }
        );
        let back = organize(&settled, act(&chat("a")), OrganizeAction::Unsettle, now + 1);
        assert_eq!(
            back,
            Lifecycle {
                pinned_at: Some(now - DAY),
                settled: Some(Settled::Active),
                settled_at: None,
                unsettled_at: Some(now + 1),
                auto_settle: None,
                snoozed_until: None
            }
        );
        assert_eq!(section_of(&ThreadSummary { lifecycle: back, ..chat("a") }, now + 1), Section::Pinned);
    }

    #[test]
    fn pinning_is_a_promotion() {
        let now = now();
        let old = ThreadSummary { last_activity_at: now - 5 * DAY, ..chat("old") };
        assert_eq!(
            organize(&old.lifecycle, act(&old), OrganizeAction::Pin, now),
            Lifecycle {
                pinned_at: Some(now),
                settled: Some(Settled::Active),
                settled_at: None,
                unsettled_at: Some(now),
                auto_settle: None,
                snoozed_until: None
            }
        );
        assert_eq!(
            organize(&Lifecycle::default(), act(&chat("fresh")), OrganizeAction::Pin, now),
            Lifecycle { pinned_at: Some(now), ..Default::default() }
        );
        assert_eq!(
            organize(&Lifecycle { pinned_at: Some(1), ..Default::default() }, act(&chat("p")), OrganizeAction::Unpin, now),
            Lifecycle::default()
        );
    }

    #[test]
    fn wakes_on_real_activity() {
        let now = now();
        let s = Lifecycle {
            settled: Some(Settled::Settled),
            settled_at: Some(now - DAY),
            pinned_at: Some(5),
            unsettled_at: None,
            auto_settle: None,
            snoozed_until: None,
        };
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
        assert_eq!(
            preview_text("The **Wenqu Star** is `literature`, see [[Notes/Stars|stars]] and [docs](https://x.y)."),
            "The Wenqu Star is literature, see stars and docs."
        );
        assert_eq!(preview_text("## Plan\n- *first* step\n> quoted"), "Plan first step quoted");
    }

    #[test]
    fn settle_rules_the_wait_and_a_chat_that_never_settles() {
        let now = 100 * DAY;
        let quiet = Activity { status: ThreadStatus::Idle, last_activity_at: now - 5 * DAY, waiting: false };
        let plain = Lifecycle::default();
        assert!(is_settled_after(&plain, quiet, now, Some(3 * DAY)));
        assert!(!is_settled_after(&plain, quiet, now, Some(7 * DAY)));
        assert!(!is_settled_after(&plain, quiet, now, None), "Never");
        let off = organize(&plain, quiet, OrganizeAction::AutoSettleOff, now);
        assert_eq!(off.auto_settle, Some(false));
        assert!(!is_settled_after(&off, quiet, now, Some(3 * DAY)));
        // Settling by hand still works, and waking keeps the choice.
        assert!(is_settled_after(&organize(&off, quiet, OrganizeAction::Settle, now), quiet, now, Some(3 * DAY)));
        assert_eq!(wake(&off, quiet, now).auto_settle, Some(false));
        assert_eq!(organize(&off, quiet, OrganizeAction::AutoSettleOn, now).auto_settle, None);
    }

    #[test]
    fn snoozing_hides_until_its_time_and_comes_back_on_top() {
        let now = 100 * DAY;
        let quiet = Activity { status: ThreadStatus::Idle, last_activity_at: now - HOUR, waiting: false };
        let snoozed = organize(&Lifecycle::default(), quiet, OrganizeAction::Snooze(now + 3 * HOUR), now);
        assert!(is_settled_after(&snoozed, quiet, now + HOUR, Some(3 * DAY)), "hidden until then");
        assert!(!is_settled_after(&snoozed, quiet, now + 3 * HOUR, Some(3 * DAY)), "back after");
        assert!(
            !is_settled_after(&snoozed, Activity { waiting: true, ..quiet }, now + HOUR, Some(3 * DAY)),
            "back early when it needs you"
        );
        assert_eq!(snoozed.unsettled_at, Some(now + 3 * HOUR));
        assert_eq!(wake(&snoozed, quiet, now + HOUR).snoozed_until, None, "a message wakes it");
        assert_eq!(organize(&snoozed, quiet, OrganizeAction::Unsettle, now + HOUR).snoozed_until, None, "Wake now");
        let presets = snooze_presets(now);
        assert!(presets.len() >= 4 && presets.windows(2).all(|w| w[0].1 < w[1].1) && presets[0] == ("In 1 hour".to_owned(), now + HOUR));
        assert_eq!(parse_snooze("90m", now), Some(now + 90 * 60_000));
        assert_eq!(parse_snooze("2 d", now), Some(now + 2 * DAY));
        assert!(parse_snooze("tomorrow 9:00", now).is_some_and(|t| t > now && t < now + 2 * DAY));
        assert_eq!(parse_snooze("whenever", now), None);
        assert_eq!(parse_snooze("1970-01-02 10:00", now), None, "the past");
    }
}
