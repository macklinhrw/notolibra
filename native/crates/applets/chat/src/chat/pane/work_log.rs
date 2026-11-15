//! The work log (`Timeline.tsx`'s `WorkGroup`, `ActivityRow`, `Fold`,
//! `Working`, `CompactionRow`, `ChangedFiles`; `chat.css`): rows come from
//! `chat_model::timeline`, so a finished turn's work sits folded behind
//! "Worked for 2m 19s" (a click opens it) and the live turn shows "Working
//! for 12s". A step names the files it read as chips that open them
//! (folders are plain), its command otherwise; a step with output, files or
//! a command opens to show them. A group longer than four steps shows its
//! last four under "N earlier steps".

use super::*;
use ::ui::menu::ContextMenuExt as _;
use chat_model::timeline::{self, ChangedFile, Entry};
use std::collections::HashSet;
// Long outputs are cut for drawing, and searched as drawn.
use crate::chat::find::{Field, clipped};
use std::hash::{Hash, Hasher};

/// What the reader opened in the work log.
#[derive(Default)]
pub(super) struct WorkLog {
    /// Turns whose fold is open.
    pub(super) unfolded: HashSet<String>,
    /// Steps showing their details.
    pub(super) steps: HashSet<String>,
    /// Groups (by first step) showing all their steps.
    pub(super) groups: HashSet<String>,
}

impl WorkLog {
    pub(super) fn clear(&mut self) {
        *self = WorkLog::default();
    }
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn activity_version(activity: &ChatActivity) -> u64 {
    hash((&activity.id, activity.status as u8, &activity.title, activity.updated_at, activity.output.as_ref().map(String::len)))
}

/// The timeline's rows (`timelineEntries`), a reply split into rows of
/// [`super::super::markdown::CHUNK`] lines.
/// `shown`: the text replies being written show so far (`ChatPane::shown`).
pub(super) fn derive_rows(record: &ThreadRecord, work: &WorkLog, shown: &HashMap<String, String>) -> Vec<Row> {
    let mut rows = Vec::new();
    let messages: timeline::FxMap<&str, &ChatMessage> = record.messages.iter().map(|m| (m.id.as_str(), &**m)).collect();
    // Steps are looked up only for the work rows shown (a folded chat has few).
    let activities: std::cell::OnceCell<timeline::FxMap<&str, &ChatActivity>> = std::cell::OnceCell::new();
    let activity = |id: &str| activities.get_or_init(|| record.activities.iter().map(|a| (a.id.as_str(), &**a)).collect()).get(id).copied();
    let entries = super::super::perf::timed("derive-entries", || timeline::timeline_entries(record, &work.unfolded));
    for entry in entries {
        match entry {
            Entry::Message(id) => {
                let Some(message) = messages.get(id.as_str()) else { continue };
                match message.role {
                    Role::User => rows.push(Row::User(id)),
                    Role::Assistant if !shown.get(id.as_str()).unwrap_or(&message.text).trim().is_empty() => {
                        for chunk in 0..super::super::markdown::chunks(shown.get(id.as_str()).unwrap_or(&message.text)) {
                            rows.push(Row::Assistant(id.clone(), chunk));
                        }
                    }
                    Role::Assistant => {}
                }
            }
            Entry::Work(ids) => {
                let version = hash(ids.iter().filter_map(|id| activity(id)).map(|a| activity_version(a)).collect::<Vec<_>>());
                rows.push(Row::Work(ids, version));
            }
            Entry::Fold { turn, label, expanded } => rows.push(Row::Fold { turn, label, expanded }),
            Entry::Working => rows.push(Row::Working),
            Entry::Compaction(id) => {
                let version = activity(&id).map(|a| activity_version(a)).unwrap_or(0);
                rows.push(Row::Compaction(id, version));
            }
            Entry::Changes { turn, files } => {
                rows.push(Row::Changes(turn, hash(files.iter().map(|f| (&f.path, f.added, f.removed)).collect::<Vec<_>>())))
            }
            Entry::Visual { step, visual } => rows.push(Row::Visual { step, visual }),
            Entry::Proposal { step, proposal } => rows.push(Row::Proposal { step, proposal }),
            Entry::Divider(id) => {
                let version = activity(&id).map(|a| hash((activity_version(a), &a.detail))).unwrap_or(0);
                rows.push(Row::Divider(id, version));
            }
        }
    }
    // A live "Thinking" row while the agent works with nothing else to
    // show: no step running, no reply text yet (T3's `ThinkingTimelineRow`).
    let busy = record.meta.status.busy() && record.meta.status != ThreadStatus::Starting;
    let compacting = record.running_turn().is_some_and(ChatTurn::is_compaction);
    // At the turn's start, or after its steps finished, before more text.
    let idle_end = match rows.last() {
        Some(Row::Working) => true,
        Some(Row::Work(ids, _)) => !ids.iter().any(|id| activity(id).is_some_and(|a| a.status == ActivityStatus::Running)),
        _ => false,
    };
    if busy && !compacting && idle_end {
        rows.push(Row::Thinking);
    }
    rows
}

/// Lucide icons per kind of step (T3 Code's `workEntryIconName` at
/// 67eebaca2): reads an eye, edits a pen, commands a terminal, web
/// searches a globe, code searches a magnifier, tools a hammer.
fn kind_icon(activity: &ChatActivity) -> &'static str {
    match activity.kind {
        ActivityKind::Plan => return "list-todo",
        ActivityKind::Error => return "circle-alert",
        ActivityKind::Notice => return "triangle-alert",
        // A generated picture (Codex's `imageGeneration`).
        ActivityKind::Tool if activity.title.starts_with("Generat") || activity.title.starts_with("Couldn’t generate") => return "image",
        ActivityKind::Compaction => return "minimize-2",
        _ => {}
    }
    class_icon(timeline::step_class(activity))
}

fn class_icon(class: timeline::StepClass) -> &'static str {
    use timeline::StepClass;
    match class {
        StepClass::Read => "eye",
        StepClass::Edit => "square-pen",
        StepClass::Command => "terminal",
        StepClass::WebSearch => "globe",
        StepClass::CodeSearch => "search",
        StepClass::Tool => "hammer",
        StepClass::Reasoning => "brain",
        StepClass::Other => "wrench",
    }
}

/// A work row's line (T3's `WorkLogLine`): 14 px at 22, a 24 px icon slot.
const LINE: f32 = 22.;

