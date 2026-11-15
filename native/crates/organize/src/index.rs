//! The tasks folder as the applet reads it (`useTaskIndex`, `findTask` and
//! the path helpers of `src/tasks/store.ts`): `Inbox.md` and one note per
//! project, each parsed once per content. Checkboxes elsewhere in the vault
//! are ordinary checklists, and the Log folder and the planning rules (with
//! `AGENTS.md` and `CLAUDE.md`) are not projects.

use crate::document::{TaskEntry, TaskNote, TaskRef, TaskSection, parse_task_note};
use std::collections::HashMap;
use std::sync::Arc;

pub const DEFAULT_TASKS_FOLDER: &str = "Tasks";
pub const RULES_TITLE: &str = "Planning rules";

#[derive(Clone, Debug, PartialEq)]
pub struct TaskProject {
    pub path: String,
    pub name: String,
    /// Subfolders of the tasks folder (`Work` for `Tasks/Work/Website.md`).
    pub folder: String,
    pub inbox: bool,
    pub sections: Vec<TaskSection>,
    pub exists: bool,
}

impl TaskProject {
    /// The sidebar's name: `folder/name`, or Inbox.
    pub fn label(&self) -> String {
        if self.inbox {
            "Inbox".into()
        } else if self.folder.is_empty() {
            self.name.clone()
        } else {
            format!("{}/{}", self.folder, self.name)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TaskIndex {
    pub folder: String,
    pub inbox: String,
    pub ready: bool,
    pub projects: Vec<TaskProject>,
    pub tasks: Vec<Arc<TaskEntry>>,
    /// Each task's sub-tasks, by `path:line`.
    pub children: HashMap<String, Vec<Arc<TaskEntry>>>,
    pub notes: HashMap<String, Arc<TaskNote>>,
    /// Tasks by their 🆔 (the first in path order).
    pub by_id: HashMap<String, Arc<TaskEntry>>,
}

/// `tasksFolderOf`.
pub fn tasks_folder_of(folder: &str) -> String {
    let folder = folder.trim_matches('/');
    if folder.is_empty() { DEFAULT_TASKS_FOLDER.into() } else { folder.to_owned() }
}

/// `projectName`: the note's name.
pub fn project_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    strip_md(name).to_owned()
}

fn strip_md(name: &str) -> &str {
    if name.len() >= 3 && name[name.len() - 3..].eq_ignore_ascii_case(".md") { &name[..name.len() - 3] } else { name }
}

pub fn task_log_folder(folder: &str) -> String {
    format!("{folder}/Log")
}

pub fn rules_path(folder: &str) -> String {
    format!("{folder}/{RULES_TITLE}.md")
}

/// `isRulesNote`.
pub fn is_rules_note(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    matches!(name.as_str(), "agents.md" | "claude.md" | "planning rules.md")
}

/// Whether a vault path is one of the applet's task notes.
pub fn is_task_note(folder: &str, path: &str) -> bool {
    path.starts_with(&format!("{folder}/"))
        && !path.starts_with(&format!("{}/", task_log_folder(folder)))
        && path.to_lowercase().ends_with(".md")
        && !is_rules_note(path)
}

/// Orders task notes: the inbox first, then by name as the explorer orders
/// them (`localeCompare` with numeric collation).
pub fn sort_paths(paths: &mut [String], inbox: &str) {
    paths.sort_by(|a, b| match (a == inbox, b == inbox) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => note_model::compare_names(a, b),
    });
}

impl TaskIndex {
    /// The index of `notes` (path and parsed note, in path order); `ready`
    /// once every note is loaded.
    pub fn build(folder: &str, notes: Vec<(String, Arc<TaskNote>)>, ready: bool) -> TaskIndex {
        let inbox = format!("{folder}/Inbox.md");
        let mut projects: Vec<TaskProject> = notes
            .iter()
            .map(|(path, note)| TaskProject {
                path: path.clone(),
                name: project_name(path),
                folder: path[folder.len() + 1..].rsplit_once('/').map_or(String::new(), |(dir, _)| dir.to_owned()),
                inbox: *path == inbox,
                sections: note.sections.clone(),
                exists: true,
            })
            .collect();
        if !notes.iter().any(|(path, _)| *path == inbox) {
            projects.insert(
                0,
                TaskProject {
                    path: inbox.clone(),
                    name: "Inbox".into(),
                    folder: String::new(),
                    inbox: true,
                    sections: Vec::new(),
                    exists: false,
                },
            );
        }
        let tasks: Vec<Arc<TaskEntry>> = notes.iter().flat_map(|(_, note)| note.tasks.iter().cloned()).collect();
        let mut by_id = HashMap::new();
        for task in &tasks {
            if let Some(id) = &task.id {
                by_id.entry(id.clone()).or_insert_with(|| task.clone());
            }
        }
        let mut children: HashMap<String, Vec<Arc<TaskEntry>>> = HashMap::new();
        for task in &tasks {
            if let Some(parent) = task.parent {
                children.entry(format!("{}:{parent}", task.path)).or_default().push(task.clone());
            }
        }
        TaskIndex { folder: folder.to_owned(), inbox, ready, projects, tasks, children, notes: notes.into_iter().collect(), by_id }
    }

