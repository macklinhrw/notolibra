//! The work log (`Timeline.tsx`'s `WorkGroup`, `ActivityRow`, `Fold`,
//! `Working`, `CompactionRow`, `ChangedFiles`; `chat.css`): rows come from
//! `chat_model::timeline`, so a finished turn's work sits folded behind
//! "Worked for 2m 19s" (a click opens it) and the live turn shows "Working
//! for 12s". A step names the files it read as chips that open them
//! (folders are plain), its command otherwise; a step with output, files or
//! a command opens to show them. A group longer than four steps shows its
//! last four under "N earlier steps".

use super::*;
use chat_model::timeline::{self, ChangedFile, Entry};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

/// What the reader opened in the work log.
#[derive(Default)]
pub(super) struct WorkLog {
    /// Turns whose fold is open.
    unfolded: HashSet<String>,
    /// Steps showing their details.
    steps: HashSet<String>,
    /// Groups (by first step) showing all their steps.
    groups: HashSet<String>,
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
pub(super) fn derive_rows(record: &ThreadRecord, work: &WorkLog) -> Vec<Row> {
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
                    Role::Assistant if !message.text.trim().is_empty() => {
                        for chunk in 0..super::super::markdown::chunks(&message.text) {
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
            Entry::Changes { turn, files } => rows.push(Row::Changes(turn, hash(files.iter().map(|f| (&f.path, f.added, f.removed)).collect::<Vec<_>>()))),
        }
    }
    rows
}

/// Lucide icons per kind (`icons` in `Timeline.tsx`).
fn kind_icon(kind: ActivityKind) -> &'static str {
    match kind {
        ActivityKind::Command => "terminal",
        ActivityKind::FileChange => "file-pen",
        ActivityKind::Tool => "wrench",
        ActivityKind::WebSearch => "globe",
        ActivityKind::Reasoning => "brain",
        ActivityKind::Plan => "list-checks",
        ActivityKind::Error => "circle-alert",
        ActivityKind::Notice => "info",
        ActivityKind::Compaction => "minimize-2",
    }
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

/// Long outputs are cut for drawing (the step's record keeps them whole).
const DETAIL_LIMIT: usize = 20_000;

fn clipped(text: &str) -> String {
    if text.len() <= DETAIL_LIMIT {
        return text.to_owned();
    }
    let mut end = DETAIL_LIMIT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n…", &text[..end])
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

    /// Opens a file a step or a changed-files card names, beside the chat.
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
                Row::Fold { label, expanded, .. } => Some(format!("fold:{label}{}", if *expanded { " (open)" } else { "" })),
                Row::Compaction(..) => Some("compaction".to_owned()),
                Row::Changes(..) => Some("changes".to_owned()),
            })
            .collect()
    }

    /// The label of the live turn's header, as drawn (for the checks).
    pub fn working_label(&self, cx: &App) -> Option<String> {
        let record = self.record(cx)?;
        if !record.meta.status.busy() {
            return None;
        }
        let since = record.running_turn().map(|t| t.started_at).or_else(|| record.messages.iter().rev().find(|m| m.role == Role::User).map(|m| m.created_at))?;
        Some(format!("Working for {}", timeline::format_duration(((now_ms() - since) / 1000 * 1000).max(1000))))
    }

    /// The first open turn fold's turn, and the steps of the turn (for the checks).
    pub fn turn_of_fold(&self, index: usize) -> Option<String> {
        self.rows.iter().filter_map(|row| match row {
            Row::Fold { turn, .. } => Some(turn.clone()),
            _ => None,
        }).nth(index)
    }

    /// `.chat-turn-header` with `.chat-fold`.
    pub(super) fn render_fold(&self, turn: &str, label: &str, expanded: bool, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let id = turn.to_owned();
        turn_header(pal)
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
                    .hover(move |s| s.text_color(pal.text))
                    .child(label.to_owned())
                    .child(icons::icon(if expanded { "chevron-down" } else { "chevron-right" }, 14., pal.muted))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_fold(&id, cx))),
            )
            .into_any_element()
    }

    /// The live turn's header (`Working`).
    pub(super) fn render_working(&self, pal: Pal, cx: &App) -> AnyElement {
        let record = self.record(cx);
        let agent = record.map(|r| r.provider().name()).unwrap_or("Codex");
        let starting = record.is_some_and(|r| r.meta.status == ThreadStatus::Starting);
        let compacting = record.is_some_and(|r| r.running_turn().is_some_and(|t| t.kind == Some(TurnKind::Compaction)) || r.activities.iter().any(|a| a.kind == ActivityKind::Compaction && a.status == ActivityStatus::Running));
        let since = record
            .and_then(|r| r.running_turn().map(|t| t.started_at).or_else(|| r.messages.iter().rev().find(|m| m.role == Role::User).map(|m| m.created_at)))
            .unwrap_or_else(now_ms);
        let header = turn_header(pal).pl(px(6.)).gap(px(6.));
        if starting {
            header.child(format!("Starting {agent}…")).into_any_element()
        } else if compacting {
            header.child(icons::icon("minimize-2", 13., pal.muted)).child("Compacting context…").into_any_element()
        } else {
            let elapsed = ((now_ms() - since) / 1000 * 1000).max(1000);
            header.child(format!("Working for {}", timeline::format_duration(elapsed))).into_any_element()
        }
    }

    /// `WorkGroup`: its last four steps, or all once asked.
    pub(super) fn render_work(&self, row: usize, ids: &[String], pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let Some(record) = self.record(cx) else { return div().into_any_element() };
        let activities: Vec<ChatActivity> = ids.iter().filter_map(|id| record.activities.iter().find(|a| &a.id == id)).map(|a| (**a).clone()).collect();
        let key = ids.first().cloned().unwrap_or_default();
        let all = self.work.groups.contains(&key);
        let hidden = if all { 0 } else { activities.len().saturating_sub(4) };
        let mut list = div().flex().flex_col().gap(px(1.));
        if hidden > 0 {
            list = list.child(
                div()
                    .id(SharedString::from(format!("chat-work-more-{key}")))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .text_color(pal.muted)
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.hover))
                    .child(icons::icon("chevron-right", 13., pal.muted))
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
    fn activity_row(&self, row: usize, activity: &ChatActivity, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let vault = self.vault_key();
        let paths: Vec<String> = if activity.kind == ActivityKind::FileChange { Vec::new() } else { activity.paths.clone().unwrap_or_default() };
        let inline = if !paths.is_empty() {
            None
        } else {
            match activity.kind {
                ActivityKind::Command => activity.detail.as_deref().map(timeline::display_command),
                ActivityKind::WebSearch => activity.detail.clone(),
                _ => None,
            }
        };
        let expandable = activity.output.is_some()
            || activity.files.as_ref().is_some_and(|f| !f.is_empty())
            || (activity.kind == ActivityKind::Command && activity.detail.is_some())
            || (matches!(activity.kind, ActivityKind::Reasoning | ActivityKind::Plan) && activity.detail.is_some());
        let expanded = self.work.steps.contains(&activity.id);
        let failed = matches!(activity.status, ActivityStatus::Failed) || activity.kind == ActivityKind::Error;
        let running = activity.status == ActivityStatus::Running;
        let error = activity.kind == ActivityKind::Error;
        let title = if paths.is_empty() { activity.title.clone() } else { timeline::path_title(&activity.title, &paths) };
        let mut summary = div()
            .id(SharedString::from(format!("chat-step-{}", activity.id)))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(6.))
            .py(px(3.))
            .rounded(px(6.))
            .text_size(px(13.))
            .line_height(px(13. * 1.45))
            .font_family(UI_FONT)
            .text_color(if error { pal.danger } else { pal.secondary })
            .child(icons::icon(if running { "loader-circle" } else { kind_icon(activity.kind) }, 14., if failed { pal.danger } else { pal.muted }))
            .child(div().flex_none().max_w_full().whitespace_nowrap().overflow_hidden().text_ellipsis().child(title));
        if !paths.is_empty() {
            let mut files = div().flex().items_center().gap(px(4.)).min_w_0().overflow_hidden();
            for path in paths.iter().take(3) {
                files = files.child(self.file_chip(&activity.id, path, &vault, pal, cx));
            }
            if paths.len() > 3 {
                files = files.child(div().flex_none().text_size(px(12.)).text_color(pal.muted).child(format!("+{} more", paths.len() - 3)));
            }
            summary = summary.child(files);
        }
        if let Some(inline) = inline {
            summary = summary.child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_family("Menlo").text_size(px(12.)).text_color(pal.muted).child(inline));
        }
        let status = match activity.status {
            ActivityStatus::Failed if !error => Some("Failed"),
            ActivityStatus::Declined if !error => Some("Declined"),
            _ => None,
        };
        if let Some(status) = status {
            summary = summary.child(div().ml_auto().flex_none().flex().items_center().gap(px(2.)).text_size(px(11.)).text_color(pal.danger).child(icons::icon("x", 12., pal.danger)).child(status));
        }
        if expandable {
            let id = activity.id.clone();
            summary = summary
                .child(div().when(status.is_none(), |d| d.ml_auto()).when(status.is_some(), |d| d.ml(px(4.))).flex_none().child(icons::icon(if expanded { "chevron-down" } else { "chevron-right" }, 14., pal.muted)))
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_in(row, |w| &mut w.steps, &id, cx)));
        }
        let mut item = div().flex().flex_col().child(summary);
        if expanded {
            item = item.child(self.activity_details(activity, pal, cx));
        }
        item.into_any_element()
    }

    /// `FileChip`: a file a step looked at, opening on click; folders are plain.
    fn file_chip(&self, step: &str, path: &str, vault: &str, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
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
            .bg(pal.code.opacity(0.7))
            .text_size(px(12.))
            .text_color(if folder { pal.muted } else { pal.link })
            .child(icons::icon(file_icon(&shown), 12., if folder { pal.muted } else { pal.link }))
            .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name))
            .tooltip({
                let tip = if folder { shown.clone() } else { format!("Open {shown}") };
                move |window, cx| Tooltip::new(tip.clone()).build(window, cx)
            });
        if folder {
            return chip.into_any_element();
        }
        chip.cursor_pointer()
            .hover(move |s| s.border_color(pal.link))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.open_path(&shown, cx);
            }))
            .into_any_element()
    }

    /// `ActivityDetails`: the command, its output, exit code, changed files with diffs.
    fn activity_details(&self, activity: &ChatActivity, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let pre = |id: String, text: String| {
            div()
                .id(SharedString::from(id))
                .max_h(px(240.))
                .overflow_y_scroll()
                .px(px(10.))
                .py(px(8.))
                .rounded(px(6.))
                .bg(pal.code)
                .border_1()
                .border_color(pal.border)
                .font_family("Menlo")
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(pal.text)
                .child(text)
        };
        let mut details = div().ml(px(28.)).mt(px(2.)).mb(px(6.)).flex().flex_col().gap(px(6.)).text_size(px(13.));
        if activity.kind == ActivityKind::Command
            && let Some(command) = &activity.detail
        {
            details = details.child(pre(format!("chat-step-command-{}", activity.id), clipped(command)));
        }
        if let Some(output) = &activity.output {
            details = details.child(pre(format!("chat-step-output-{}", activity.id), clipped(output)));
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
            details = details.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(pal.muted)
                    .child(div().id(SharedString::from(format!("chat-step-file-{}-{shown}", activity.id))).px(px(4.)).py(px(1.)).font_family("Menlo").text_color(pal.link).cursor_pointer().child(shown.clone()).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_path(&open, cx))))
                    .child(kind),
            );
            if let Some(diff) = &file.diff {
                details = details.child(diff_view(format!("chat-step-diff-{}-{shown}", activity.id), diff, pal));
            }
        }
        if matches!(activity.kind, ActivityKind::Reasoning | ActivityKind::Plan)
            && let Some(detail) = &activity.detail
        {
            details = details.child(div().text_color(pal.secondary).child(clipped(detail)));
        }
        details.into_any_element()
    }

    /// A compaction as a divider (`CompactionRow`).
    pub(super) fn render_compaction(&self, id: &str, pal: Pal, cx: &App) -> AnyElement {
        let Some(activity) = self.record(cx).and_then(|r| r.activities.iter().find(|a| a.id == id)).cloned() else { return div().into_any_element() };
        let failed = activity.status == ActivityStatus::Failed;
        let color = if failed { pal.danger } else { pal.muted };
        let icon = match activity.status {
            ActivityStatus::Running => "loader-circle",
            ActivityStatus::Failed => "circle-alert",
            _ => "minimize-2",
        };
        let rule = || div().flex_1().h(px(1.)).bg(pal.border.opacity(0.7));
        div()
            .my(px(10.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .text_size(px(12.5))
            .text_color(color)
            .font_family(UI_FONT)
            .child(div().w_full().flex().items_center().gap(px(6.)).child(rule()).child(icons::icon(icon, 13., color)).child(activity.title.clone()).child(rule()))
            .when(failed && activity.detail.is_some(), |d| d.child(div().text_color(pal.muted).child(activity.detail.clone().unwrap_or_default())))
            .into_any_element()
    }

    /// `ChangedFiles`: the files a turn changed, by folder, each opening on click.
    pub(super) fn render_changes(&self, turn: &str, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let Some(record) = self.record(cx) else { return div().into_any_element() };
        let files: Vec<ChangedFile> = timeline::changed_files(record.activities.iter().filter(|a| a.turn_id.as_deref() == Some(turn)).map(|a| &**a));
        let vault = self.vault_key();
        let (added, removed) = files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
        let stat = |added: usize, removed: usize| {
            div().ml_auto().flex().gap(px(4.)).font_family("Menlo").text_size(px(12.)).child(div().text_color(pal.green).child(format!("+{added}"))).child(div().text_color(pal.danger).child(format!("−{removed}")))
        };
        let count = files.len();
        let mut card = div()
            .mt(px(4.))
            .mb(px(10.))
            .border_1()
            .border_color(pal.border.opacity(0.8))
            .rounded(px(10.))
            .overflow_hidden()
            .text_size(px(13.))
            .font_family(UI_FONT)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(6.))
                    .bg(pal.code.opacity(0.6))
                    .text_color(pal.secondary)
                    .child(icons::icon("file-diff", 14., pal.secondary))
                    .child(div().flex_1().font_weight(FontWeight::MEDIUM).child(format!("{count} changed {}", if count == 1 { "file" } else { "files" })))
                    .when(added > 0 || removed > 0, |d| d.child(stat(added, removed))),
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
        let mut body = div().px(px(6.)).pt(px(4.)).pb(px(6.)).flex().flex_col();
        for (folder, list) in folders {
            if !folder.is_empty() {
                body = body.child(div().flex().items_center().gap(px(6.)).px(px(4.)).pt(px(4.)).pb(px(2.)).text_size(px(12.)).text_color(pal.muted).child(icons::icon("folder", 12., pal.muted)).child(folder.clone()));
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
                    .text_color(if deleted { pal.muted } else { pal.link })
                    .when(deleted, |d| d.line_through())
                    .child(icons::icon(file_icon(&shown), 13., if deleted { pal.muted } else { pal.link }))
                    .child(name)
                    .when(!deleted, |d| d.cursor_pointer().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_path(&open, cx))));
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .min_w_0()
                        .px(px(4.))
                        .py(px(2.))
                        .when(!folder.is_empty(), |d| d.pl(px(18.)))
                        .child(name_el)
                        .when_some(label, |d, label| d.child(div().text_size(px(11.)).text_color(pal.muted).child(label)))
                        .when(file.added > 0 || file.removed > 0, |d| d.child(stat(file.added, file.removed))),
                );
            }
        }
        card = card.child(body);
        card.into_any_element()
    }
}