/// A step that warns or failed on its own (a notice, an error): never
/// folded into a group's summary.
fn alert(activity: &ChatActivity) -> bool {
    activity.kind == ActivityKind::Error || (activity.kind == ActivityKind::Notice && activity.status != ActivityStatus::Running)
}

/// A work row's 24 px icon slot, the icon centred in it.
fn icon_slot(icon: impl IntoElement) -> Div {
    div().w(px(24.)).h(px(LINE)).flex_none().flex().items_center().justify_center().child(icon)
}

/// Site icons by host: found (an open page's, else the one history keeps),
/// or not yet, with when history was last asked.
#[derive(Clone)]
enum SiteIcon {
    Found(std::sync::Arc<Image>),
    Missing(std::time::Instant),
}

thread_local! {
    static SITE_ICONS: std::cell::RefCell<std::collections::HashMap<String, SiteIcon>> = Default::default();
}

/// The icon of the site `url` is on, for a web tool's row: an open page's
/// icon at once, else history's, looked up off the UI thread (at most every
/// 30 s per site) and drawn when it arrives.
fn site_icon(url: &str, cx: &mut Context<ChatPane>) -> Option<std::sync::Arc<Image>> {
    let host = browser_data::url::host(url);
    if host.is_empty() {
        return None;
    }
    let known = SITE_ICONS.with(|icons| icons.borrow().get(&host).cloned());
    if let Some(SiteIcon::Found(icon)) = known {
        return Some(icon);
    }
    if let Some(icon) = crate::web_views::live_site_icon(&host) {
        SITE_ICONS.with(|icons| icons.borrow_mut().insert(host, SiteIcon::Found(icon.clone())));
        return Some(icon);
    }
    if matches!(known, Some(SiteIcon::Missing(at)) if at.elapsed() < std::time::Duration::from_secs(30)) {
        return None;
    }
    SITE_ICONS.with(|icons| icons.borrow_mut().insert(host.clone(), SiteIcon::Missing(std::time::Instant::now())));
    let store = browser_data::shared::store();
    let url = url.to_owned();
    let found = cx.background_spawn(async move {
        store.place(&url).ok().flatten().and_then(|place| place.icon).and_then(|id| store.icon(id).ok().flatten())
    });
    cx.spawn(async move |pane, cx| {
        let Some(png) = found.await else { return };
        let icon = std::sync::Arc::new(Image::from_bytes(ImageFormat::Png, png));
        SITE_ICONS.with(|icons| icons.borrow_mut().insert(host, SiteIcon::Found(icon)));
        let _ = pane.update(cx, |_, cx| cx.notify());
    })
    .detach();
    None
}

/// `fileIcon`: folders, books, other files.
fn file_icon(path: &str) -> &'static str {
    if timeline::is_folder(path) {
        "folder"
    } else if path.to_ascii_lowercase().ends_with(".epub") {
        "book-open"
    } else {
        "file-text"
    }
}

impl ChatPane {
    fn vault_key(&self) -> String {
        self.vault.to_string_lossy().trim_end_matches('/').to_owned()
    }

    /// A fold opened or closed. Following the tail pauses, so opening a
    /// fold above the end doesn't pull the reader down.
    pub fn toggle_fold(&mut self, turn: &str, cx: &mut Context<Self>) {
        if !self.work.unfolded.remove(turn) {
            self.work.unfolded.insert(turn.to_owned());
        }
        self.list.set_follow_mode(FollowMode::Normal);
        self.rebuild(cx);
        cx.notify();
    }

    fn toggle_in(&mut self, row: usize, set: fn(&mut WorkLog) -> &mut HashSet<String>, key: &str, cx: &mut Context<Self>) {
        let set = set(&mut self.work);
        if !set.remove(key) {
            set.insert(key.to_owned());
        }
        self.list.set_follow_mode(FollowMode::Normal);
        self.list.remeasure_items(row..row + 1);
        cx.notify();
    }