    /// Parses `contents` (path, text) into an index.
    pub fn from_contents(folder: &str, contents: &[(String, String)]) -> TaskIndex {
        let notes = contents.iter().map(|(path, text)| (path.clone(), Arc::new(parse_task_note(path, text)))).collect();
        TaskIndex::build(folder, notes, true)
    }

    pub fn project(&self, path: &str) -> Option<&TaskProject> {
        self.projects.iter().find(|p| p.path == path)
    }

    /// The project label lists show beside a task: `Inbox`, or the
    /// project's name, with its section.
    pub fn project_label(&self, task: &TaskEntry) -> String {
        let name = self.project(&task.path).map(|p| if p.inbox { "Inbox".to_owned() } else { p.name.clone() }).unwrap_or_default();
        match &task.section {
            Some(section) => format!("{name} / {section}"),
            None => name,
        }
    }

    /// The task's parent entry.
    pub fn parent_of(&self, task: &TaskEntry) -> Option<Arc<TaskEntry>> {
        let parent = task.parent?;
        self.notes.get(&task.path)?.tasks.iter().find(|t| t.line == parent).cloned()
    }

    pub fn children_of(&self, task: &TaskEntry) -> &[Arc<TaskEntry>] {
        self.children.get(&task.key()).map_or(&[], Vec::as_slice)
    }

    /// `findTask`: by id, else the same line text nearest its last
    /// position, else the same line.
    pub fn find(&self, reference: &TaskRef) -> Option<Arc<TaskEntry>> {
        if let Some(id) = &reference.id
            && let Some(task) = self.by_id.get(id)
        {
            return Some(task.clone());
        }
        let tasks = &self.notes.get(&reference.path)?.tasks;
        let target = reference.line as i64;
        tasks
            .iter()
            .filter(|t| t.raw == reference.raw)
            .min_by_key(|t| (t.line as i64 - target).abs())
            .or_else(|| tasks.iter().find(|t| t.line == reference.line))
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_projects_and_finds_tasks() {
        let index = TaskIndex::from_contents(
            "Tasks",
            &[
                ("Tasks/Home.md".into(), "- [ ] A 🆔 aaa111\n  - [ ] B\n".into()),
                ("Tasks/Work/Site.md".into(), "## Build\n- [ ] C\n".into()),
            ],
        );
        assert_eq!(
            index.projects.iter().map(|p| (p.label(), p.exists)).collect::<Vec<_>>(),
            [("Inbox".into(), false), ("Home".into(), true), ("Work/Site".into(), true)]
        );
        assert_eq!(index.tasks.len(), 3);
        let a = index.by_id["aaa111"].clone();
        assert_eq!(index.children_of(&a).len(), 1);
        assert_eq!(
            index.find(&TaskRef { path: "Tasks/Home.md".into(), line: 9, raw: "  - [ ] B".into(), id: None }).map(|t| t.title.clone()),
            Some("B".into())
        );
        assert_eq!(index.project_label(&index.tasks[2]), "Site / Build");
        assert!(
            is_task_note("Tasks", "Tasks/Home.md")
                && !is_task_note("Tasks", "Tasks/Log/2026-10-05.md")
                && !is_task_note("Tasks", "Tasks/AGENTS.md")
        );
        assert_eq!(tasks_folder_of("/Areas/Tasks/"), "Areas/Tasks");
        let mut paths = vec!["Tasks/b.md".to_owned(), "Tasks/Inbox.md".to_owned(), "Tasks/a10.md".to_owned(), "Tasks/a2.md".to_owned()];
        sort_paths(&mut paths, "Tasks/Inbox.md");
        assert_eq!(paths, ["Tasks/Inbox.md", "Tasks/a2.md", "Tasks/a10.md", "Tasks/b.md"]);
    }
}
