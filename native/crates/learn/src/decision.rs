//! The tutor's decisions (`Decisions.md`) and their Undo
//! (docs/learn-pipeline.md, "Deciding after a quiz"; docs/learn-course-design.md,
//! "Course adjustment"). Macklin, October 29, 2026: changes to the plan are
//! automatic; "each change is logged with its reason and can be undone".
//!
//! **The log** is `Learning/<Lesson>/Decisions.md`, one `##` section per
//! decision, oldest first (as the tutor wrote them by hand before the tool
//! existed, which [`parse`] still reads):
//!
//! ```markdown
//! ## 2026-11-03 18:40 · After [[Quiz Index tensors]] (56%, not passed)
//!
//! - id: d-20261103-184012-1a2b3c
//! - moves: requiz, reorder
//!
//! ### Analysis
//! …
//! ### States
//!
//! - Question 3 · misconception · "indexed rows before columns"
//!
//! ### Moves
//!
//! - **requiz**: a re-check tomorrow on paired indexing, after the repair section.
//! - **reorder**: indexing before the count table, which needs it.
//!
//! ### Changes
//!
//! - `Learning/M/M.md` · the sequence · before sha256:… · after sha256:…
//! - `Learning/M/Atoms/Skills/Paired indexing.md` · created · before none · after sha256:…
//! ```
//!
//! An Undo adds `- undone: <time>` under the id.
//!
//! **Snapshots** ([`record`]): before a decision's changes are written, every
//! file they touch is saved in the Learn store (`<store>/decision-snapshots/`)
//! under the SHA-256 of its text, as it was before and as the decision left
//! it; the log names both hashes. Nothing about a snapshot is in the vault
//! but its hash, so the store can be pruned without breaking the notes.
//!
//! **Undo** ([`undo`]) restores what the changes replaced, file by file:
//!
//! - a file still as the decision left it gets its old text back (or is
//!   removed, if the decision made it; or made again, if it removed it);
//! - a file changed since is merged property by property: each property
//!   the decision changed goes back when it still has the decision's
//!   value, and the body likewise; anything changed since (a review's FSRS
//!   fields, a later decision's sequence) stays, and is reported;
//! - a file the decision only kept (`Edit::Keep`, before an agent's
//!   follow-up work such as an explainer's repair section) gets its old
//!   text back.

use chrono::{DateTime, Local, Utc};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The log's file name in the lesson's folder.
pub const FILE: &str = "Decisions.md";
/// The snapshots' folder in the Learn store.
pub const SNAPSHOTS: &str = "decision-snapshots";
/// A move's plan is at most this many words (PATS: a plan of at most 50 words).
pub const PLAN_WORDS: usize = 50;

/// The moves a decision can make, with what each changes (the pipeline's
/// menu and the course design's adjustments).
pub const MOVES: [(&str, &str); 13] = [
    ("continue", "nothing changes; FSRS has already scheduled the skill"),
    ("extend_explainer", "a repair section in the skill's explainer, aimed at the diagnosed gap (the explainer agent writes it)"),
    ("recommend_review", "an earlier atom recommended for review, with the reason"),
    ("add_atom", "a missing prerequisite or a new assignment"),
    ("split_atom", "a skill too broad to diagnose becomes smaller skills"),
    ("retire_atom", "a skill, memory or assignment dropped from the plan, or set aside as known"),
    ("requiz", "a new quiz or re-check sooner than FSRS would schedule one"),
    ("credit", "placement or inferred credit recorded as passed or mastered (no change of its own)"),
    ("reorder", "the sequence"),
    ("change_content", "a skill's readings, videos or explainers"),
    ("assign", "an assignment brought forward, deferred, shortened to its failing parts, or replaced"),
    ("reweight", "the lesson's grading breakdown"),
    ("reassess", "a placement queued"),
];

/// Whether `id` is a move of the menu.
pub fn is_move(id: &str) -> bool {
    MOVES.iter().any(|(m, _)| *m == id)
}

/// One decision, as `Decisions.md` holds it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decision {
    /// A stable id (written with the decision). Entries written by hand
    /// before the tool get `legacy-<n>`, their place in the log.
    pub id: String,
    /// When it was made, as written.
    pub when: String,
    /// Its heading after the date ("After [[Quiz …]] (56%, not passed)").
    pub title: String,
    /// The moves made (`requiz`, `credit`, `reorder`, …), in order.
    pub moves: Vec<String>,
    /// Undone already.
    pub undone: bool,
    /// Whether it can be undone: written by the tool, with changes, and not
    /// undone. (Its snapshots are looked for when it is undone.)
    pub undoable: bool,
    /// The analysis, as written.
    pub analysis: String,
    /// Each answer's state, one line each, as written.
    pub states: Vec<String>,
    /// Each move with its plan.
    pub plans: Vec<(String, String)>,
    /// The files it changed.
    pub changes: Vec<Change>,
}