/// `.chat-turn-header`.
fn turn_header(pal: Pal) -> Div {
    div()
        .flex()
        .items_center()
        .min_h(px(28.))
        .px(px(2.))
        .pb(px(6.))
        .border_b_1()
        .border_color(pal.border.opacity(0.6))
        .text_size(px(13.))
        .line_height(px(13. * 1.5))
        .text_color(pal.muted)
        .font_family(UI_FONT)
}

/// `.chat-work-diff`: a unified diff, added lines green, removed red.
fn diff_view(id: String, diff: &str, pal: Pal) -> AnyElement {
    let mut lines = div().flex().flex_col();
    for line in clipped(diff).lines() {
        let color = if line.starts_with('+') && !line.starts_with("+++") {
            pal.green
        } else if line.starts_with('-') && !line.starts_with("---") {
            pal.danger
        } else {
            pal.text
        };
        lines = lines.child(div().text_color(color).child(if line.is_empty() { " ".to_owned() } else { line.to_owned() }));
    }
    div()
        .id(SharedString::from(id))
        .max_h(px(240.))
        .overflow_y_scroll()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(6.))
        .bg(pal.code)
        .border_1()
        .border_color(pal.border)
        .font_family("Menlo")
        .text_size(px(12.))
        .line_height(px(18.))
        .child(lines)
        .into_any_element()
}
