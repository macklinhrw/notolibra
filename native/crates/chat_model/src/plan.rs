//! An agent's task list as a work-log row (T3 Code's `todo_list` row at
//! 67eebaca2, `session-logic.ts`: "Tasks 2/5 · current step", opening to
//! every step; behaviour only). Codex's `turn/plan/updated` and Claude's
//! TodoWrite both become one.

/// A step's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Pending,
    Running,
    Completed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanStep {
    pub text: String,
    pub status: StepStatus,
}

/// "Tasks 2/5 · Writing the tests": done of all, then the step under way
/// (else the next one waiting).
pub fn title(steps: &[PlanStep]) -> String {
    let done = steps.iter().filter(|s| s.status == StepStatus::Completed).count();
    let current = steps.iter().find(|s| s.status == StepStatus::Running).or_else(|| steps.iter().find(|s| s.status == StepStatus::Pending));
    match current {
        Some(step) => format!("Tasks {done}/{} · {}", steps.len(), step.text.trim()),
        None => format!("Tasks {done}/{}", steps.len()),
    }
}

/// The steps as a Markdown checklist (the row's detail), after the agent's
/// explanation if it gave one.
pub fn checklist(steps: &[PlanStep], explanation: Option<&str>) -> String {
    let mut lines: Vec<String> = explanation.map(str::trim).filter(|e| !e.is_empty()).map(|e| format!("{e}\n")).into_iter().collect();
    for step in steps {
        let mark = if step.status == StepStatus::Completed { "x" } else { " " };
        let running = if step.status == StepStatus::Running { " *(in progress)*" } else { "" };
        lines.push(format!("- [{mark}] {}{running}", step.text.trim()));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_list_reads_as_t3s_row() {
        let steps = vec![
            PlanStep { text: "Read the notes".into(), status: StepStatus::Completed },
            PlanStep { text: "Write the summary".into(), status: StepStatus::Running },
            PlanStep { text: "Link it".into(), status: StepStatus::Pending },
        ];
        assert_eq!(title(&steps), "Tasks 1/3 · Write the summary");
        assert_eq!(
            checklist(&steps, Some("Short plan.")),
            "Short plan.\n\n- [x] Read the notes\n- [ ] Write the summary *(in progress)*\n- [ ] Link it"
        );
        let done: Vec<PlanStep> = steps.iter().map(|s| PlanStep { status: StepStatus::Completed, ..s.clone() }).collect();
        assert_eq!(title(&done), "Tasks 3/3");
    }
}
