//! The timeline's entries (`src/chat/timeline-rows.ts`, after T3 Code's
//! `MessagesTimeline.logic.ts` `deriveTurnFolds` and the "Working for"
//! header, upstream 5cc99e1, MIT): messages and steps in time order,
//! consecutive steps grouped; a finished turn folds its work, and its
//! replies before the last, behind a "Worked for 2m 19s" row, so the
//! answer stays in view. Also the work rows' helpers from `Timeline.tsx`
//! (`displayCommand`, `pathTitle`, `relativePath`) and the changed files.

use crate::types::*;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// FxHash (rustc's): ids are short strings hashed many times per derivation,
/// where SipHash dominated (a 1,000-turn chat).
#[derive(Default, Clone, Copy)]
pub struct FxHasher(u64);

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        const SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(word)).wrapping_mul(SEED);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

pub type FxBuild = BuildHasherDefault<FxHasher>;
pub type FxMap<K, V> = HashMap<K, V, FxBuild>;

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A message, by id.
    Message(String),
    /// Consecutive steps, by id.
    Work(Vec<String>),
    Fold {
        turn: String,
        label: String,
        expanded: bool,
    },
    /// The live turn's "Working for" header.
    Working,
    /// A compaction, standing on its own as a divider.
    Compaction(String),
    /// The files a finished turn changed, under its answer.
    Changes {
        turn: String,
        files: Vec<ChangedFile>,
    },
    /// A visual an agent showed (`html_render`), by its step's id and the
    /// visual's (`crate::visuals`). It stays in view when its turn folds,
    /// above the reply, as T3 keeps its HTML renders out of folds.
    Visual {
        step: String,
        visual: String,
    },
    /// Proposed task changes (`crate::proposals`), by the id of the latest
    /// step that named the proposal and the proposal's: one card, after it.
    Proposal {
        step: String,
        proposal: String,
    },
    /// A model or effort change, by its step's id (`engine::Switch`): a divider.
    Divider(String),
}

/// A file a turn changed: its last kind of change, and the lines added and
/// removed across its edits.
#[derive(Clone, Debug, PartialEq)]
pub struct ChangedFile {
    pub path: String,
    pub kind: FileChangeKind,
    pub moved_to: Option<String>,
    pub added: usize,
    pub removed: usize,
    pub diffs: Vec<String>,
}