    /// The right-click menu of a file a step or a changed-files card names:
    /// a link's actions (`file_actions::link_rows`). `shown` is
    /// vault-relative, or absolute outside the vault.
    fn file_menu(
        &self,
        shown: &str,
        cx: &mut Context<Self>,
    ) -> impl Fn(::ui::menu::PopupMenu, &mut Window, &mut Context<::ui::menu::PopupMenu>) -> ::ui::menu::PopupMenu + 'static {
        let (pane, path) = (cx.entity().downgrade(), shown.to_owned());
        move |menu, _, _| {
            let (pane, target) = (pane.clone(), path.clone());
            crate::file_actions::link_rows(menu, &path, move |action, _, cx| {
                let _ = pane.update(cx, |_, cx| cx.emit(ChatEvent::LinkAction { target: target.clone(), action }));
            })
        }
    }

    /// Opens a file a step or a changed-files card names, beside the chat,
    /// as Files and a note's link open it (`PaneWorkspace::open_note_at`).
    fn open_path(&self, path: &str, cx: &mut Context<Self>) {
        let relative = timeline::relative_path(&self.vault_key(), path);
        if !relative.starts_with('/') {
            cx.emit(ChatEvent::OpenNote(relative));
        }
    }

    /// The rows, named (for the checks): `user`, `assistant` (a reply's
    /// first row), `work:<steps>`, `fold:<label>`, `working`, `compaction`
    /// and `changes`.
    pub fn row_kinds(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter_map(|row| match row {
                Row::User(_) => Some("user".to_owned()),
                Row::Assistant(_, 0) => Some("assistant".to_owned()),
                Row::Assistant(..) => None,
                Row::Work(ids, _) => Some(format!("work:{}", ids.len())),
                Row::Working => Some("working".to_owned()),
                // Live motion, not content (the checks' row lists stay as they were).
                Row::Thinking => None,
                Row::Fold { label, expanded, .. } => Some(format!("fold:{label}{}", if *expanded { " (open)" } else { "" })),
                Row::Compaction(..) => Some("compaction".to_owned()),
                Row::Changes(..) => Some("changes".to_owned()),
                Row::Visual { visual, .. } => Some(format!("visual:{visual}")),
                Row::Proposal { proposal, .. } => Some(format!("proposal:{proposal}")),
                Row::Divider(..) => Some("divider".to_owned()),
                // The foot is the chat's state, not its content (`foot_shown`).
                Row::Foot(_) => None,
            })
            .collect()
    }

    /// Whether the timeline ends with its foot (background work, the queue), for the checks.
    pub fn foot_shown(&self) -> bool {
        matches!(self.rows.last(), Some(Row::Foot(_)))
    }

    /// The label of the live turn's header, as drawn (for the checks).
    pub fn working_label(&self, cx: &App) -> Option<String> {
        let record = self.record(cx)?;
        if !record.meta.status.busy() {
            return None;
        }
        let compacting = record.running_turn().is_some_and(ChatTurn::is_compaction);
        let since = record
            .running_turn()
            .map(|t| t.started_at)
            .or_else(|| record.messages.iter().rev().find(|m| m.role == Role::User).map(|m| m.created_at))?;
        Some(format!(
            "{} for {}",
            if compacting { "Compacting" } else { "Working" },
            timeline::format_duration(((now_ms() - since) / 1000 * 1000).max(1000))
        ))
    }

    /// Opens every turn's fold (for the checks' pictures).
    pub fn unfold_all_for_test(&mut self, cx: &mut Context<Self>) {
        let turns: Vec<String> = self
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Fold { turn, expanded: false, .. } => Some(turn.clone()),
                _ => None,
            })
            .collect();
        self.work.unfolded.extend(turns);
        self.rebuild(cx);
        cx.notify();
    }

    /// Shows every step's details, and every group's steps, as clicking each would (for the checks).
    pub fn expand_steps_for_test(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.record(cx).map(|r| r.activities.iter().map(|a| a.id.clone()).collect()).unwrap_or_default();
        // Groups folded to their summary open too (keyed by their first step).
        self.work.groups.extend(ids.iter().cloned());
        self.work.steps.extend(ids);
        self.list.remeasure_items(0..self.rows.len());
        cx.notify();
    }

    /// The first open turn fold's turn, and the steps of the turn (for the checks).
    pub fn turn_of_fold(&self, index: usize) -> Option<String> {
        self.rows
            .iter()
            .filter_map(|row| match row {
                Row::Fold { turn, .. } => Some(turn.clone()),
                _ => None,
            })
            .nth(index)
    }

    /// `.chat-turn-header` with `.chat-fold`.
    pub(super) fn render_fold(&self, turn: &str, label: &str, expanded: bool, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let id = turn.to_owned();
        // When the turn ended, at the right while the row is hovered (T3's fold timestamp).
        let base = turn.split(":steer:").next().unwrap_or(turn);
        let ended = self.record(cx).and_then(|r| r.turns.iter().find(|t| t.id == base).and_then(|t| t.completed_at));
        let group = SharedString::from(format!("chat-fold-row-{turn}"));
        turn_header(pal)
            .group(group.clone())
            .child(
                div()
                    .id(SharedString::from(format!("chat-fold-{turn}")))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(4.))
                    .py(px(1.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.text_color(pal.document_foreground))
                    .child(label.to_owned())
                    .child(
                        ::ui::Icon::new(if expanded { "chevron-down" } else { "chevron-right" })
                            .size(::ui::IconSize::Sm)
                            .color(pal.document_muted),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_fold(&id, cx))),
            )
            .when_some(ended, |d, at| {
                d.child(::ui::Reveal::reveal_on_hover(
                    div()
                        .ml_auto()
                        .pr(px(4.))
                        .text_style(::ui::Type::Small)
                        .tabular_nums()
                        .text_color(pal.document_muted)
                        .child(super::select::clock(at, super::select::hours24(cx))),
                    group.clone(),
                ))
            })
            .into_any_element()
    }

    /// The live turn's header (`Working`).
    pub(super) fn render_working(&self, pal: ::ui::Colors, cx: &App) -> AnyElement {
        let record = self.record(cx);
        let agent = record.map(|r| r.provider().name()).unwrap_or("Codex");
        let starting = record.is_some_and(|r| r.meta.status == ThreadStatus::Starting);
        let compacting = record.is_some_and(|r| {
            r.running_turn().is_some_and(ChatTurn::is_compaction)
                || r.activities.iter().any(|a| a.kind == ActivityKind::Compaction && a.status == ActivityStatus::Running)
        });
        let since = record
            .and_then(|r| {
                r.running_turn()
                    .map(|t| t.started_at)
                    .or_else(|| r.messages.iter().rev().find(|m| m.role == Role::User).map(|m| m.created_at))
            })
            .unwrap_or_else(now_ms);
        let header = turn_header(pal).pl(px(4.)).gap(px(6.));
        if starting {
            header.child(format!("Starting {agent}…")).into_any_element()
        } else if compacting {
            // "Compacting for 12s", timed from the compaction's own start (T3 3ef161007), with T3's sweep.
            let elapsed = ((now_ms() - since) / 1000 * 1000).max(1000);
            header
                .child(::ui::Icon::new("minimize-2").size(::ui::IconSize::Xs).color(pal.document_muted))
                .child(
                    ::ui::Shimmer::new("chat-compacting", format!("Compacting for {}", timeline::format_duration(elapsed)))
                        .color(pal.document_muted)
                        .highlight(pal.document_foreground),
                )
                .into_any_element()
        } else {
            let elapsed = ((now_ms() - since) / 1000 * 1000).max(1000);
            header.child(div().tabular_nums().child(format!("Working for {}", timeline::format_duration(elapsed)))).into_any_element()
        }
    }

    /// The live "Thinking" row at the timeline's end (T3's
    /// `ThinkingTimelineRow`): a brain and the word with a light sweeping it.
    pub(super) fn render_thinking(&self, pal: ::ui::Colors) -> AnyElement {
        div()
            .id("chat-thinking")
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(2.))
            .min_h(px(24.))
            .text_size(px(14.))
            .line_height(px(LINE))
            .font_family(::ui::FONT)
            .child(icon_slot(::ui::Icon::new("brain").size(::ui::IconSize::Md).color(pal.document_muted)))
            .child(::ui::Shimmer::new("chat-thinking-label", "Thinking").color(pal.document_secondary).highlight(pal.document_foreground))
            .into_any_element()
    }

    /// A finished group of steps folds into one summary row (T3's tool
    /// groups at 67eebaca2): two steps or more, none running.
    pub(super) fn group_summarized(&self, ids: &[String], cx: &App) -> bool {
        let Some(record) = self.record(cx) else { return false };
        let steps: Vec<&ChatActivity> = ids.iter().filter_map(|id| record.activities.iter().find(|a| &a.id == id).map(|a| &**a)).collect();
        // Notices and errors stay in sight: they don't count towards a summary.
        steps.iter().filter(|a| !alert(a)).count() >= 2 && !steps.iter().any(|a| a.status == ActivityStatus::Running)
    }

    /// `WorkGroup`: a finished group as its summary ("Read 5 files and ran
    /// 2 commands"), every step once opened; a live group's last four
    /// steps, or all once asked.
    pub(super) fn render_work(&self, row: usize, ids: &[String], pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(record) = self.record(cx) else { return div().into_any_element() };
        let activities: Vec<ChatActivity> =
            ids.iter().filter_map(|id| record.activities.iter().find(|a| &a.id == id)).map(|a| (**a).clone()).collect();
        let key = ids.first().cloned().unwrap_or_default();
        let all = self.work.groups.contains(&key);
        let mut list = div().flex().flex_col();
        if self.group_summarized(ids, cx) {
            let refs: Vec<&ChatActivity> = activities.iter().filter(|a| !alert(a)).collect();
            let (summary, class, failed) = timeline::summarize_steps(&refs);
            let icon = ::ui::Icon::new(class_icon(class)).size(::ui::IconSize::Md).color(if failed {
                pal.danger.opacity(0.4)
            } else {
                pal.document_muted
            });
            list = list.child(
                work_line(SharedString::from(format!("chat-work-group-{key}")), pal)
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.hover.opacity(0.5)))
                    .child(icon_slot(icon))
                    .child(div().min_w_0().truncate().child(summary))
                    .child(div().ml_auto().flex_none().child(chevron(true, all, pal)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_in(row, |w| &mut w.groups, &key, cx))),
            );
            if all {
                for activity in &activities {
                    list = list.child(self.activity_row(row, activity, pal, cx));
                }
            } else {
                // A group's notices and errors show below its summary (T3 keeps them out of it).
                for activity in activities.iter().filter(|a| alert(a)) {
                    list = list.child(self.activity_row(row, activity, pal, cx));
                }
            }
            return list.into_any_element();
        }
        let hidden = if all { 0 } else { activities.len().saturating_sub(4) };
        if hidden > 0 {
            list = list.child(
                work_line(SharedString::from(format!("chat-work-more-{key}")), pal)
                    .text_color(pal.document_muted)
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.hover.opacity(0.5)))
                    .child(icon_slot(::ui::Icon::new("chevron-right").size(::ui::IconSize::Sm).color(pal.document_muted)))
                    .child(format!("{hidden} earlier {}", if hidden == 1 { "step" } else { "steps" }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_in(row, |w| &mut w.groups, &key, cx))),
            );
        }
        for activity in &activities[hidden..] {
            list = list.child(self.activity_row(row, activity, pal, cx));
        }
        list.into_any_element()
    }

    /// `ActivityRow`.
    fn activity_row(&self, row: usize, activity: &ChatActivity, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        // A call that launched agents shows them (T3's subagent rows).
        if let Some(agents) = self.subagent_rows(&activity.id, pal, cx) {
            return agents;
        }
        let vault = self.vault_key();
        let paths: Vec<String> =
            if activity.kind == ActivityKind::FileChange { Vec::new() } else { activity.paths.clone().unwrap_or_default() };
        let inline = if !paths.is_empty() {
            None
        } else {
            match activity.kind {
                // One line in the row: a long script shows whole when the step opens.
                ActivityKind::Command => activity.detail.as_deref().map(|c| timeline::one_line(&timeline::display_command(c))),
                ActivityKind::WebSearch => activity.detail.as_deref().map(timeline::one_line),
                _ => None,
            }
        };
        let expandable = activity.output.is_some()
            || activity.files.as_ref().is_some_and(|f| !f.is_empty())
            || (activity.kind == ActivityKind::Command && activity.detail.is_some())
            || (matches!(activity.kind, ActivityKind::Reasoning | ActivityKind::Plan) && activity.detail.is_some());
        let expanded = self.work.steps.contains(&activity.id);
        let failed = matches!(activity.status, ActivityStatus::Failed) || activity.kind == ActivityKind::Error;
        let declined = activity.status == ActivityStatus::Declined;
        let running = activity.status == ActivityStatus::Running;
        let error = activity.kind == ActivityKind::Error;
        let reasoning = activity.kind == ActivityKind::Reasoning;
        // A notice (a warning, a retry, a hook's stop, a server that failed)
        // and an error read as T3's: the icon and a medium label in the
        // warning or danger colour, wrapped rather than cut (a retry still
        // running sweeps like any live step).
        let notice = activity.kind == ActivityKind::Notice && !running;
        let alert = error || notice;
        // A thought shows its first line (T3); "Thinking" while it runs.
        // Find marks the title as indexed, so it shows the title meanwhile.
        let title =
            match activity.detail.as_deref().filter(|_| reasoning && !running && !self.find_active()).and_then(timeline::thought_line) {
                Some(line) => line,
                None => crate::chat::find::step_title(activity),
            };
        // T3's work row (`WorkLogRow`, 67eebaca2): 24 px, 14 px text, a
        // 24 px icon slot, 6 px gaps; a failed step's icon and a trailing
        // ✕ in faded red; a chevron's slot always kept.
        let faded = pal.danger.opacity(0.4);
        let icon = match activity.site.as_deref().filter(|_| !running && !failed).and_then(|site| site_icon(site, cx)) {
            // A web tool's call: the site's own icon.
            Some(icon) => img(icon).size(::ui::IconSize::Md.px()).flex_none().into_any_element(),
            None if running => ::ui::Spinner::new(SharedString::from(format!("chat-step-spin-{}", activity.id)))
                .size(::ui::IconSize::Sm)
                .color(pal.document_muted)
                .into_any_element(),
            None => ::ui::Icon::new(if reasoning { "brain" } else { kind_icon(activity) })
                .size(::ui::IconSize::Md)
                .color(if error {
                    pal.danger
                } else if notice {
                    pal.warning
                } else if failed || declined {
                    faded
                } else {
                    pal.document_muted
                })
                .into_any_element(),
        };
        let label = if running && !self.find_active() {
            ::ui::Shimmer::new(
                SharedString::from(format!("chat-step-shine-{}", activity.id)),
                if reasoning { "Thinking".to_owned() } else { title },
            )
            .color(pal.document_secondary)
            .highlight(pal.document_foreground)
            .into_any_element()
        } else {
            self.find_text(&activity.id, Field::Title, title, pal)
        };
        let mut summary = work_line(SharedString::from(format!("chat-step-{}", activity.id)), pal)
            .text_color(if error {
                pal.danger
            } else if notice {
                pal.warning
            } else {
                pal.document_secondary
            })
            .when(alert, |d| d.items_start().font_weight(::ui::tokens::CONTROL_WEIGHT))
            .child(icon_slot(icon))
            // The title keeps its width while the files or the inline detail
            // (basis 0) give way; only a title longer than the row shrinks.
            .child(if alert {
                div().min_w_0().flex_1().child(label)
            } else {
                div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(label)
            });
        if !paths.is_empty() {
            let mut files = div().flex_1().flex().items_center().gap(px(4.)).min_w_0().overflow_hidden();
            for path in paths.iter().take(3) {
                files = files.child(self.file_chip(&activity.id, path, &vault, pal, cx));
            }
            if paths.len() > 3 {
                files = files
                    .child(div().flex_none().text_size(px(12.)).text_color(pal.document_muted).child(format!("+{} more", paths.len() - 3)));
            }
            summary = summary.child(files);
        }
        if let Some(inline) = inline {
            summary = summary.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_family(::ui::MONO)
                    .text_size(px(12.))
                    .text_color(pal.document_muted)
                    .child(self.find_inline(inline, pal)),
            );
        }
        let status = match activity.status {
            ActivityStatus::Failed if !error => Some("Failed"),
            ActivityStatus::Declined if !error => Some("Declined"),
            _ => None,
        };
        let trailing = div().ml_auto().flex_none().flex().items_center().gap(px(4.));
        let trailing = match status {
            Some(status) => trailing.child(
                div()
                    .id(SharedString::from(format!("chat-step-status-{}", activity.id)))
                    .child(::ui::Icon::new("x").size(::ui::IconSize::Xs).color(faded))
                    .tooltip(move |window, cx| ::ui::Tip::new(status).build(window, cx)),
            ),
            None => trailing,
        };
        // When the step ran, while the row is hovered (T3's row timestamp; `ui::Reveal`).
        let group = SharedString::from(format!("chat-step-row-{}", activity.id));
        let time = ::ui::Reveal::reveal_on_hover(
            div()
                .text_style(::ui::Type::Small)
                .tabular_nums()
                .text_color(pal.document_muted)
                .child(super::select::clock(activity.created_at, super::select::hours24(cx))),
            group.clone(),
        );
        summary = summary.group(group).child(trailing.child(time).child(chevron(expandable, expanded, pal)));
        if expandable {
            let id = activity.id.clone();
            summary = summary
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover.opacity(0.5)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_in(row, |w| &mut w.steps, &id, cx)));
        }
        let mut item = div().flex().flex_col().child(summary);
        // A picture the agent made, under its row (T3 shows generated images).
        if activity.status == ActivityStatus::Completed
            && kind_icon(activity) == "image"
            && let Some(path) = activity.paths.as_ref().and_then(|p| p.first()).filter(|p| {
                [".png", ".jpg", ".jpeg", ".webp", ".gif"].iter().any(|e| p.to_ascii_lowercase().ends_with(e))
                    && std::path::Path::new(p).is_file()
            })
        {
            let path = std::path::PathBuf::from(path);
            let open = path.clone();
            item = item.child(div().ml(px(32.)).mt(px(4.)).mb(px(6.)).child(
                ::ui::MediaGrid::new(SharedString::from(format!("chat-step-image-{}", activity.id)), [path]).max_width(px(320.)).on_open(
                    move |_, window, cx| {
                        let _ = ::ui::open_lightbox(vec![::ui::LightboxItem::new(open.clone(), "Generated image")], 0, window, cx);
                    },
                ),
            ));
        }
        // A request this step made waits here (`approvals`).
        if let Some(approval) = self
            .pending_approvals(cx)
            .into_iter()
            .find(|a| a.item.as_deref() == Some(activity.id.as_str()) && a.kind != ApprovalKind::Question)
        {
            item = item.child(self.inline_approval(&approval, pal, cx));
        }
        if expanded {
            item = item.child(self.activity_details(activity, pal, cx));
        }
        item.into_any_element()
    }

    /// `FileChip`: a file a step looked at, opening on click; folders are plain.
    fn file_chip(&self, step: &str, path: &str, vault: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let shown = timeline::relative_path(vault, path);
        let folder = timeline::is_folder(&shown);
        let name = shown.split('/').filter(|s| !s.is_empty()).next_back().unwrap_or(&shown).to_owned();
        let name = if folder { name } else { name.strip_suffix(".md").map(str::to_owned).unwrap_or(name) };
        let chip = div()
            .id(SharedString::from(format!("chat-file-{step}-{shown}")))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .max_w(px(12. * 0.5 * 22.))
            .h(px(20.))
            .px(px(6.))
            .rounded(px(5.))
            .border_1()
            .border_color(pal.border.opacity(0.8))
            .bg(pal.document_code.opacity(0.7))
            .text_size(px(12.))
            .text_color(if folder { pal.document_muted } else { pal.document_link })
            .child(::ui::Icon::new(file_icon(&shown)).size(::ui::IconSize::Xs).color(if folder {
                pal.document_muted
            } else {
                pal.document_link
            }))
            .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name))
            .tooltip({
                let tip = if folder { shown.clone() } else { format!("Open {shown}") };
                move |window, cx| ::ui::Tip::new(tip.clone()).build(window, cx)
            });
        let menu = self.file_menu(&shown, cx);
        if folder {
            return chip.context_menu(menu).into_any_element();
        }
        chip.cursor_pointer()
            .hover(move |s| s.border_color(pal.document_link))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.open_path(&shown, cx);
            }))
            .context_menu(menu)
            .into_any_element()
    }

    /// `ActivityDetails`: the command, its output, exit code, changed files with diffs.
    fn activity_details(&self, activity: &ChatActivity, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let pre = |id: String, field: Field, text: String| {
            let current = self.find_current_in(&activity.id, field);
            div()
                .id(SharedString::from(id))
                .when(current, |d| d.track_scroll(self.find_pre_scroll()))
                // T3's command output: mono at the code size (13 / 20),
                // secondary ink, 256 px before it scrolls; ours keeps its box.
                .max_h(px(256.))
                .overflow_y_scroll()
                .px(px(10.))
                .py(px(8.))
                .rounded(::ui::radius::MD)
                .bg(pal.document_code)
                .border_1()
                .border_color(pal.border.opacity(0.6))
                .font_family(::ui::MONO)
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(pal.document_secondary)
                .child(self.find_text(&activity.id, field, text, pal))
        };
        let mut details = div().ml(px(32.)).mt(px(2.)).mb(px(6.)).flex().flex_col().gap(px(6.)).text_size(px(13.));
        if activity.kind == ActivityKind::Command
            && let Some(command) = &activity.detail
        {
            details = details.child(pre(format!("chat-step-command-{}", activity.id), Field::Command, clipped(command)));
        }
        if let Some(output) = &activity.output {
            details = details.child(pre(format!("chat-step-output-{}", activity.id), Field::Output, clipped(output)));
        }
        if let Some(code) = activity.exit_code.filter(|c| *c != 0) {
            details = details.child(div().text_size(px(12.)).text_color(pal.danger).child(format!("Exit code {code}")));
        }
        let vault = self.vault_key();
        for file in activity.files.iter().flatten() {
            let shown = timeline::relative_path(&vault, file.moved_to.as_deref().unwrap_or(&file.path));
            let kind = match file.kind {
                FileChangeKind::Add => "new",
                FileChangeKind::Delete => "deleted",
                FileChangeKind::Update if file.moved_to.is_some() => "moved",
                FileChangeKind::Update => "edited",
            };
            let open = shown.clone();
            let name = div()
                .id(SharedString::from(format!("chat-step-file-{}-{shown}", activity.id)))
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .px(px(4.))
                .py(px(1.))
                .font_family(::ui::MONO)
                .text_color(pal.document_link)
                .cursor_pointer()
                .child(shown.clone())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_path(&open, cx)));
            let name = if file.kind == FileChangeKind::Delete {
                name.into_any_element()
            } else {
                name.context_menu(self.file_menu(&shown, cx)).into_any_element()
            };
            details = details.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(pal.document_muted)
                    .child(name)
                    .child(div().flex_none().child(kind)),
            );
            if let Some(diff) = &file.diff {
                details = details.child(diff_view(format!("chat-step-diff-{}-{shown}", activity.id), diff, pal));
            }
        }
        // A task list's steps as T3's todo list: a check when done, a
        // spinner while under way, a ring while waiting.
        if activity.kind == ActivityKind::Plan
            && !self.find_active()
            && let Some(detail) = &activity.detail
        {
            let mut steps = div().flex().flex_col().gap(px(2.)).text_size(px(14.)).line_height(px(LINE));
            for (index, line) in detail.lines().enumerate() {
                let (state, text) = if let Some(text) = line.strip_prefix("- [x] ") {
                    (Some(true), text.to_owned())
                } else if let Some(text) = line.strip_prefix("- [ ] ") {
                    (Some(false), text.to_owned())
                } else {
                    (None, line.to_owned())
                };
                let running = text.ends_with(" *(in progress)*");
                let text = text.trim_end_matches(" *(in progress)*").to_owned();
                let mark = match (state, running) {
                    (Some(true), _) => ::ui::Icon::new("circle-check").size(::ui::IconSize::Sm).color(pal.success).into_any_element(),
                    (Some(false), true) => ::ui::Spinner::new(SharedString::from(format!("chat-plan-{}-{index}", activity.id)))
                        .size(::ui::IconSize::Sm)
                        .color(pal.document_secondary)
                        .into_any_element(),
                    (Some(false), false) => ::ui::Icon::new("circle").size(::ui::IconSize::Sm).color(pal.document_muted).into_any_element(),
                    (None, _) => div().into_any_element(),
                };
                if state.is_none() && text.trim().is_empty() {
                    continue;
                }
                steps = steps.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .text_color(match (state, running) {
                            (Some(true), _) => pal.document_muted,
                            (_, true) => pal.document_foreground,
                            (None, _) => pal.document_secondary,
                            _ => pal.document_secondary,
                        })
                        .when(state.is_some(), |d| d.child(div().h(px(LINE)).flex().items_center().child(mark)))
                        .child(div().min_w_0().flex_1().child(text)),
                );
            }
            return details.child(steps).into_any_element();
        }
        if matches!(activity.kind, ActivityKind::Reasoning | ActivityKind::Plan)
            && let Some(detail) = &activity.detail
        {
            details = details.child(div().text_color(pal.document_secondary).child(self.find_text(
                &activity.id,
                Field::Detail,
                clipped(detail),
                pal,
            )));
        }
        details.into_any_element()
    }

    /// A compaction as a divider (`CompactionRow`).
    pub(super) fn render_compaction(&self, id: &str, pal: ::ui::Colors, cx: &App) -> AnyElement {
        let Some(activity) = self.record(cx).and_then(|r| r.activities.iter().find(|a| a.id == id)).cloned() else {
            return div().into_any_element();
        };
        // One the app ran by itself says why (T3's `IDLE_COMPACTION_TITLES`).
        let turn = self.record(cx).and_then(|r| r.turns.iter().find(|t| Some(&t.id) == activity.turn_id.as_ref()));
        let why = turn.and_then(|t| t.kind);
        // Stopped or skipped on purpose isn't an error.
        let stopped = turn.is_some_and(|t| t.state == TurnState::Interrupted);
        let title = match why {
            Some(TurnKind::CacheCompaction) if activity.status == ActivityStatus::Completed => {
                activity.title.replacen("Context compacted", "Compacted before the cache expired:", 1).trim_end_matches(':').to_owned()
            }
            Some(TurnKind::ReturnCompaction) if activity.status == ActivityStatus::Completed => {
                activity.title.replacen("Context compacted", "Compacted before sending:", 1).trim_end_matches(':').to_owned()
            }
            // T3's "Compacted 140k → 32k tokens".
            _ => activity.title.replacen("Context compacted", "Compacted", 1),
        };
        let failed = activity.status == ActivityStatus::Failed && !stopped;
        let color = if failed { pal.danger } else { pal.document_muted };
        let running = activity.status == ActivityStatus::Running;
        let icon = match activity.status {
            ActivityStatus::Running => ::ui::Spinner::new(SharedString::from(format!("chat-compaction-spin-{id}")))
                .size(::ui::IconSize::Xs)
                .color(color)
                .into_any_element(),
            ActivityStatus::Failed if failed => ::ui::Icon::new("circle-alert").size(::ui::IconSize::Xs).color(color).into_any_element(),
            _ => ::ui::Icon::new("minimize-2").size(::ui::IconSize::Xs).color(color).into_any_element(),
        };
        // While it runs, T3's sweep over its title.
        let title = if running {
            ::ui::Shimmer::new(SharedString::from(format!("chat-compaction-shine-{id}")), title)
                .color(color)
                .highlight(pal.document_foreground)
                .into_any_element()
        } else {
            title.into_any_element()
        };
        let rule = if failed { pal.danger.opacity(0.3) } else { pal.border.opacity(0.7) };
        divider(icon, title, color, rule)
            .when(failed && activity.detail.is_some(), |d| {
                d.child(
                    div().text_color(pal.document_muted.opacity(0.8)).child(format!("· {}", activity.detail.clone().unwrap_or_default())),
                )
            })
            .into_any_element()
    }

    /// The dividers' words, in order (for the checks).
    pub fn divider_labels_for_test(&self, cx: &App) -> Vec<String> {
        let Some(record) = self.record(cx) else { return Vec::new() };
        let models = &self.hub.read(cx).service.status(record.provider()).models;
        self.rows
            .iter()
            .filter_map(|row| match row {
                Row::Divider(id, _) => record.activities.iter().find(|a| &a.id == id).and_then(|a| chat_model::engine::Switch::of(a)),
                _ => None,
            })
            .map(|s| {
                format!(
                    "{} → {}",
                    switch_label(s.from_model.as_deref(), s.from_effort.as_deref(), models),
                    switch_label(s.to_model.as_deref(), s.to_effort.as_deref(), models)
                )
            })
            .collect()
    }

    /// A model or effort change (T3 `c65f8d552`): "Opus · High → Sonnet ·
    /// Medium" between rules, as the compaction divider.
    pub(super) fn render_divider(&self, id: &str, pal: ::ui::Colors, cx: &App) -> AnyElement {
        let Some(switch) =
            self.record(cx).and_then(|r| r.activities.iter().find(|a| a.id == id)).and_then(|a| chat_model::engine::Switch::of(a))
        else {
            return div().into_any_element();
        };
        let provider = self.record(cx).map(|r| r.provider()).unwrap_or(ProviderId::Codex);
        let models = &self.hub.read(cx).service.status(provider).models;
        let label = |model: &Option<String>, effort: &Option<String>| switch_label(model.as_deref(), effort.as_deref(), models);
        let text = format!("{} → {}", label(&switch.from_model, &switch.from_effort), label(&switch.to_model, &switch.to_effort));
        // The compaction divider's look (T3's centred separators).
        div()
            .id(SharedString::from(format!("chat-divider-{id}")))
            .child(divider(
                ::ui::Icon::new("cpu").size(::ui::IconSize::Xs).color(pal.document_muted).into_any_element(),
                text.into_any_element(),
                pal.document_muted,
                pal.border.opacity(0.7),
            ))
            .into_any_element()
    }

    /// `ChangedFiles` (T3 Code's `ChangedFilesTree` at 67eebaca2): a
    /// borderless filled card, a 12 px header with the count, the lines
    /// added and removed and "Open diff", then 28 px rows by folder, names
    /// in mono, each opening on click.
    pub(super) fn render_changes(&self, turn: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(record) = self.record(cx) else { return div().into_any_element() };
        let files: Vec<ChangedFile> =
            timeline::changed_files(record.activities.iter().filter(|a| a.turn_id.as_deref() == Some(turn)).map(|a| &**a));
        let vault = self.vault_key();
        let (added, removed) = files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
        let stat = |added: usize, removed: usize, size: f32| {
            div()
                .flex_none()
                .flex()
                .gap(px(4.))
                .font_family(::ui::MONO)
                .text_size(px(size))
                .child(div().text_color(pal.success).child(format!("+{added}")))
                .child(div().text_color(pal.danger).child(format!("−{removed}")))
        };
        let count = files.len();
        let has_diffs = files.iter().any(|f| !f.diffs.is_empty());
        let open = turn.to_owned();
        let mut card = div()
            .mt(px(4.))
            .mb(px(10.))
            .rounded(::ui::radius::LG)
            .overflow_hidden()
            .bg(pal.foreground.opacity(0.04))
            .font_family(::ui::FONT)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(12.))
                    .pr(px(6.))
                    .h(px(36.))
                    .text_size(px(12.))
                    .font_weight(::ui::tokens::CONTROL_WEIGHT)
                    .text_color(pal.document_secondary)
                    .child(div().min_w_0().truncate().child(format!("{count} changed {}", if count == 1 { "file" } else { "files" })))
                    .when(added > 0 || removed > 0, |d| d.child(stat(added, removed, 12.)))
                    .child(div().flex_1())
                    .when(has_diffs, |d| {
                        d.child(
                            ::ui::Button::new(SharedString::from(format!("chat-open-diff-{turn}")))
                                .label("Open diff")
                                .icon("file-diff")
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_turn_diff(&open, window, cx))),
                        )
                    }),
            );
        let mut folders: Vec<(String, Vec<&ChangedFile>)> = Vec::new();
        for file in &files {
            let shown = timeline::relative_path(&vault, file.moved_to.as_deref().unwrap_or(&file.path));
            let folder = shown.rsplit_once('/').map(|(f, _)| f.to_owned()).unwrap_or_default();
            match folders.iter_mut().find(|(f, _)| *f == folder) {
                Some((_, list)) => list.push(file),
                None => folders.push((folder, vec![file])),
            }
        }
        let mut body = div().px(px(4.)).pb(px(4.)).flex().flex_col();
        for (folder, list) in folders {
            if !folder.is_empty() {
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(8.))
                        .h(px(28.))
                        .font_family(::ui::MONO)
                        .text_size(px(11.))
                        .text_color(pal.document_muted.opacity(0.9))
                        .child(::ui::Icon::new("folder").size(::ui::IconSize::Xs).color(pal.document_muted))
                        .child(div().min_w_0().truncate().child(folder.clone())),
                );
            }
            for file in list {
                let shown = timeline::relative_path(&vault, file.moved_to.as_deref().unwrap_or(&file.path));
                let name = shown.rsplit('/').next().unwrap_or(&shown).to_owned();
                let label = match file.kind {
                    FileChangeKind::Add => Some("new"),
                    FileChangeKind::Delete => Some("deleted"),
                    FileChangeKind::Update if file.moved_to.is_some() => Some("moved"),
                    FileChangeKind::Update => None,
                };
                let deleted = file.kind == FileChangeKind::Delete;
                let open = shown.clone();
                let name_el = div()
                    .id(SharedString::from(format!("chat-changed-{turn}-{shown}")))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_family(::ui::MONO)
                    .text_size(px(12.))
                    .text_color(if deleted { pal.document_muted } else { pal.document_link })
                    .when(deleted, |d| d.line_through())
                    .child(::ui::Icon::new(file_icon(&shown)).size(::ui::IconSize::Sm).color(if deleted {
                        pal.document_muted
                    } else {
                        pal.document_link
                    }))
                    // In its own box, so the name (not the row) is what shrinks and takes the ellipsis.
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().child(name))
                    .when(!deleted, |d| {
                        d.cursor_pointer().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_path(&open, cx)))
                    });
                let name_el =
                    if deleted { name_el.into_any_element() } else { name_el.context_menu(self.file_menu(&shown, cx)).into_any_element() };
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .min_w_0()
                        .h(px(28.))
                        .px(px(8.))
                        .rounded(::ui::radius::MD)
                        .hover(move |s| s.bg(pal.hover.opacity(0.6)))
                        .when(!folder.is_empty(), |d| d.pl(px(22.)))
                        .child(name_el)
                        .when_some(label, |d, label| {
                            d.child(div().flex_none().text_size(px(11.)).text_color(pal.document_muted).child(label))
                        })
                        .child(div().flex_1())
                        .when(file.added > 0 || file.removed > 0, |d| d.child(stat(file.added, file.removed, 10.))),
                );
            }
        }
        card = card.child(body);
        card.into_any_element()
    }

    /// Opens the last turn's diff, as its "Open diff" does (for the checks):
    /// whether there was one.
    pub fn open_last_diff_for_test(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(turn) = self.rows.iter().rev().find_map(|r| match r {
            Row::Changes(turn, _) => Some(turn.clone()),
            _ => None,
        }) else {
            return false;
        };
        self.open_turn_diff(&turn, window, cx);
        true
    }

    /// "Open diff": the turn's changes, read only, in a dialog (modal, as
    /// every overlay here): each file's path, its lines added and removed,
    /// and its diffs in `ui::DiffView`.
    pub(super) fn open_turn_diff(&self, turn: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(record) = self.record(cx) else { return };
        let files: Vec<ChangedFile> =
            timeline::changed_files(record.activities.iter().filter(|a| a.turn_id.as_deref() == Some(turn)).map(|a| &**a));
        let vault = self.vault_key();
        let files: Vec<(String, ChangedFile)> =
            files.into_iter().map(|f| (timeline::relative_path(&vault, f.moved_to.as_deref().unwrap_or(&f.path)), f)).collect();
        let count = files.len();
        let id = turn.to_owned();
        ::ui::open_dialog(window, cx, move |_, cx| {
            let pal = *::ui::colors(cx);
            let mut body = div()
                .id(SharedString::from(format!("chat-turn-diff-{id}")))
                .max_h(px(560.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(16.));
            for (index, (path, file)) in files.iter().enumerate() {
                let mut section = div().flex().flex_col().gap(px(6.)).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .font_family(::ui::MONO)
                        .text_size(px(12.))
                        .child(div().min_w_0().truncate().text_color(pal.foreground).child(path.clone()))
                        .child(div().flex_none().text_color(pal.success).child(format!("+{}", file.added)))
                        .child(div().flex_none().text_color(pal.danger).child(format!("−{}", file.removed))),
                );
                if file.diffs.is_empty() {
                    section = section.child(
                        div().text_style(::ui::Type::Small).text_color(pal.muted_foreground).child("No diff recorded for this change."),
                    );
                }
                for (n, diff) in file.diffs.iter().enumerate() {
                    section = section.child(::ui::DiffView::new(SharedString::from(format!("chat-turn-diff-{index}-{n}")), &clipped(diff)));
                }
                body = body.child(section);
            }
            ::ui::Dialog::new("chat-turn-diff")
                .title(format!("{count} changed {}", if count == 1 { "file" } else { "files" }))
                .description("This turn's changes, as the agent made them.")
                .width(px(720.))
                .child(body)
        });
    }
}