/// One file a decision changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    /// Vault-relative.
    pub path: String,
    /// What changed, in words ("the sequence", "created", "kept").
    pub what: String,
    /// The SHA-256 of its text before (`None`: the decision made it).
    pub before: Option<String>,
    /// The SHA-256 of its text after (`None`: the decision removed it).
    pub after: Option<String>,
}

/// A decision to record: what the tutor saw and chose.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    /// The heading's title ("After [[Quiz Limits]] (56%, not passed)").
    pub title: String,
    pub analysis: String,
    /// Each answer's state, one line each ("Question 3 · misconception · …").
    pub states: Vec<String>,
    /// Each move (from [`MOVES`]) with its plan of at most [`PLAN_WORDS`] words.
    pub moves: Vec<(String, String)>,
}

/// What a change does to one file.
#[derive(Clone, Debug, PartialEq)]
pub enum EditText {
    /// Writes this text.
    Write(String),
    /// Removes the file.
    Delete,
    /// Changes nothing now, but keeps the file's text so Undo can restore
    /// it after follow-up work (an agent's) changes it.
    Keep,
}

/// One file's change.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// Vault-relative, inside the lesson's folder.
    pub path: String,
    pub text: EditText,
    /// What changes, in words.
    pub what: String,
}

/// What an Undo did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Undone {
    /// Vault paths written or removed (the log included).
    pub written: Vec<String>,
    /// What was left as it is, because it changed since the decision.
    pub kept: Vec<String>,
}

/// The log's path: `<lesson folder>/Decisions.md`.
pub fn path(lesson_folder: &str) -> String {
    format!("{}/{FILE}", lesson_folder.trim_end_matches('/'))
}

/// The SHA-256 of a text, as hex.
pub fn hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Where a snapshot is kept.
pub fn snapshot_path(store: &Path, hash: &str) -> PathBuf {
    store.join(SNAPSHOTS).join(hash)
}

/// Saves `text` as a snapshot; returns its hash.
fn save(store: &Path, text: &str) -> Result<String, String> {
    let h = hash(text);
    let file = snapshot_path(store, &h);
    if !file.exists() {
        std::fs::create_dir_all(store.join(SNAPSHOTS)).map_err(|e| format!("Couldn't make the snapshots' folder: {e}"))?;
        std::fs::write(&file, text).map_err(|e| format!("Couldn't keep a snapshot: {e}"))?;
    }
    Ok(h)
}

fn load(store: &Path, hash: &str) -> Result<String, String> {
    std::fs::read_to_string(snapshot_path(store, hash))
        .map_err(|_| format!("The snapshot {} isn't in the Learn store any more, so this can't be undone.", &hash[..hash.len().min(12)]))
}

/// A file's text, `None` when it doesn't exist.
fn current(vault: &Path, path: &str) -> Result<Option<String>, String> {
    match std::fs::read_to_string(vault.join(path)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Couldn't read {path}: {e}")),
    }
}

fn put(vault: &Path, path: &str, text: Option<&str>) -> Result<(), String> {
    let full = vault.join(path);
    match text {
        Some(text) => {
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("Couldn't make {path}'s folder: {e}"))?;
            }
            std::fs::write(&full, text).map_err(|e| format!("Couldn't write {path}: {e}"))
        }
        None => match std::fs::remove_file(&full) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Couldn't remove {path}: {e}")),
        },
    }
}

/// One line: no line breaks, and no `·` (the log's separator).
fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace('·', ",")
}

/// Why `draft` can't be recorded, if it can't.
pub fn problems(draft: &Draft) -> Vec<String> {
    let mut out = Vec::new();
    if draft.title.trim().is_empty() {
        out.push("Give the decision a `title` (\"After [[Quiz Limits]] (56%, not passed)\").".to_owned());
    }
    if draft.analysis.trim().is_empty() {
        out.push("Give the `analysis`: what the evidence shows, before the moves.".to_owned());
    }
    if draft.moves.is_empty() {
        out.push(format!("Choose at least one move from the menu: {}.", MOVES.map(|(m, _)| m).join(", ")));
    }
    for (m, plan) in &draft.moves {
        if !is_move(m) {
            out.push(format!("`{m}` isn't a move: the menu is {} (docs/learn-pipeline.md, \"Deciding after a quiz\"; docs/learn-course-design.md, \"Course adjustment\").", MOVES.map(|(m, _)| m).join(", ")));
        }
        let words = plan.split_whitespace().count();
        if words == 0 {
            out.push(format!("`{m}` needs its plan (at most {PLAN_WORDS} words)."));
        } else if words > PLAN_WORDS {
            out.push(format!("`{m}`'s plan has {words} words; keep it to {PLAN_WORDS} (the analysis holds the rest)."));
        }
    }
    out
}