/// T3's `formatDuration`: 634ms, 1.2s, 12s, 2m 19s, 1h 4m.
pub fn format_duration(ms: i64) -> String {
    if ms < 0 {
        return "0ms".into();
    }
    if ms < 1_000 {
        return format!("{}ms", ms.max(1));
    }
    if ms < 10_000 {
        let tenths = ((ms + 50) / 100) as f64 / 10.;
        return if tenths >= 10. { "10s".into() } else { format!("{tenths:.1}s") };
    }
    if ms < 60_000 {
        return format!("{}s", (ms + 500) / 1_000);
    }
    let total = (ms + 500) / 1_000;
    let (hours, minutes, seconds) = (total / 3_600, (total % 3_600) / 60, total % 60);
    [(hours, "h"), (minutes, "m"), (seconds, "s")]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| format!("{n}{unit}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lines a unified diff adds and removes (its `+++`/`---` headers aside).
pub fn diff_stat(diff: Option<&str>) -> (usize, usize) {
    let (mut added, mut removed) = (0, 0);
    for line in diff.unwrap_or("").split('\n') {
        if line.starts_with('+') && !line.starts_with("+++") {
            added += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            removed += 1;
        }
    }
    (added, removed)
}

/// The files these steps changed, once each in the order first changed,
/// with their edits' lines summed.
pub fn changed_files<'a>(activities: impl IntoIterator<Item = &'a ChatActivity>) -> Vec<ChangedFile> {
    let mut files: Vec<ChangedFile> = Vec::new();
    for activity in activities {
        if activity.kind != ActivityKind::FileChange || activity.status != ActivityStatus::Completed {
            continue;
        }
        for file in activity.files.iter().flatten() {
            let (added, removed) = diff_stat(file.diff.as_deref());
            match files.iter_mut().find(|f| f.path == file.path) {
                Some(known) => {
                    known.kind = if known.kind == FileChangeKind::Add && file.kind != FileChangeKind::Delete {
                        FileChangeKind::Add
                    } else {
                        file.kind
                    };
                    known.added += added;
                    known.removed += removed;
                    known.diffs.extend(file.diff.clone());
                    if file.moved_to.is_some() {
                        known.moved_to = file.moved_to.clone();
                    }
                }
                None => files.push(ChangedFile {
                    path: file.path.clone(),
                    kind: file.kind,
                    moved_to: file.moved_to.clone(),
                    added,
                    removed,
                    diffs: file.diff.clone().into_iter().collect(),
                }),
            }
        }
    }
    files
}

enum Item<'a> {
    Message(&'a ChatMessage),
    Activity(&'a ChatActivity),
}

impl Item<'_> {
    fn at(&self) -> Millis {
        match self {
            Item::Message(m) => m.created_at,
            Item::Activity(a) => a.created_at,
        }
    }

    fn activity(&self) -> Option<&ChatActivity> {
        match self {
            Item::Activity(a) => Some(a),
            Item::Message(_) => None,
        }
    }

    fn reasoning(&self) -> bool {
        self.activity().is_some_and(|a| a.kind == ActivityKind::Reasoning)
    }

    /// Compaction and other notices stand on their own.
    fn notice(&self) -> bool {
        self.activity().is_some_and(|a| matches!(a.kind, ActivityKind::Notice | ActivityKind::Compaction))
    }

    fn compaction(&self) -> bool {
        self.activity().is_some_and(|a| a.kind == ActivityKind::Compaction)
    }

    fn failed(&self) -> bool {
        self.activity()
            .is_some_and(|a| a.kind == ActivityKind::Error || matches!(a.status, ActivityStatus::Failed | ActivityStatus::Declined))
    }
}

/// The id prefix of a reply that is a picture the agent generated (Codex's
/// `imageGeneration`, `chat_runtime::codex::GENERATED_IMAGE` as a message id).
pub const GENERATED_PICTURE: &str = "assistant:generated-image:";

/// `timelineEntries`: messages and steps in time order, consecutive steps
/// forming one work group. Finished turns fold unless their id is in
/// `expanded`; a running chat gets a "Working" header after its last message
/// from you.
pub fn timeline_entries(record: &ThreadRecord, expanded: &HashSet<String>) -> Vec<Entry> {
    let mut items: Vec<Item> =
        record.messages.iter().map(|m| Item::Message(m)).chain(record.activities.iter().map(|a| Item::Activity(a))).collect();
    items.sort_by_key(Item::at);
    // By item index: hidden in a closed fold, a fold's row before it, changed files after it.
    let mut hidden = vec![false; items.len()];
    let mut folds: Vec<Option<Entry>> = vec![None; items.len()];
    let live = record.meta.status.busy();
    // Each turn's replies and steps, in time order.
    let mut by_turn: FxMap<&str, Vec<usize>> = FxMap::default();
    for (index, item) in items.iter().enumerate() {
        let turn = match item {
            Item::Message(m) if m.role == Role::Assistant => m.turn_id.as_deref(),
            Item::Message(_) => None,
            Item::Activity(a) => a.turn_id.as_deref(),
        };
        if let Some(turn) = turn {
            by_turn.entry(turn).or_default().push(index);
        }
    }
    // Messages you steered each turn with, in time order (by item index).
    let mut steers: FxMap<&str, Vec<usize>> = FxMap::default();
    for (index, item) in items.iter().enumerate() {
        if let Item::Message(m) = item
            && m.role == Role::User
            && m.steer == Some(true)
            && let Some(turn) = m.turn_id.as_deref()
        {
            steers.entry(turn).or_default().push(index);
        }
    }
    let empty = Vec::new();
    for (index, turn) in record.turns.iter().enumerate() {
        if turn.state == TurnState::Running || (live && index + 1 == record.turns.len()) {
            continue;
        }
        let indices = by_turn.get(turn.id.as_str()).unwrap_or(&empty);
        let group: Vec<&Item> = indices.iter().map(|&i| &items[i]).collect();
        if group.is_empty() {
            continue;
        }
        if group.iter().any(|item| matches!(item, Item::Message(m) if m.is_streaming())) {
            continue;
        }
        let terminal = group.iter().rposition(|item| matches!(item, Item::Message(m) if !m.text.trim().is_empty()));
        let end = terminal.unwrap_or(group.len());
        // One ordinary step after the answer joins the fold; more, or a failure, stay below it.
        let trailing: Vec<usize> = (0..group.len()).filter(|&i| i > end && !group[i].reasoning()).collect();
        let folded = |i: usize| {
            let item = group[i];
            if Some(i) == terminal || item.activity().is_some_and(|a| a.kind == ActivityKind::Error) || item.compaction() {
                return false;
            }
            // A picture the agent made stays in view, as a visual does.
            if matches!(item, Item::Message(m) if m.id.starts_with(GENERATED_PICTURE)) {
                return false;
            }
            i < end || item.reasoning() || (trailing.len() == 1 && trailing[0] == i && !item.failed())
        };
        // A steer splits the turn (T3): the work before it folds behind
        // "Worked for" (the whole turn's time); the work after each steer
        // folds behind its own "Continued for", below the steer, so the
        // message stays where it was sent.
        let turn_steers = steers.get(turn.id.as_str()).unwrap_or(&empty);
        let mut starts: Vec<(usize, Option<usize>)> = vec![(0, None)];
        for &steer in turn_steers {
            let start = indices.iter().position(|&i| i > steer).unwrap_or(group.len());
            // Back-to-back steers split once, after the last of them.
            if starts.last().is_some_and(|(at, s)| *at == start && s.is_some()) {
                starts.pop();
            }
            starts.push((start, Some(steer)));
        }
        let last = group.last().expect("a fold has items");
        let ended = turn.completed_at.unwrap_or_else(|| last.activity().map(|a| a.updated_at).unwrap_or_else(|| last.at()));
        for (segment, &(start, steer)) in starts.iter().enumerate() {
            let stop = starts.get(segment + 1).map(|(at, _)| *at).unwrap_or(group.len());
            let fold: Vec<usize> = (start..stop).filter(|&i| folded(i)).collect();
            // Thinking or a compaction alone isn't worth a fold: it would hide nothing else.
            if !fold.iter().any(|&i| !group[i].reasoning() && !group[i].notice()) {
                continue;
            }
            let (key, label) = match steer {
                None => {
                    let duration = format_duration(ended - turn.started_at);
                    let label = if turn.state == TurnState::Interrupted {
                        format!("You stopped after {duration}")
                    } else {
                        format!("Worked for {duration}")
                    };
                    (turn.id.clone(), label)
                }
                Some(steer) => {
                    let id = match items[steer] {
                        Item::Message(m) => m.id.as_str(),
                        Item::Activity(a) => a.id.as_str(),
                    };
                    let segment_end = (start..stop)
                        .map(|i| group[i].activity().map(|a| a.updated_at).unwrap_or_else(|| group[i].at()))
                        .max()
                        .unwrap_or(items[steer].at());
                    (format!("{}:steer:{id}", turn.id), format!("Continued for {}", format_duration(segment_end - items[steer].at())))
                }
            };
            let open = expanded.contains(&key);
            folds[indices[fold[0]]] = Some(Entry::Fold { turn: key, label, expanded: open });
            if !open {
                for &i in &fold {
                    hidden[indices[i]] = true;
                }
            }
        }
    }
    // A compaction running owns the Working row ("Compacting for 12s") at the
    // end, and its divider shows once it ends (T3 0345e852e, 3ef161007).
    let compacting = live && record.running_turn().is_some_and(ChatTurn::is_compaction);
    let last_user =
        if live && !compacting { items.iter().rposition(|item| matches!(item, Item::Message(m) if m.role == Role::User)) } else { None };
    // Each finished turn's changed files follow its answer (its last reply), or its last step when it has none.
    let mut changes: Vec<Option<Entry>> = vec![None; items.len()];
    for turn in &record.turns {
        if turn.state == TurnState::Running {
            continue;
        }
        let group = by_turn.get(turn.id.as_str()).unwrap_or(&empty);
        if !group.iter().any(|&i| items[i].activity().is_some_and(|a| a.kind == ActivityKind::FileChange)) {
            continue;
        }
        let files = changed_files(group.iter().filter_map(|&i| items[i].activity()));
        if files.is_empty() {
            continue;
        }
        let answer = group.iter().rev().find(|&&i| matches!(items[i], Item::Message(m) if !m.text.trim().is_empty())).copied();
        let last = answer.or_else(|| group.iter().rev().find(|&&i| items[i].activity().is_some()).copied());
        if let Some(last) = last {
            changes[last] = Some(Entry::Changes { turn: turn.id.clone(), files });
        }
    }
    // Each proposal's card goes after the latest step that named it.
    let mut proposal_at: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (index, item) in items.iter().enumerate() {
        if let Item::Activity(a) = item
            && let Some(id) = crate::proposals::of_activity(a)
        {
            proposal_at.insert(id, index);
        }
    }
    let mut entries: Vec<Entry> = Vec::new();
    if live && last_user.is_none() && !compacting {
        entries.push(Entry::Working);
    }
    for (index, item) in items.iter().enumerate() {
        if let Some(fold) = folds[index].take() {
            entries.push(fold);
        }
        if !hidden[index] {
            match item {
                Item::Message(m) => entries.push(Entry::Message(m.id.clone())),
                Item::Activity(a) if a.kind == ActivityKind::Compaction && compacting && a.status == ActivityStatus::Running => {}
                Item::Activity(a) if a.kind == ActivityKind::Compaction => entries.push(Entry::Compaction(a.id.clone())),
                // A change that came back to where it started leaves nothing.
                Item::Activity(a) if crate::engine::Switch::of(a).is_some() => {
                    if crate::engine::Switch::of(a).is_some_and(|s| !s.unchanged()) {
                        entries.push(Entry::Divider(a.id.clone()));
                    }
                }
                Item::Activity(a) => match entries.last_mut() {
                    Some(Entry::Work(ids)) => ids.push(a.id.clone()),
                    _ => entries.push(Entry::Work(vec![a.id.clone()])),
                },
            }
        }
        if let Item::Activity(a) = item
            && let Some(visual) = crate::visuals::of_activity(a)
        {
            entries.push(Entry::Visual { step: a.id.clone(), visual: visual.to_owned() });
        }
        if let Item::Activity(a) = item
            && let Some(id) = crate::proposals::of_activity(a)
            && proposal_at.get(id) == Some(&index)
        {
            entries.push(Entry::Proposal { step: a.id.clone(), proposal: id.to_owned() });
        }
        if let Some(change) = changes[index].take() {
            entries.push(change);
        }
        if Some(index) == last_user {
            entries.push(Entry::Working);
        }
    }
    if compacting {
        entries.push(Entry::Working);
    }
    entries
}

/// `displayCommand`: Codex wraps commands as `/bin/zsh -lc '…'`; the command itself.
pub fn display_command(command: &str) -> String {
    let mut rest = command;
    for shell in ["/bin/zsh -lc ", "/bin/bash -lc ", "/bin/sh -lc "] {
        if let Some(stripped) = command.strip_prefix(shell) {
            rest = stripped;
            break;
        }
    }
    for quote in ['\'', '"'] {
        if rest.len() >= 2 && rest.starts_with(quote) && rest.ends_with(quote) {
            return rest[1..rest.len() - 1].to_owned();
        }
    }
    rest.to_owned()
}

/// A step's detail as one line for its row: its first line with text,
/// trimmed, and `…` when more follows (a heredoc's script, a multi-line
/// command). The row opens to show it whole.
pub fn one_line(text: &str) -> String {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or("").to_owned();
    if lines.next().is_some() { format!("{first} …") } else { first }
}

/// `relativePath`: a vault path for display and opening, vault-relative inside the vault.
pub fn relative_path(vault: &str, file: &str) -> String {
    let vault = vault.trim_end_matches('/');
    if vault.is_empty() {
        return file.to_owned();
    }
    let within = |root: &str, path: &str| path.strip_prefix(root).and_then(|rest| rest.strip_prefix('/')).map(str::to_owned);
    // macOS's /var, /tmp and /etc are links into /private, and an agent may
    // report either spelling of a file in a vault there.
    within(vault, file).or_else(|| within(unprivate(vault), unprivate(file))).unwrap_or_else(|| file.to_owned())
}

fn unprivate(path: &str) -> &str {
    path.strip_prefix("/private").filter(|rest| rest.starts_with('/')).unwrap_or(path)
}

#[cfg(test)]
#[test]
fn relative_path_sees_through_private() {
    assert_eq!(relative_path("/var/folders/x/Vault", "/private/var/folders/x/Vault/Ideas/Videos.md"), "Ideas/Videos.md");
    assert_eq!(relative_path("/private/tmp/Vault", "/tmp/Vault/a.md"), "a.md");
    assert_eq!(relative_path("/Users/me/Vault", "/Users/me/Vault/a.md"), "a.md");
    assert_eq!(relative_path("/Users/me/Vault", "/Users/me/Other/a.md"), "/Users/me/Other/a.md");
    assert_eq!(relative_path("/privatefoo", "/privatefoo/a.md"), "a.md");
}

/// A path without a file extension of one to six letters or digits is a folder.
pub fn is_folder(file: &str) -> bool {
    let name = file.split('/').filter(|s| !s.is_empty()).next_back().unwrap_or("");
    match name.rsplit_once('.') {
        Some((_, extension)) => !(1..=6).contains(&extension.len()) || !extension.chars().all(|c| c.is_ascii_alphanumeric()),
        None => true,
    }
}

/// `pathTitle`: a step's title beside its file chips: "Read" when the title
/// only names those files, "Searched for “x” in" for a search; anything
/// else keeps its own words.
pub fn path_title(title: &str, paths: &[String]) -> String {
    let names: Vec<&str> = paths.iter().map(|file| file.split('/').filter(|s| !s.is_empty()).next_back().unwrap_or(file)).collect();
    fn word(title: &str, verbs: &[&'static str]) -> Option<&'static str> {
        verbs
            .iter()
            .find(|verb| {
                title.strip_prefix(**verb).is_some_and(|rest| rest.chars().next().is_none_or(|c| !c.is_alphanumeric() && c != '_'))
            })
            .copied()
    }
    if let Some(verb) = word(title, &["Reading", "Read", "Listing", "Listed"]) {
        let mut rest = title[verb.len()..].trim();
        if let Some(at) = rest.rfind(" and ")
            && rest[at + 5..].strip_suffix(" more").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        {
            rest = &rest[..at];
        }
        let parts: Vec<&str> = rest.split(", ").filter(|s| !s.is_empty()).collect();
        let named = |name: &str| {
            names.contains(&name)
                || names.iter().any(|file| file.strip_suffix(".md").or_else(|| file.strip_suffix(".MD")).unwrap_or(file) == name)
        };
        if !parts.is_empty() && parts.iter().all(|p| named(p)) {
            return verb.to_owned();
        }
    }
    if word(title, &["Searched", "Searching", "Found", "Finding"]).is_some() {
        return format!("{title} in");
    }
    title.to_owned()
}

/// What a step did, for its icon and its group's summary (T3 Code's
/// `toolGroupAction`, upstream 67eebaca2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StepClass {
    Read,
    Edit,
    Command,
    WebSearch,
    CodeSearch,
    /// A tool from an MCP server or an app.
    Tool,
    Reasoning,
    Other,
}

/// A step's [`StepClass`]: by kind, and for tools by what the title says
/// they did ("Read …", "Searched for …").
pub fn step_class(activity: &ChatActivity) -> StepClass {
    let title = activity.title.trim_start();
    let starts = |words: &[&str]| words.iter().any(|w| title.starts_with(w));
    match activity.kind {
        // Codex names the commands it reads or searches with ("Read Garden.md").
        ActivityKind::Command if starts(&["Read", "Listed"]) => StepClass::Read,
        ActivityKind::Command if starts(&["Searched"]) => StepClass::CodeSearch,
        ActivityKind::Command => StepClass::Command,
        ActivityKind::FileChange => StepClass::Edit,
        ActivityKind::WebSearch => StepClass::WebSearch,
        ActivityKind::Reasoning => StepClass::Reasoning,
        ActivityKind::Tool if starts(&["Read", "Listed", "Opened", "Viewed"]) => StepClass::Read,
        ActivityKind::Tool if starts(&["Searched", "Grep", "Glob", "Found"]) => StepClass::CodeSearch,
        ActivityKind::Tool if starts(&["Edited", "Wrote", "Created", "Changed", "Updated"]) => StepClass::Edit,
        ActivityKind::Tool => StepClass::Tool,
        ActivityKind::Plan | ActivityKind::Error | ActivityKind::Notice | ActivityKind::Compaction => StepClass::Other,
    }
}

/// A finished group of steps in a sentence (T3's `summarizeToolGroup`):
/// "Read 5 files and ran 2 commands"; at most two kinds of action, the
/// rest "performed N other actions"; thinking alone is "Thought (×3)".
/// Also the kind whose icon the summary takes, and whether a step failed.
pub fn summarize_steps(steps: &[&ChatActivity]) -> (String, StepClass, bool) {
    let failed =
        steps.iter().any(|a| a.kind == ActivityKind::Error || matches!(a.status, ActivityStatus::Failed | ActivityStatus::Declined));
    let tools: Vec<&ChatActivity> = steps.iter().copied().filter(|a| a.kind != ActivityKind::Reasoning).collect();
    if tools.is_empty() {
        let label = if steps.len() == 1 { "Thought".to_owned() } else { format!("Thought (×{})", steps.len()) };
        return (label, StepClass::Reasoning, false);
    }
    // Each kind of action in the order it first came, with its steps.
    let mut groups: Vec<(StepClass, Vec<&ChatActivity>)> = Vec::new();
    for step in &tools {
        let class = step_class(step);
        match groups.iter_mut().find(|(c, _)| *c == class) {
            Some((_, list)) => list.push(step),
            None => groups.push((class, vec![step])),
        }
    }
    let priority = |class: StepClass| match class {
        StepClass::Command | StepClass::Edit => 0,
        StepClass::Tool | StepClass::Other => 2,
        _ => 1,
    };
    let mut chosen: Vec<usize> = (0..groups.len()).collect();
    chosen.sort_by_key(|&i| (priority(groups[i].0), i));
    chosen.truncate(2);
    chosen.sort();
    let plural = |n: usize, one: &str, many: &str| if n == 1 { one.to_owned() } else { many.to_owned() };
    let mut labels: Vec<String> = chosen
        .iter()
        .map(|&i| {
            let (class, list) = &groups[i];
            let n = list.len();
            match class {
                StepClass::Read => format!("Read {n} {}", plural(n, "file", "files")),
                StepClass::Edit => {
                    // Files changed, each once, and edits that name none.
                    let mut files: HashSet<&str> = HashSet::new();
                    let mut bare = 0;
                    for step in list {
                        match step.files.as_ref().filter(|f| !f.is_empty()) {
                            Some(changed) => files.extend(changed.iter().map(|f| f.path.as_str())),
                            None => bare += 1,
                        }
                    }
                    let n = files.len() + bare;
                    format!("Changed {n} {}", plural(n, "file", "files"))
                }
                StepClass::Command => format!("Ran {n} {}", plural(n, "command", "commands")),
                StepClass::WebSearch => format!("Searched the web {n} {}", plural(n, "time", "times")),
                StepClass::CodeSearch => format!("Searched code {n} {}", plural(n, "time", "times")),
                StepClass::Tool => format!("Used {n} {}", plural(n, "tool", "tools")),
                StepClass::Reasoning | StepClass::Other => format!("Received {n} {}", plural(n, "update", "updates")),
            }
        })
        .collect();
    let covered: usize = chosen.iter().map(|&i| groups[i].1.len()).sum();
    let rest = tools.len() - covered;
    if rest > 0 {
        labels.push(format!("Performed {rest} other {}", plural(rest, "action", "actions")));
    }
    let lower = |label: &str| {
        let mut chars = label.chars();
        chars.next().map(|c| c.to_lowercase().chain(chars).collect::<String>()).unwrap_or_default()
    };
    let words: Vec<String> = labels.iter().enumerate().map(|(i, l)| if i == 0 { l.clone() } else { lower(l) }).collect();
    let summary = if words.len() < 3 {
        words.join(" and ")
    } else {
        format!("{}, and {}", words[..words.len() - 1].join(", "), words[words.len() - 1])
    };
    (summary, groups[chosen[0]].0, failed)
}

/// A thought's first line as words (its Markdown marks dropped), for a
/// reasoning step's row (T3 shows the thought's first line).
pub fn thought_line(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = line.trim_start_matches('#').trim().replace("**", "").replace("__", "").replace('`', "");
    let line = line.trim().trim_end_matches(':').trim().to_owned();
    (!line.is_empty()).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn message(id: &str, role: Role, text: &str, created_at: Millis, turn: Option<&str>) -> Arc<ChatMessage> {
        Arc::new(ChatMessage {
            id: id.into(),
            role,
            text: text.into(),
            created_at,
            turn_id: turn.map(Into::into),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        })
    }

    fn activity(id: &str, created_at: Millis) -> ChatActivity {
        ChatActivity {
            id: id.into(),
            turn_id: Some("t".into()),
            kind: ActivityKind::Command,
            status: ActivityStatus::Completed,
            title: id.into(),
            detail: None,
            output: None,
            exit_code: None,
            files: None,
            created_at,
            updated_at: created_at,
            paths: None,
            tokens_before: None,
            tokens_after: None,
            site: None,
        }
    }

    fn thread(activities: Vec<ChatActivity>, state: TurnState, status: ThreadStatus) -> ThreadRecord {
        let mut meta: ThreadMeta = serde_json::from_value(serde_json::json!({ "id": "x", "vault": "/v", "title": "T", "createdAt": 1, "updatedAt": 1, "settings": { "mode": "approval-required" }, "status": "idle" })).unwrap();
        meta.status = status;
        ThreadRecord {
            meta,
            messages: vec![
                message("u", Role::User, "q", 1_000, None),
                message("c", Role::Assistant, "Looking.", 2_000, Some("t")),
                message("r", Role::Assistant, "Answer", 9_000, Some("t")),
            ],
            activities: activities.into_iter().map(Arc::new).collect(),
            turns: vec![ChatTurn {
                id: "t".into(),
                started_at: 1_000,
                completed_at: Some(140_000),
                state,
                error: None,
                kind: None,
                anchor: None,
            }],
        }
    }

    fn shape(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e {
                Entry::Work(ids) => format!("work:{}", ids.join(",")),
                Entry::Message(id) => id.clone(),
                Entry::Fold { label, expanded, .. } => format!("fold:{label}{}", if *expanded { " (open)" } else { "" }),
                Entry::Working => "working".into(),
                Entry::Compaction(_) => "compaction".into(),
                Entry::Changes { .. } => "changes".into(),
                Entry::Visual { visual, .. } => format!("visual:{visual}"),
                Entry::Proposal { proposal, .. } => format!("proposal:{proposal}"),
                Entry::Divider(id) => format!("divider:{id}"),
            })
            .collect()
    }

    fn entries(record: &ThreadRecord) -> Vec<String> {
        shape(&timeline_entries(record, &HashSet::new()))
    }

    fn with(id: &str, at: Millis, f: impl FnOnce(&mut ChatActivity)) -> ChatActivity {
        let mut a = activity(id, at);
        f(&mut a);
        a
    }

    #[test]
    fn folds_work_and_earlier_replies_behind_worked_for() {
        let done = |a| thread(a, TurnState::Completed, ThreadStatus::Idle);
        assert_eq!(entries(&done(vec![activity("a", 3_000), activity("b", 4_000)])), ["u", "fold:Worked for 2m 19s", "r"]);
        let open: HashSet<String> = ["t".to_owned()].into();
        assert_eq!(
            shape(&timeline_entries(&done(vec![activity("a", 3_000)]), &open)),
            ["u", "fold:Worked for 2m 19s (open)", "c", "work:a", "r"]
        );
        assert_eq!(
            entries(&thread(vec![activity("a", 3_000)], TurnState::Interrupted, ThreadStatus::Idle))[1],
            "fold:You stopped after 2m 19s"
        );
    }

    #[test]
    fn folds_one_step_after_the_answer_but_not_several_a_failure_or_an_error() {
        let done = |a| thread(a, TurnState::Completed, ThreadStatus::Idle);
        assert_eq!(entries(&done(vec![activity("a", 3_000), activity("z", 10_000)])), ["u", "fold:Worked for 2m 19s", "r"]);
        assert_eq!(
            entries(&done(vec![activity("a", 3_000), activity("y", 10_000), activity("z", 11_000)])),
            ["u", "fold:Worked for 2m 19s", "r", "work:y,z"]
        );
        assert_eq!(
            entries(&done(vec![activity("a", 3_000), with("z", 10_000, |a| a.status = ActivityStatus::Failed)])),
            ["u", "fold:Worked for 2m 19s", "r", "work:z"]
        );
        assert_eq!(
            entries(&done(vec![with("e", 3_000, |a| a.kind = ActivityKind::Error)])),
            ["u", "fold:Worked for 2m 19s", "work:e", "r"]
        );
    }

    #[test]
    fn a_steer_stays_where_it_was_sent_and_the_work_after_it_folds_below_it() {
        let mut record = thread(vec![activity("a", 3_000), activity("b", 6_000)], TurnState::Completed, ThreadStatus::Idle);
        let steer = Arc::new(ChatMessage {
            steer: Some(true),
            turn_id: Some("t".into()),
            ..(*message("s", Role::User, "Shorter", 5_000, None)).clone()
        });
        record.messages.push(steer);
        assert_eq!(entries(&record), ["u", "fold:Worked for 2m 19s", "s", "fold:Continued for 4.0s", "r"]);
        let open: HashSet<String> = ["t:steer:s".to_owned()].into();
        assert_eq!(
            shape(&timeline_entries(&record, &open)),
            ["u", "fold:Worked for 2m 19s", "s", "fold:Continued for 4.0s (open)", "work:b", "r"]
        );
        // Nothing worked on after the steer but the answer: no second fold.
        record.activities.retain(|a| a.id != "b");
        assert_eq!(entries(&record), ["u", "fold:Worked for 2m 19s", "s", "r"]);
    }

    #[test]
    fn a_generated_picture_stays_in_view_when_its_turn_folds() {
        let mut record = thread(vec![activity("a", 3_000)], TurnState::Completed, ThreadStatus::Idle);
        record.messages.insert(2, message("assistant:generated-image:img1", Role::Assistant, "![Fox](<fox.png>)", 4_000, Some("t")));
        assert_eq!(entries(&record), ["u", "fold:Worked for 2m 19s", "assistant:generated-image:img1", "r"]);
    }

    #[test]
    fn a_visual_stays_in_view_above_the_answer_when_its_turn_folds() {
        let shown = |at| {
            with("v", at, |a| {
                a.kind = ActivityKind::Tool;
                a.output = Some(crate::visuals::marker("abc"));
            })
        };
        let done = |a| thread(a, TurnState::Completed, ThreadStatus::Idle);
        assert_eq!(entries(&done(vec![activity("a", 3_000), shown(4_000)])), ["u", "fold:Worked for 2m 19s", "visual:abc", "r"]);
        let open: HashSet<String> = ["t".to_owned()].into();
        assert_eq!(
            shape(&timeline_entries(&done(vec![activity("a", 3_000), shown(4_000)]), &open)),
            ["u", "fold:Worked for 2m 19s (open)", "c", "work:a,v", "visual:abc", "r"]
        );
        // Still running: no visual yet.
        let running = with("v", 4_000, |a| {
            a.kind = ActivityKind::Tool;
            a.status = ActivityStatus::Running;
        });
        assert_eq!(entries(&done(vec![running])), ["u", "fold:Worked for 2m 19s", "r"]);
    }

    #[test]
    fn a_proposal_shows_once_after_its_latest_step() {
        let proposed = |id: &'static str, at| {
            with(id, at, |a| {
                a.kind = ActivityKind::Tool;
                a.output = Some(format!("Proposed #1.\n{}", crate::proposals::marker("p-1")));
            })
        };
        let done = |a| thread(a, TurnState::Completed, ThreadStatus::Idle);
        assert_eq!(entries(&done(vec![proposed("m", 3_000), proposed("n", 4_000)])), ["u", "fold:Worked for 2m 19s", "proposal:p-1", "r"]);
        let open: HashSet<String> = ["t".to_owned()].into();
        assert_eq!(
            shape(&timeline_entries(&done(vec![proposed("m", 3_000), proposed("n", 4_000)]), &open)),
            ["u", "fold:Worked for 2m 19s (open)", "c", "work:m,n", "proposal:p-1", "r"]
        );
    }

    #[test]
    fn a_running_turn_stays_open_under_working() {
        assert_eq!(
            entries(&thread(vec![activity("a", 3_000)], TurnState::Running, ThreadStatus::Running)),
            ["u", "working", "c", "work:a", "r"]
        );
    }

    #[test]
    fn thinking_alone_is_not_folded() {
        let mut lone = thread(vec![with("think", 3_000, |a| a.kind = ActivityKind::Reasoning)], TurnState::Completed, ThreadStatus::Idle);
        lone.messages.retain(|m| m.id != "c");
        assert_eq!(entries(&lone), ["u", "work:think", "r"]);
    }

    #[test]
    fn changed_files_follow_the_answer_and_compaction_stands_alone() {
        assert_eq!(diff_stat(Some("@@\n-a\n+b\n+c\n--- x\n+++ y")), (2, 1));
        let change =
            |path: &str, kind, diff: Option<&str>| FileChange { path: path.into(), kind, moved_to: None, diff: diff.map(Into::into) };
        let files = changed_files(&[
            with("1", 1, |a| {
                a.kind = ActivityKind::FileChange;
                a.files = Some(vec![change("a.md", FileChangeKind::Add, Some("+x"))]);
            }),
            with("2", 2, |a| {
                a.kind = ActivityKind::FileChange;
                a.files = Some(vec![change("a.md", FileChangeKind::Update, Some("-x\n+y")), change("b.md", FileChangeKind::Delete, None)]);
            }),
            with("3", 3, |a| {
                a.kind = ActivityKind::FileChange;
                a.status = ActivityStatus::Declined;
                a.files = Some(vec![change("c.md", FileChangeKind::Update, Some("+z"))]);
            }),
        ]);
        assert_eq!(
            files.iter().map(|f| (f.path.as_str(), f.kind, f.added, f.removed)).collect::<Vec<_>>(),
            [("a.md", FileChangeKind::Add, 2, 1), ("b.md", FileChangeKind::Delete, 0, 0)]
        );
        let mut record = thread(Vec::new(), TurnState::Completed, ThreadStatus::Idle);
        record.messages = vec![message("u", Role::User, "Edit it", 1, None), message("a", Role::Assistant, "Done.", 8, Some("t1"))];
        record.turns = vec![
            ChatTurn {
                id: "t1".into(),
                started_at: 1,
                completed_at: Some(9),
                state: TurnState::Completed,
                error: None,
                kind: None,
                anchor: None,
            },
            ChatTurn {
                id: "t2".into(),
                started_at: 10,
                completed_at: Some(12),
                state: TurnState::Completed,
                error: None,
                kind: Some(TurnKind::Compaction),
                anchor: None,
            },
        ];
        record.activities = vec![
            Arc::new(with("e", 3, |a| {
                a.kind = ActivityKind::FileChange;
                a.turn_id = Some("t1".into());
                a.files = Some(vec![change("a.md", FileChangeKind::Update, Some("+x"))]);
            })),
            Arc::new(with("k", 11, |a| {
                a.kind = ActivityKind::Compaction;
                a.turn_id = Some("t2".into());
            })),
        ];
        assert_eq!(entries(&record), ["u", "fold:Worked for 8ms", "a", "changes", "compaction"]);
        // While it runs, one "Compacting for" row at the end stands in for its divider.
        record.meta.status = ThreadStatus::Running;
        record.turns[1].state = TurnState::Running;
        record.turns[1].completed_at = None;
        record.turns[1].kind = Some(TurnKind::CacheCompaction);
        Arc::make_mut(&mut record.activities[1]).status = ActivityStatus::Running;
        assert_eq!(entries(&record), ["u", "fold:Worked for 8ms", "a", "changes", "working"]);
    }

    /// A 1,000-turn chat (seven steps and two replies a turn), timed.
    #[test]
    fn a_thousand_turns() {
        let mut record = thread(Vec::new(), TurnState::Completed, ThreadStatus::Idle);
        record.messages.clear();
        record.turns.clear();
        for n in 0..1000i64 {
            let at = n * 60_000;
            let turn = format!("turn-{n}");
            record.messages.push(message(&format!("u-{n}"), Role::User, "Question", at, None));
            for k in 0..7 {
                record.activities.push(Arc::new(with(&format!("a-{n}-{k}"), at + 1000 + k * 100, |a| a.turn_id = Some(turn.clone()))));
            }
            record.messages.push(message(&format!("a-{n}"), Role::Assistant, "Reply", at + 500, Some(&turn)));
            record.messages.push(message(&format!("b-{n}"), Role::Assistant, "Reply", at + 3000, Some(&turn)));
            record.turns.push(ChatTurn {
                id: turn,
                started_at: at,
                completed_at: Some(at + 4000),
                state: TurnState::Completed,
                error: None,
                kind: None,
                anchor: None,
            });
        }
        let mut best = std::time::Duration::MAX;
        let mut entries = Vec::new();
        for _ in 0..10 {
            let started = std::time::Instant::now();
            entries = timeline_entries(&record, &HashSet::new());
            best = best.min(started.elapsed());
        }
        eprintln!("timeline_entries: best {best:?} for {} entries", entries.len());
        assert_eq!(entries.len(), 3000);
    }

    #[test]
    fn durations_titles_and_commands() {
        assert_eq!(format_duration(634), "634ms");
        assert_eq!(format_duration(1_000), "1.0s");
        assert_eq!(format_duration(9_960), "10s");
        assert_eq!(format_duration(12_400), "12s");
        assert_eq!(format_duration(139_000), "2m 19s");
        assert_eq!(format_duration(3_600_000 + 4_000), "1h 4s");
        let paths = |p: &[&str]| p.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(path_title("Read Welcome.md, Garden.md", &paths(&["Welcome.md", "Ideas/Garden.md"])), "Read");
        assert_eq!(path_title("Read Welcome.md", &paths(&["/v/Welcome.md"])), "Read");
        assert_eq!(path_title("Listed Ideas", &paths(&["Ideas"])), "Listed");
        assert_eq!(path_title("Searched for “garden”", &paths(&["Ideas"])), "Searched for “garden” in");
        assert_eq!(path_title("Read Deep Work, chapter 5", &paths(&["Books/Deep Work.epub"])), "Read Deep Work, chapter 5");
        assert_eq!(path_title("Read Garden and 2 more", &paths(&["Garden.md", "a.md", "b.md"])), "Read");
        assert_eq!(display_command("/bin/zsh -lc 'ls Ideas'"), "ls Ideas");
        assert_eq!(display_command("git status"), "git status");
        let heredoc = "/bin/zsh -lc 'cd /tmp && cat > q.py <<EOF\nimport json\nprint(1)\nEOF'";
        assert_eq!(one_line(&display_command(heredoc)), "cd /tmp && cat > q.py <<EOF …");
        assert_eq!(one_line("\n  ls Ideas  \n"), "ls Ideas");
        assert_eq!(relative_path("/v", "/v/Ideas/Garden.md"), "Ideas/Garden.md");
        assert_eq!(relative_path("/v", "/elsewhere/x.md"), "/elsewhere/x.md");
        assert!(is_folder("Ideas") && is_folder("/v/Ideas/") && !is_folder("Ideas/Garden.md") && !is_folder("a.epub"));
    }

    #[test]
    fn step_groups_summarize() {
        let step = |kind: ActivityKind, title: &str, status: ActivityStatus| ChatActivity {
            id: title.into(),
            turn_id: None,
            kind,
            status,
            title: title.into(),
            detail: None,
            output: None,
            exit_code: None,
            files: None,
            created_at: 0,
            updated_at: 0,
            paths: None,
            tokens_before: None,
            tokens_after: None,
            site: None,
        };
        let done = ActivityStatus::Completed;
        let steps = [
            step(ActivityKind::Tool, "Read Garden", done),
            step(ActivityKind::Command, "Ran ls", done),
            step(ActivityKind::Tool, "Read Ideas", done),
            step(ActivityKind::Command, "Ran git status", done),
            step(ActivityKind::Reasoning, "Thinking", done),
        ];
        let refs: Vec<&ChatActivity> = steps.iter().collect();
        let (summary, class, failed) = summarize_steps(&refs);
        assert_eq!(summary, "Read 2 files and ran 2 commands");
        assert_eq!((class, failed), (StepClass::Read, false));
        let more = [
            step(ActivityKind::Command, "Ran a", done),
            step(ActivityKind::Tool, "Searched for x", done),
            step(ActivityKind::WebSearch, "w", done),
            step(ActivityKind::Tool, "Notion", ActivityStatus::Failed),
        ];
        let refs: Vec<&ChatActivity> = more.iter().collect();
        assert_eq!(
            summarize_steps(&refs),
            ("Ran 1 command, searched code 1 time, and performed 2 other actions".to_owned(), StepClass::Command, true)
        );
        let thoughts = [step(ActivityKind::Reasoning, "a", done), step(ActivityKind::Reasoning, "b", done)];
        let refs: Vec<&ChatActivity> = thoughts.iter().collect();
        assert_eq!(summarize_steps(&refs).0, "Thought (×2)");
        assert_eq!(thought_line("\n**Planning the reply**\nmore"), Some("Planning the reply".to_owned()));
    }

    #[test]
    fn a_model_switch_is_a_divider_between_turns() {
        let switch = |id: &str, at: Millis, detail: &str| {
            with(id, at, |a| {
                a.turn_id = None;
                a.kind = ActivityKind::Notice;
                a.detail = Some(detail.into());
            })
        };
        let record = thread(
            vec![switch("switch:1", 10_000, "fake-model\t\tfake-large\thigh"), switch("switch:2", 11_000, "a\t\ta\t")],
            TurnState::Completed,
            ThreadStatus::Idle,
        );
        let shown = entries(&record);
        assert!(shown.contains(&"divider:switch:1".to_owned()), "{shown:?}");
        // Changed and changed back: no divider.
        assert!(!shown.iter().any(|e| e.contains("switch:2")), "{shown:?}");
    }
}