/// A centred separator (T3's compaction and model-change rows,
/// `MessagesTimeline` at 67eebaca2): rules at `rule` either side of a 12 px
/// icon and a 12 px label, 12 px apart, 4 px above and below.
fn divider(icon: AnyElement, label: AnyElement, color: Hsla, rule: Hsla) -> Div {
    let line = || div().flex_1().h(px(1.)).bg(rule);
    div()
        .py(px(4.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.))
        .text_style(::ui::Type::Small)
        .text_color(color)
        .font_family(::ui::FONT)
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(line())
                .child(div().flex().items_center().gap(px(6.)).child(icon).child(label))
                .child(line()),
        )
}

/// `.chat-turn-header` (T3's "Working for" row: 14 px muted, a rule at
/// 60 % under it).
fn turn_header(pal: ::ui::Colors) -> Div {
    div()
        .flex()
        .items_center()
        .min_h(px(28.))
        .px(px(2.))
        .pb(px(6.))
        .border_b_1()
        .border_color(pal.border.opacity(0.6))
        .text_size(px(14.))
        .line_height(px(LINE))
        .text_color(pal.document_muted)
        .font_family(::ui::FONT)
}

/// A work row's line (T3's `WorkLogRow` and `WorkLogLine`): at least 24
/// px, 14 px text, 6 px gaps, 2 px in from the lane, rounded for its hover.
fn work_line(id: SharedString, pal: ::ui::Colors) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.))
        .min_h(px(24.))
        .px(px(2.))
        .py(px(1.))
        .rounded(::ui::radius::MD)
        .text_size(px(14.))
        .line_height(px(LINE))
        .font_family(::ui::FONT)
        .text_color(pal.document_secondary)
}

