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
use ::ui::menu::ContextMenuExt as _;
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
            Entry::Changes { turn, files } => rows.push(Row::Changes(turn, hash(files.iter().map(|f| (&f.path, f.added, f.removed)).collect::<Vec<_>>()))),
            Entry::Visual { step, visual } => rows.push(Row::Visual { step, visual }),
            Entry::Divider(id) => {
                let version = activity(&id).map(|a| hash((activity_version(a), &a.detail))).unwrap_or(0);
                rows.push(Row::Divider(id, version));
            }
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
    let store = crate::app_store::store();
    let url = url.to_owned();
    let found = cx.background_spawn(async move { store.place(&url).ok().flatten().and_then(|place| place.icon).and_then(|id| store.icon(id).ok().flatten()) });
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
    fn file_menu(&self, shown: &str, cx: &mut Context<Self>) -> impl Fn(::ui::menu::PopupMenu, &mut Window, &mut Context<::ui::menu::PopupMenu>) -> ::ui::menu::PopupMenu + 'static {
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
                Row::Fold { label, expanded, .. } => Some(format!("fold:{label}{}", if *expanded { " (open)" } else { "" })),
                Row::Compaction(..) => Some("compaction".to_owned()),
                Row::Changes(..) => Some("changes".to_owned()),
                Row::Visual { visual, .. } => Some(format!("visual:{visual}")),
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
        let since = record.running_turn().map(|t| t.started_at).or_else(|| record.messages.iter().rev().find(|m| m.role == Role::User).map(|m| m.created_at))?;
        Some(format!("{} for {}", if compacting { "Compacting" } else { "Working" }, timeline::format_duration(((now_ms() - since) / 1000 * 1000).max(1000))))
    }

    /// Shows every step's details, as clicking each would (for the checks).
    pub fn expand_steps_for_test(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.record(cx).map(|r| r.activities.iter().map(|a| a.id.clone()).collect()).unwrap_or_default();
        self.work.steps.extend(ids);
        self.list.remeasure_items(0..self.rows.len());
        cx.notify();
    }

    /// The first open turn fold's turn, and the steps of the turn (for the checks).
    pub fn turn_of_fold(&self, index: usize) -> Option<String> {
        self.rows.iter().filter_map(|row| match row {
            Row::Fold { turn, .. } => Some(turn.clone()),
            _ => None,
        }).nth(index)
    }

    /// `.chat-turn-header` with `.chat-fold`.
    pub(super) fn render_fold(&self, turn: &str, label: &str, expanded: bool, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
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
                    .hover(move |s| s.text_color(pal.document_foreground))
                    .child(label.to_owned())
                    .child(::ui::Icon::new(if expanded { "chevron-down" } else { "chevron-right" }).size(::ui::IconSize::Sm).color(pal.document_muted))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_fold(&id, cx))),
            )
            .into_any_element()
    }

    /// The live turn's header (`Working`).
    pub(super) fn render_working(&self, pal: ::ui::Colors, cx: &App) -> AnyElement {
        let record = self.record(cx);
        let agent = record.map(|r| r.provider().name()).unwrap_or("Codex");
        let starting = record.is_some_and(|r| r.meta.status == ThreadStatus::Starting);
        let compacting = record.is_some_and(|r| r.running_turn().is_some_and(ChatTurn::is_compaction) || r.activities.iter().any(|a| a.kind == ActivityKind::Compaction && a.status == ActivityStatus::Running));
        let since = record
            .and_then(|r| r.running_turn().map(|t| t.started_at).or_else(|| r.messages.iter().rev().find(|m| m.role == Role::User).map(|m| m.created_at)))
            .unwrap_or_else(now_ms);
        let header = turn_header(pal).pl(px(6.)).gap(px(6.));
        if starting {
            header.child(format!("Starting {agent}…")).into_any_element()
        } else if compacting {
            // "Compacting for 12s", timed from the compaction's own start (T3 3ef161007).
            let elapsed = ((now_ms() - since) / 1000 * 1000).max(1000);
            header.child(::ui::Icon::new("minimize-2").size_px(px(13.)).color(pal.document_muted)).child(format!("Compacting for {}", timeline::format_duration(elapsed))).into_any_element()
        } else {
            let elapsed = ((now_ms() - since) / 1000 * 1000).max(1000);
            header.child(format!("Working for {}", timeline::format_duration(elapsed))).into_any_element()
        }
    }

    /// `WorkGroup`: its last four steps, or all once asked.
    pub(super) fn render_work(&self, row: usize, ids: &[String], pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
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
                    .text_color(pal.document_muted)
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.hover))
                    .child(::ui::Icon::new("chevron-right").size_px(px(13.)).color(pal.document_muted))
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
        let paths: Vec<String> = if activity.kind == ActivityKind::FileChange { Vec::new() } else { activity.paths.clone().unwrap_or_default() };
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
        let running = activity.status == ActivityStatus::Running;
        let error = activity.kind == ActivityKind::Error;
        let title = crate::chat::find::step_title(activity);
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
            .font_family(::ui::FONT)
            .text_color(if error { pal.danger } else { pal.document_secondary })
            .child(match activity.site.as_deref().filter(|_| !running && !failed).and_then(|site| site_icon(site, cx)) {
                // A web tool's call: the site's own icon.
                Some(icon) => img(icon).size(::ui::IconSize::Sm.px()).flex_none().into_any_element(),
                None => ::ui::Icon::new(if running { "loader-circle" } else { kind_icon(activity.kind) }).size(::ui::IconSize::Sm).color(if failed { pal.danger } else { pal.document_muted }).into_any_element(),
            })
            // The title keeps its width while the files or the inline detail
            // (basis 0) give way; only a title longer than the row shrinks.
            .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(self.find_text(&activity.id, Field::Title, title, pal)));
        if !paths.is_empty() {
            let mut files = div().flex_1().flex().items_center().gap(px(4.)).min_w_0().overflow_hidden();
            for path in paths.iter().take(3) {
                files = files.child(self.file_chip(&activity.id, path, &vault, pal, cx));
            }
            if paths.len() > 3 {
                files = files.child(div().flex_none().text_size(px(12.)).text_color(pal.document_muted).child(format!("+{} more", paths.len() - 3)));
            }
            summary = summary.child(files);
        }
        if let Some(inline) = inline {
            summary = summary.child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_family("Menlo").text_size(px(12.)).text_color(pal.document_muted).child(self.find_inline(inline, pal)));
        }
        let status = match activity.status {
            ActivityStatus::Failed if !error => Some("Failed"),
            ActivityStatus::Declined if !error => Some("Declined"),
            _ => None,
        };
        if let Some(status) = status {
            summary = summary.child(div().ml_auto().flex_none().flex().items_center().gap(px(2.)).text_size(px(11.)).text_color(pal.danger).child(::ui::Icon::new("x").size(::ui::IconSize::Xs).color(pal.danger)).child(status));
        }
        if expandable {
            let id = activity.id.clone();
            summary = summary
                .child(div().when(status.is_none(), |d| d.ml_auto()).when(status.is_some(), |d| d.ml(px(4.))).flex_none().child(::ui::Icon::new(if expanded { "chevron-down" } else { "chevron-right" }).size(::ui::IconSize::Sm).color(pal.document_muted)))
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
            .child(::ui::Icon::new(file_icon(&shown)).size(::ui::IconSize::Xs).color(if folder { pal.document_muted } else { pal.document_link }))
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
                .max_h(px(240.))
                .overflow_y_scroll()
                .px(px(10.))
                .py(px(8.))
                .rounded(px(6.))
                .bg(pal.document_code)
                .border_1()
                .border_color(pal.border)
                .font_family("Menlo")
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(pal.document_foreground)
                .child(self.find_text(&activity.id, field, text, pal))
        };
        let mut details = div().ml(px(28.)).mt(px(2.)).mb(px(6.)).flex().flex_col().gap(px(6.)).text_size(px(13.));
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
                .font_family("Menlo")
                .text_color(pal.document_link)
                .cursor_pointer()
                .child(shown.clone())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_path(&open, cx)));
            let name = if file.kind == FileChangeKind::Delete { name.into_any_element() } else { name.context_menu(self.file_menu(&shown, cx)).into_any_element() };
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
        if matches!(activity.kind, ActivityKind::Reasoning | ActivityKind::Plan)
            && let Some(detail) = &activity.detail
        {
            details = details.child(div().text_color(pal.document_secondary).child(self.find_text(&activity.id, Field::Detail, clipped(detail), pal)));
        }
        details.into_any_element()
    }

    /// A compaction as a divider (`CompactionRow`).
    pub(super) fn render_compaction(&self, id: &str, pal: ::ui::Colors, cx: &App) -> AnyElement {
        let Some(activity) = self.record(cx).and_then(|r| r.activities.iter().find(|a| a.id == id)).cloned() else { return div().into_any_element() };
        // One the app ran by itself says why (T3's `IDLE_COMPACTION_TITLES`).
        let turn = self.record(cx).and_then(|r| r.turns.iter().find(|t| Some(&t.id) == activity.turn_id.as_ref()));
        let why = turn.and_then(|t| t.kind);
        // Stopped or skipped on purpose isn't an error.
        let stopped = turn.is_some_and(|t| t.state == TurnState::Interrupted);
        let title = match why {
            Some(TurnKind::CacheCompaction) if activity.status == ActivityStatus::Completed => activity.title.replacen("Context compacted", "Compacted before the cache expired:", 1).trim_end_matches(':').to_owned(),
            Some(TurnKind::ReturnCompaction) if activity.status == ActivityStatus::Completed => activity.title.replacen("Context compacted", "Compacted before sending:", 1).trim_end_matches(':').to_owned(),
            _ => activity.title.clone(),
        };
        let failed = activity.status == ActivityStatus::Failed && !stopped;
        let color = if failed { pal.danger } else { pal.document_muted };
        let icon = match activity.status {
            ActivityStatus::Running => "loader-circle",
            ActivityStatus::Failed if failed => "circle-alert",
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
            .font_family(::ui::FONT)
            .child(div().w_full().flex().items_center().gap(px(6.)).child(rule()).child(::ui::Icon::new(icon).size_px(px(13.)).color(color)).child(title).child(rule()))
            .when(failed && activity.detail.is_some(), |d| d.child(div().text_color(pal.document_muted).child(activity.detail.clone().unwrap_or_default())))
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
            .map(|s| format!("{} → {}", switch_label(s.from_model.as_deref(), s.from_effort.as_deref(), models), switch_label(s.to_model.as_deref(), s.to_effort.as_deref(), models)))
            .collect()
    }

    /// A model or effort change (T3 `c65f8d552`): "Opus · High → Sonnet ·
    /// Medium" between rules, as the compaction divider.
    pub(super) fn render_divider(&self, id: &str, pal: ::ui::Colors, cx: &App) -> AnyElement {
        let Some(switch) = self.record(cx).and_then(|r| r.activities.iter().find(|a| a.id == id)).and_then(|a| chat_model::engine::Switch::of(a)) else { return div().into_any_element() };
        let provider = self.record(cx).map(|r| r.provider()).unwrap_or(ProviderId::Codex);
        let models = &self.hub.read(cx).service.status(provider).models;
        let label = |model: &Option<String>, effort: &Option<String>| switch_label(model.as_deref(), effort.as_deref(), models);
        let text = format!("{} → {}", label(&switch.from_model, &switch.from_effort), label(&switch.to_model, &switch.to_effort));
        let rule = || div().flex_1().h(px(1.)).bg(pal.border.opacity(0.7));
        div()
            .id(SharedString::from(format!("chat-divider-{id}")))
            .my(px(6.))
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.))
            .text_color(pal.document_muted)
            .child(rule())
            .child(::ui::Icon::new("cpu").size_px(px(12.)).color(pal.document_muted))
            .child(text)
            .child(rule())
            .into_any_element()
    }

    /// `ChangedFiles`: the files a turn changed, by folder, each opening on click.
    pub(super) fn render_changes(&self, turn: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(record) = self.record(cx) else { return div().into_any_element() };
        let files: Vec<ChangedFile> = timeline::changed_files(record.activities.iter().filter(|a| a.turn_id.as_deref() == Some(turn)).map(|a| &**a));
        let vault = self.vault_key();
        let (added, removed) = files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
        let stat = |added: usize, removed: usize| {
            div().ml_auto().flex().gap(px(4.)).font_family("Menlo").text_size(px(12.)).child(div().text_color(pal.success).child(format!("+{added}"))).child(div().text_color(pal.danger).child(format!("−{removed}")))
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
            .font_family(::ui::FONT)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(6.))
                    .bg(pal.document_code.opacity(0.6))
                    .text_color(pal.document_secondary)
                    .child(::ui::Icon::new("file-diff").size(::ui::IconSize::Sm).color(pal.document_secondary))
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
                body = body.child(div().flex().items_center().gap(px(6.)).px(px(4.)).pt(px(4.)).pb(px(2.)).text_size(px(12.)).text_color(pal.document_muted).child(::ui::Icon::new("folder").size(::ui::IconSize::Xs).color(pal.document_muted)).child(div().min_w_0().truncate().child(folder.clone())));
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
                    .text_color(if deleted { pal.document_muted } else { pal.document_link })
                    .when(deleted, |d| d.line_through())
                    .child(::ui::Icon::new(file_icon(&shown)).size_px(px(13.)).color(if deleted { pal.document_muted } else { pal.document_link }))
                    // In its own box, so the name (not the row) is what shrinks and takes the ellipsis.
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().child(name))
                    .when(!deleted, |d| d.cursor_pointer().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_path(&open, cx))));
                let name_el = if deleted { name_el.into_any_element() } else { name_el.context_menu(self.file_menu(&shown, cx)).into_any_element() };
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
                        .when_some(label, |d, label| d.child(div().text_size(px(11.)).text_color(pal.document_muted).child(label)))
                        .when(file.added > 0 || file.removed > 0, |d| d.child(stat(file.added, file.removed))),
                );
            }
        }
        card = card.child(body);
        card.into_any_element()
    }
}

/// `.chat-turn-header`.
fn turn_header(pal: ::ui::Colors) -> Div {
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
        .text_color(pal.document_muted)
        .font_family(::ui::FONT)
}

/// `.chat-work-diff`: a unified diff, added lines green, removed red.
fn diff_view(id: String, diff: &str, pal: ::ui::Colors) -> AnyElement {
    let mut lines = div().flex().flex_col();
    for line in clipped(diff).lines() {
        let color = if line.starts_with('+') && !line.starts_with("+++") {
            pal.success
        } else if line.starts_with('-') && !line.starts_with("---") {
            pal.danger
        } else {
            pal.document_foreground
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
        .bg(pal.document_code)
        .border_1()
        .border_color(pal.border)
        .font_family("Menlo")
        .text_size(px(12.))
        .line_height(px(18.))
        .child(lines)
        .into_any_element()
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