/// A new log's text.
fn new_log(lesson: &str) -> String {
    format!(
        "---\ntype: decision-log\nlesson: {}\n---\n# {lesson}: decisions\n",
        note_model::frontmatter::json_string(&format!("[[{lesson}]]"))
    )
}

/// A decision's section.
fn section(id: &str, at: DateTime<Utc>, draft: &Draft, changes: &[Change]) -> String {
    let when = at.with_timezone(&Local).format("%Y-%m-%d %H:%M");
    let moves: Vec<&str> = draft.moves.iter().map(|(m, _)| m.as_str()).collect();
    let mut out = format!("## {when} · {}\n\n- id: {id}\n- moves: {}\n", line(&draft.title), moves.join(", "));
    out.push_str(&format!("\n### Analysis\n\n{}\n", crate::question::contained(&draft.analysis)));
    if !draft.states.is_empty() {
        out.push_str("\n### States\n\n");
        for s in &draft.states {
            out.push_str(&format!("- {}\n", s.split_whitespace().collect::<Vec<_>>().join(" ")));
        }
    }
    out.push_str("\n### Moves\n\n");
    for (m, plan) in &draft.moves {
        out.push_str(&format!("- **{m}**: {}\n", plan.split_whitespace().collect::<Vec<_>>().join(" ")));
    }
    if !changes.is_empty() {
        out.push_str("\n### Changes\n\n");
        for c in changes {
            let side = |h: &Option<String>| h.as_ref().map_or("none".to_owned(), |h| format!("sha256:{h}"));
            out.push_str(&format!("- `{}` · {} · before {} · after {}\n", c.path, line(&c.what), side(&c.before), side(&c.after)));
        }
    }
    out
}

/// Records a decision of the lesson in `lesson_folder` (vault-relative,
/// titled `lesson`): checks `draft`, keeps a snapshot of every file `edits`
/// touch (before and after) in `store`, applies the edits and appends the
/// decision to `Decisions.md`. One edit per file, inside the lesson's
/// folder. Returns the decision and the vault paths written or removed.
pub fn record(
    vault: &Path,
    store: &Path,
    lesson_folder: &str,
    lesson: &str,
    draft: &Draft,
    edits: &[Edit],
    at: DateTime<Utc>,
) -> Result<(Decision, Vec<String>), String> {
    let problems = problems(draft);
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let folder = format!("{}/", lesson_folder.trim_end_matches('/'));
    let log_path = path(lesson_folder);
    for (i, e) in edits.iter().enumerate() {
        if !e.path.starts_with(&folder) || e.path.split('/').any(|p| p == ".." || p.is_empty()) {
            return Err(format!("{} isn't inside the lesson's folder ({folder}).", e.path));
        }
        if e.path == log_path {
            return Err("Decisions.md is the log itself; it can't be one of a decision's changes.".into());
        }
        if edits[..i].iter().any(|o| o.path == e.path) {
            return Err(format!("{} is changed twice; give one edit per file.", e.path));
        }
    }
    // Snapshots first: nothing is written until every one is kept.
    let mut planned: Vec<(Change, Option<String>, Option<String>)> = Vec::new();
    for e in edits {
        let before = current(vault, &e.path)?;
        let after = match &e.text {
            EditText::Write(text) => Some(text.clone()),
            EditText::Delete => None,
            EditText::Keep => before.clone(),
        };
        if matches!(e.text, EditText::Keep | EditText::Delete) && before.is_none() {
            return Err(format!(
                "{} doesn't exist, so it can't be {}.",
                e.path,
                if e.text == EditText::Delete { "removed" } else { "kept" }
            ));
        }
        let before_hash = before.as_deref().map(|t| save(store, t)).transpose()?;
        let after_hash = after.as_deref().map(|t| save(store, t)).transpose()?;
        let change = Change { path: e.path.clone(), what: e.what.clone(), before: before_hash, after: after_hash };
        planned.push((change, before, after));
    }
    // Then the edits; a failure puts back what was written.
    let mut written: Vec<String> = Vec::new();
    for (i, (change, before, after)) in planned.iter().enumerate() {
        if before == after {
            continue;
        }
        if let Err(error) = put(vault, &change.path, after.as_deref()) {
            for (c, b, _) in planned[..i].iter().rev() {
                let _ = put(vault, &c.path, b.as_deref());
            }
            return Err(error);
        }
        written.push(change.path.clone());
    }
    let changes: Vec<Change> = planned.into_iter().map(|(c, _, _)| c).collect();
    let id = format!("d-{}-{}", at.format("%Y%m%d-%H%M%S"), &hash(&format!("{lesson_folder}\n{}\n{at}", draft.title))[..6]);
    let log = current(vault, &log_path)?.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| new_log(lesson));
    let text = format!("{}\n\n{}", log.trim_end(), section(&id, at, draft, &changes));
    put(vault, &log_path, Some(&text))?;
    written.push(log_path);
    let decision = parse(&text).into_iter().find(|d| d.id == id).ok_or("The decision couldn't be read back from Decisions.md.")?;
    Ok((decision, written))
}