/// A row's chevron at 70 %, its 14 px slot kept when the row doesn't open,
/// so labels never shift.
fn chevron(shown: bool, open: bool, pal: ::ui::Colors) -> Div {
    div().w(px(14.)).flex_none().flex().items_center().when(shown, |d| {
        d.child(
            ::ui::Icon::new(if open { "chevron-down" } else { "chevron-right" })
                .size(::ui::IconSize::Sm)
                .color(pal.document_muted.opacity(0.7)),
        )
    })
}

/// A step's diff: `ui::DiffView` (tinted lines, numbers, signs; T3's
/// diffs at 67eebaca2), scrolling past 256 px.
fn diff_view(id: String, diff: &str, _pal: ::ui::Colors) -> AnyElement {
    ::ui::DiffView::new(SharedString::from(id), &clipped(diff)).max_height(px(256.)).into_any_element()
}

/// A side of a model change: the model's name (as the picker lists it)
/// and its effort, "Default" for either left to the provider.
pub(super) fn switch_label(model: Option<&str>, effort: Option<&str>, models: &[chat_model::ModelOption]) -> String {
    let name = match model {
        Some(id) => models.iter().find(|m| m.id == id).map(|m| m.label.clone()).unwrap_or_else(|| id.to_owned()),
        None => "Default model".to_owned(),
    };
    match effort {
        Some(effort) => {
            let mut chars = effort.chars();
            let word = chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default();
            format!("{name} · {word}")
        }
        None => name,
    }
}