// ---- reading ----

/// Text split at lines starting with `marker`, outside code blocks.
fn split<'a>(text: &'a str, marker: &str) -> Vec<(&'a str, String)> {
    let mut out: Vec<(&str, String)> = Vec::new();
    let mut fence = false;
    for l in text.lines() {
        if l.trim_start().starts_with("```") || l.trim_start().starts_with("~~~") {
            fence = !fence;
        }
        if !fence && let Some(title) = l.strip_prefix(marker) {
            out.push((title.trim(), String::new()));
        } else if let Some((_, body)) = out.last_mut() {
            body.push_str(l);
            body.push('\n');
        }
    }
    out
}

/// A change line: ``- `path` · what · before sha256:… · after none``.
fn parse_change(l: &str) -> Option<Change> {
    let rest = l.trim().strip_prefix("- `")?;
    let (path, rest) = rest.split_once('`')?;
    let mut change = Change { path: path.to_owned(), ..Default::default() };
    let side = |v: &str| v.trim().strip_prefix("sha256:").map(str::to_owned);
    let mut what = Vec::new();
    for part in rest.split('·').map(str::trim).filter(|p| !p.is_empty()) {
        if let Some(v) = part.strip_prefix("before ") {
            change.before = side(v);
        } else if let Some(v) = part.strip_prefix("after ") {
            change.after = side(v);
        } else {
            what.push(part);
        }
    }
    change.what = what.join(" · ");
    Some(change)
}

/// A move named at the start of a Moves item (`- **reorder**: …`,
/// `- requiz: …`, `- **continue, with …**: …`), with its plan.
fn parse_plan(l: &str) -> Option<(String, String)> {
    let rest = l.trim().strip_prefix("- ")?;
    let (name, plan) = match rest.strip_prefix("**") {
        Some(bold) => {
            let (name, after) = bold.split_once("**")?;
            (name.trim_end_matches(':').to_owned(), after.trim_start_matches(':').trim().to_owned())
        }
        None => {
            let (name, plan) = rest.split_once(':')?;
            (name.to_owned(), plan.trim().to_owned())
        }
    };
    let first = name.split([',', ' ', ':']).next().unwrap_or("").trim().to_lowercase();
    is_move(&first).then_some((first, plan))
}

/// The decisions in a `Decisions.md`, newest first.
pub fn parse(text: &str) -> Vec<Decision> {
    let body = crate::props::body(text);
    let mut out = Vec::new();
    for (n, (heading, section)) in split(body, "## ").into_iter().enumerate() {
        let (when, title) = match heading.split_once(" · ") {
            Some((w, t)) if w.starts_with(|c: char| c.is_ascii_digit()) => (w.trim().to_owned(), t.trim().to_owned()),
            _ => (String::new(), heading.to_owned()),
        };
        let mut d = Decision { id: format!("legacy-{}", n + 1), when, title, ..Default::default() };
        let lead: String = section.lines().take_while(|l| !l.starts_with("### ")).collect::<Vec<_>>().join("\n");
        let mut tool = false;
        let mut listed: Option<Vec<String>> = None;
        for l in lead.lines() {
            let l = l.trim();
            if let Some(id) = l.strip_prefix("- id:") {
                d.id = id.trim().to_owned();
                tool = true;
            } else if let Some(moves) = l.strip_prefix("- moves:") {
                listed = Some(moves.split(',').map(|m| m.trim().to_owned()).filter(|m| !m.is_empty()).collect());
            } else if l.starts_with("- undone:") {
                d.undone = true;
            }
        }
        for (sub, text) in split(&section, "### ") {
            match sub.to_lowercase().as_str() {
                "analysis" => d.analysis = text.trim().to_owned(),
                "states" | "answer states" => {
                    d.states =
                        text.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| l.trim_start_matches("- ").to_owned()).collect()
                }
                "moves" => d.plans = text.lines().filter_map(parse_plan).collect(),
                "changes" => d.changes = text.lines().filter_map(parse_change).collect(),
                _ => {}
            }
        }
        d.moves = listed.unwrap_or_else(|| {
            let mut moves: Vec<String> = Vec::new();
            for (m, _) in &d.plans {
                if !moves.contains(m) {
                    moves.push(m.clone());
                }
            }
            moves
        });
        d.undoable = tool && !d.undone && !d.changes.is_empty();
        out.push(d);
    }
    out.reverse();
    out
}

/// The decisions with what Undo needs: `undoable` only when every
/// snapshot its changes name is in `store`.
pub fn parse_in(text: &str, store: &Path) -> Vec<Decision> {
    let mut out = parse(text);
    for d in &mut out {
        d.undoable = d.undoable && d.changes.iter().flat_map(|c| [&c.before, &c.after]).flatten().all(|h| snapshot_path(store, h).exists());
    }
    out
}

// ---- undoing ----

/// A note's properties block and body: (`Some(lines between the ---)`, body).
fn split_note(text: &str) -> (Option<String>, String) {
    let mut lines = text.split_inclusive('\n');
    let first = lines.next().unwrap_or("");
    if first.trim_end() != "---" {
        return (None, text.to_owned());
    }
    let mut at = first.len();
    let mut header = String::new();
    for l in lines {
        at += l.len();
        if l.trim_end() == "---" {
            return (Some(header), text[at..].to_owned());
        }
        header.push_str(l);
    }
    (None, text.to_owned())
}

/// The properties block's top-level entries: each key and its lines.
fn entries(header: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for l in header.split_inclusive('\n') {
        let starts = !l.starts_with([' ', '\t', '-', '#']) && !l.trim().is_empty();
        let key = starts.then(|| l.split_once(':').map(|(k, _)| k.trim().to_owned())).flatten();
        match (key, out.last_mut()) {
            (Some(key), _) => out.push((key, l.to_owned())),
            (None, Some((_, text))) => text.push_str(l),
            (None, None) => out.push((String::new(), l.to_owned())),
        }
    }
    out
}

fn same(a: Option<&str>, b: Option<&str>) -> bool {
    a.map(str::trim_end) == b.map(str::trim_end)
}

/// `now` with the decision's property and body changes (`before` → `after`)
/// taken back where `now` still has them; what changed since is listed.
fn merge_back(before: &str, after: &str, now: &str, path: &str, kept: &mut Vec<String>) -> String {
    let (bh, bb) = split_note(before);
    let (ah, ab) = split_note(after);
    let (nh, nb) = split_note(now);
    let (be, ae) = (entries(bh.as_deref().unwrap_or("")), entries(ah.as_deref().unwrap_or("")));
    let mut ne = entries(nh.as_deref().unwrap_or(""));
    let get = |list: &[(String, String)], k: &str| list.iter().find(|(key, _)| key == k).map(|(_, t)| t.clone());
    let mut keys: Vec<String> = Vec::new();
    for (k, _) in be.iter().chain(ae.iter()) {
        if !k.is_empty() && !keys.contains(k) {
            keys.push(k.clone());
        }
    }
    for k in keys {
        let (b, a, n) = (get(&be, &k), get(&ae, &k), get(&ne, &k));
        if same(b.as_deref(), a.as_deref()) {
            continue;
        }
        if !same(n.as_deref(), a.as_deref()) {
            kept.push(format!("{path}: `{k}` changed since, so it stays"));
            continue;
        }
        match (b, ne.iter().position(|(key, _)| *key == k)) {
            (Some(b), Some(i)) => ne[i].1 = if b.ends_with('\n') { b } else { format!("{b}\n") },
            (Some(b), None) => ne.push((k.clone(), if b.ends_with('\n') { b } else { format!("{b}\n") })),
            (None, Some(i)) => {
                ne.remove(i);
            }
            (None, None) => {}
        }
    }
    let body = if bb == ab {
        nb
    } else if nb == ab {
        bb
    } else {
        kept.push(format!("{path}: its text changed since, so it stays"));
        nb
    };
    match (nh.is_some() || !ne.is_empty(), ne.is_empty()) {
        (false, _) => body,
        (true, _) => format!("---\n{}---\n{body}", ne.into_iter().map(|(_, t)| t).collect::<String>()),
    }
}

/// Undoes decision `id` of the lesson in `lesson_folder` (vault-relative),
/// restoring what its moves replaced from the snapshots in `store` (the
/// Learn store's folder), and marks it undone. Returns what it wrote and
/// what it left because it changed since ([`Undone`]).
pub fn undo_report(vault: &Path, store: &Path, lesson_folder: &str, id: &str) -> Result<Undone, String> {
    let log_path = path(lesson_folder);
    let log = current(vault, &log_path)?.ok_or("The lesson has no Decisions.md.")?;
    let decision = parse(&log).into_iter().find(|d| d.id == id).ok_or_else(|| format!("No decision {id} in Decisions.md."))?;
    if decision.undone {
        return Err(format!("{} was already undone.", decision.title));
    }
    if !decision.id.starts_with("d-") || decision.changes.is_empty() {
        return Err(format!("{} changed no files through record_decision, so there is nothing to undo.", decision.title));
    }
    // Every snapshot first: an Undo that can't finish doesn't start.
    let mut texts: Vec<(Option<String>, Option<String>)> = Vec::new();
    for c in &decision.changes {
        let before = c.before.as_deref().map(|h| load(store, h)).transpose()?;
        let after = c.after.as_deref().map(|h| load(store, h)).transpose()?;
        texts.push((before, after));
    }
    let mut done = Undone::default();
    for (c, (before, after)) in decision.changes.iter().zip(texts).rev() {
        let now = current(vault, &c.path)?;
        let unchanged = same(now.as_deref(), after.as_deref());
        let next: Option<Option<String>> = match (&before, &after, &now) {
            // As the decision left it: its old text back (or gone, or made again).
            _ if unchanged && before != after => Some(before.clone()),
            // Kept for follow-up work: the old text back.
            (Some(b), Some(a), Some(n)) if b == a => (n != b).then(|| Some(b.clone())),
            (Some(b), Some(a), Some(n)) => Some(Some(merge_back(b, a, n, &c.path, &mut done.kept))),
            (None, _, Some(_)) => {
                done.kept.push(format!("{}: made by the decision and changed since, so it stays", c.path));
                None
            }
            (Some(_), None, Some(_)) => {
                done.kept.push(format!("{}: removed by the decision and made again since, so it stays", c.path));
                None
            }
            (Some(b), _, None) => Some(Some(b.clone())),
            _ => None,
        };
        if let Some(text) = next
            && !same(text.as_deref(), now.as_deref())
        {
            put(vault, &c.path, text.as_deref())?;
            done.written.push(c.path.clone());
        }
    }
    // Marked undone, under its id.
    let at = Local::now().format("%Y-%m-%d %H:%M");
    let marker = format!("- id: {id}\n");
    let text = match log.find(&marker) {
        Some(i) => format!("{}- undone: {at}\n{}", &log[..i + marker.len()], &log[i + marker.len()..]),
        None => return Err("The decision's id line couldn't be found to mark it undone.".into()),
    };
    put(vault, &log_path, Some(&text))?;
    done.written.push(log_path);
    Ok(done)
}

/// Undoes decision `id` of the lesson in `lesson_folder` (vault-relative),
/// restoring what its moves replaced from the snapshots in `store` (the
/// Learn store's folder). Returns the vault paths it wrote.
pub fn undo(vault: &Path, store: &Path, lesson_folder: &str, id: &str) -> Result<Vec<String>, String> {
    undo_report(vault, store, lesson_folder, id).map(|u| u.written)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("learn-decision-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (vault, store) = (dir.join("Vault"), dir.join("store"));
        std::fs::create_dir_all(vault.join("Learning/M/Atoms/Skills")).unwrap();
        (vault, store)
    }

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    const LESSON: &str = "---\ntype: lesson\nsequence: [\"[[A]]\", \"[[B]]\"]\nstage: teaching\n---\n# M\n\nThe goal.\n";

    fn draft(moves: &[(&str, &str)]) -> Draft {
        Draft {
            title: "After [[Quiz A]] (56%, not passed)".into(),
            analysis: "Paired indexing failed twice.".into(),
            states: vec!["Question 3 · misconception · \"rows first\"".into()],
            moves: moves.iter().map(|(m, p)| (m.to_string(), p.to_string())).collect(),
        }
    }

    #[test]
    fn a_draft_is_checked() {
        assert!(problems(&draft(&[("reorder", "B before A.")])).is_empty());
        let bad = problems(&draft(&[("teleport", "x"), ("requiz", ""), ("reorder", &"word ".repeat(51))]));
        assert!(bad.iter().any(|p| p.contains("`teleport` isn't a move") && p.contains("docs/learn-pipeline.md")), "{bad:?}");
        assert!(bad.iter().any(|p| p.contains("`requiz` needs its plan")));
        assert!(bad.iter().any(|p| p.contains("51 words")));
        assert!(problems(&Draft::default()).len() >= 3);
    }

    #[test]
    fn record_parse_and_undo_restore_the_files() {
        let (vault, store) = scratch("undo");
        let lesson = "Learning/M/M.md";
        std::fs::write(vault.join(lesson), LESSON).unwrap();
        let skill = "Learning/M/Atoms/Skills/A.md";
        std::fs::write(vault.join(skill), "---\ntype: skill-atom\nrequires: []\n---\n# A\n\nOld.\n").unwrap();
        let explainer = "Learning/M/Content/A.html";
        std::fs::create_dir_all(vault.join("Learning/M/Content")).unwrap();
        std::fs::write(vault.join(explainer), "<p>v1</p>").unwrap();
        let reordered = LESSON.replace("[\"[[A]]\", \"[[B]]\"]", "[\"[[C]]\", \"[[B]]\", \"[[A]]\"]");
        let edits = vec![
            Edit { path: lesson.into(), text: EditText::Write(reordered.clone()), what: "the sequence".into() },
            Edit {
                path: "Learning/M/Atoms/Skills/C.md".into(),
                text: EditText::Write("---\ntype: skill-atom\n---\n# C\n".into()),
                what: "created [[C]]".into(),
            },
            Edit { path: skill.into(), text: EditText::Delete, what: "retired [[A]] · dropped".into() },
            Edit { path: explainer.into(), text: EditText::Keep, what: "kept before its repair section".into() },
        ];
        let (d, written) = record(
            &vault,
            &store,
            "Learning/M",
            "M",
            &draft(&[
                ("reorder", "C first."),
                ("add_atom", "C is missing."),
                ("retire_atom", "A is known."),
                ("extend_explainer", "Repair A's page."),
            ]),
            &edits,
            at("2026-11-03T18:40:12Z"),
        )
        .unwrap();
        assert!(d.id.starts_with("d-20261103-184012-") && d.undoable && !d.undone, "{d:?}");
        assert_eq!(d.moves, ["reorder", "add_atom", "retire_atom", "extend_explainer"]);
        assert_eq!(d.plans[0], ("reorder".to_owned(), "C first.".to_owned()));
        assert_eq!(d.states, ["Question 3 · misconception · \"rows first\""]);
        assert_eq!(d.changes.len(), 4);
        assert_eq!(d.changes[2].what, "retired [[A]] , dropped");
        assert!(d.changes[1].before.is_none() && d.changes[2].after.is_none() && d.changes[3].before == d.changes[3].after);
        assert_eq!(written, [lesson, "Learning/M/Atoms/Skills/C.md", skill, "Learning/M/Decisions.md"]);
        assert_eq!(std::fs::read_to_string(vault.join(lesson)).unwrap(), reordered);
        assert!(!vault.join(skill).exists());
        let log = std::fs::read_to_string(vault.join("Learning/M/Decisions.md")).unwrap();
        assert!(log.starts_with("---\ntype: decision-log\nlesson: \"[[M]]\"\n---\n# M: decisions\n\n## "), "{log}");
        assert!(parse_in(&log, &store)[0].undoable);
        // Later: the explainer gets its repair section; a review writes FSRS
        // fields into the lesson note's neighbour, and the stage moves on.
        std::fs::write(vault.join(explainer), "<p>v1</p><p>repair</p>").unwrap();
        let later = reordered.replace("stage: teaching", "stage: teaching\nstage_summary: \"Re-checks\"");
        std::fs::write(vault.join(lesson), &later).unwrap();
        let undone = undo_report(&vault, &store, "Learning/M", &d.id).unwrap();
        // The sequence goes back; the summary added since stays.
        let lesson_now = std::fs::read_to_string(vault.join(lesson)).unwrap();
        assert!(
            lesson_now.contains("sequence: [\"[[A]]\", \"[[B]]\"]") && lesson_now.contains("stage_summary: \"Re-checks\""),
            "{lesson_now}"
        );
        assert!(!vault.join("Learning/M/Atoms/Skills/C.md").exists(), "made by it: removed");
        assert!(std::fs::read_to_string(vault.join(skill)).unwrap().contains("Old."), "removed by it: made again");
        assert_eq!(std::fs::read_to_string(vault.join(explainer)).unwrap(), "<p>v1</p>", "kept: restored");
        assert!(undone.kept.is_empty(), "{undone:?}");
        let log = std::fs::read_to_string(vault.join("Learning/M/Decisions.md")).unwrap();
        let d = &parse(&log)[0];
        assert!(d.undone && !d.undoable && log.contains(&format!("- id: {}\n- undone: ", d.id)));
        assert!(undo(&vault, &store, "Learning/M", &d.id).unwrap_err().contains("already undone"));
    }

    #[test]
    fn what_changed_since_stays() {
        let (vault, store) = scratch("since");
        let lesson = "Learning/M/M.md";
        std::fs::write(vault.join(lesson), LESSON).unwrap();
        let first = LESSON.replace("[\"[[A]]\", \"[[B]]\"]", "[\"[[B]]\", \"[[A]]\"]");
        let (d1, _) = record(
            &vault,
            &store,
            "Learning/M",
            "M",
            &draft(&[("reorder", "B first.")]),
            &[Edit { path: lesson.into(), text: EditText::Write(first.clone()), what: "the sequence".into() }],
            at("2026-11-03T10:00:00Z"),
        )
        .unwrap();
        // A second decision reorders again, and edits the goal.
        let second = first.replace("[\"[[B]]\", \"[[A]]\"]", "[\"[[B]]\"]").replace("The goal.", "The goal, narrowed.");
        let (d2, _) = record(
            &vault,
            &store,
            "Learning/M",
            "M",
            &draft(&[("reorder", "A dropped.")]),
            &[Edit { path: lesson.into(), text: EditText::Write(second.clone()), what: "the sequence".into() }],
            at("2026-11-03T11:00:00Z"),
        )
        .unwrap();
        // Undoing the first: its sequence was changed since, so it stays.
        let undone = undo_report(&vault, &store, "Learning/M", &d1.id).unwrap();
        assert_eq!(std::fs::read_to_string(vault.join(lesson)).unwrap(), second);
        assert!(undone.kept.iter().any(|k| k.contains("`sequence` changed since")), "{undone:?}");
        // Undoing the second restores its own change, untouched since.
        undo(&vault, &store, "Learning/M", &d2.id).unwrap();
        assert_eq!(std::fs::read_to_string(vault.join(lesson)).unwrap(), first);
        // Newest first; a missing snapshot makes it not undoable.
        let log = std::fs::read_to_string(vault.join("Learning/M/Decisions.md")).unwrap();
        let all = parse(&log);
        assert_eq!(all.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), [d2.id.as_str(), d1.id.as_str()]);
        let (d3, _) = record(
            &vault,
            &store,
            "Learning/M",
            "M",
            &draft(&[("reorder", "Back.")]),
            &[Edit { path: lesson.into(), text: EditText::Write(LESSON.into()), what: "the sequence".into() }],
            at("2026-11-03T12:00:00Z"),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(store.join(SNAPSHOTS));
        let log = std::fs::read_to_string(vault.join("Learning/M/Decisions.md")).unwrap();
        assert!(!parse_in(&log, &store)[0].undoable);
        assert!(undo(&vault, &store, "Learning/M", &d3.id).unwrap_err().contains("isn't in the Learn store"));
        // Refused: outside the folder, twice the same file, the log itself.
        let e = |p: &str| Edit { path: p.into(), text: EditText::Write("x".into()), what: "x".into() };
        let d = draft(&[("reorder", "x")]);
        assert!(
            record(&vault, &store, "Learning/M", "M", &d, &[e("Learning/Other/x.md")], Utc::now())
                .unwrap_err()
                .contains("inside the lesson's folder")
        );
        assert!(record(&vault, &store, "Learning/M", "M", &d, &[e(lesson), e(lesson)], Utc::now()).unwrap_err().contains("twice"));
        assert!(
            record(&vault, &store, "Learning/M", "M", &d, &[e("Learning/M/Decisions.md")], Utc::now()).unwrap_err().contains("log itself")
        );
    }

    #[test]
    fn hand_written_logs_still_read() {
        let log = "---\ndate: \"2026-10-29\"\n---\n# Decisions\n\n## 2026-10-29 · Rebuild after the diagnostic\n\n### Analysis\n\nScore 52%.\n\n### Answer states\n\n| # | Skill | State |\n|---|---|---|\n| 1 | A | sound |\n\n### Moves\n\n- **retire_atom**: [[Estimate]] is known.\n- **requiz**: [[Neuron]] was a guess.\n- **continue, with the explainers aimed at the gap**: as planned.\n\n## 2026-10-29 · MLP skill now requires backward()\n\n**Move:** it gains a requirement.\n";
        let all = parse(log);
        assert_eq!(all.len(), 2);
        assert_eq!(
            (all[1].id.as_str(), all[1].when.as_str(), all[1].title.as_str()),
            ("legacy-1", "2026-10-29", "Rebuild after the diagnostic")
        );
        assert_eq!(all[1].moves, ["retire_atom", "requiz", "continue"]);
        assert!(!all[1].undoable && !all[0].undoable && all[0].moves.is_empty());
        assert_eq!(all[1].analysis, "Score 52%.");
    }
}
