//! Codex goals (`/goal`; T3 Code's goals at 67eebaca2, `parseGoalCommand`,
//! `presentProviderGoal`, `CodexAdapterV2`'s `runGoalCommand`; behaviour
//! only). `/goal <what done means>` sets a goal Codex works toward across
//! turns until it judges it met; `/goal` alone shows it, `/goal clear`,
//! `/goal pause` and `/goal resume` do what they say. The chat shows the
//! goal and its progress at the end of its timeline. Codex only.

/// Codex's longest objective (`MAX_THREAD_GOAL_OBJECTIVE_CHARS`).
pub const MAX_OBJECTIVE_CHARS: usize = 4_000;

/// A `/goal` command (`OrchestrationV2GoalCommand`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GoalCall {
    Show,
    Set(String),
    Clear,
    Pause,
    Resume,
}

/// Reads a `/goal` message (`parseGoalCommand`); one with attachments is an ordinary prompt.
pub fn parse(text: &str, attachments: bool) -> Option<GoalCall> {
    if attachments {
        return None;
    }
    let rest = text.trim().strip_prefix("/goal")?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let argument = rest.trim();
    Some(match argument.to_lowercase().as_str() {
        "" | "edit" => GoalCall::Show,
        "clear" => GoalCall::Clear,
        "pause" => GoalCall::Pause,
        "resume" => GoalCall::Resume,
        _ => GoalCall::Set(argument.to_owned()),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalStatus {
    Active,
    Paused,
    Blocked,
    UsageLimited,
    BudgetLimited,
    Complete,
}

impl GoalStatus {
    /// Codex's name (`ThreadGoalStatus`).
    pub fn from_codex(status: &str) -> GoalStatus {
        match status {
            "paused" => GoalStatus::Paused,
            "blocked" => GoalStatus::Blocked,
            "usageLimited" => GoalStatus::UsageLimited,
            "budgetLimited" => GoalStatus::BudgetLimited,
            "complete" => GoalStatus::Complete,
            _ => GoalStatus::Active,
        }
    }
}

/// A chat's goal as Codex last reported it (`ThreadGoal`).
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadGoal {
    pub objective: String,
    pub status: GoalStatus,
    pub tokens_used: i64,
    pub token_budget: Option<i64>,
    pub time_used_seconds: i64,
}

impl ThreadGoal {
    /// The line's title (`presentProviderGoal`): "Pursuing goal · 12k tokens · 3m".
    pub fn title(&self, working: bool) -> String {
        let title = match self.status {
            GoalStatus::Active if !working => "Goal set",
            GoalStatus::Active => "Pursuing goal",
            GoalStatus::Paused => "Goal paused",
            GoalStatus::Blocked => "Goal blocked",
            GoalStatus::UsageLimited => "Goal hit a usage limit",
            GoalStatus::BudgetLimited => "Goal reached its token budget",
            GoalStatus::Complete => "Goal complete",
        };
        let mut usage = Vec::new();
        if self.tokens_used > 0 {
            usage.push(match self.token_budget {
                Some(budget) => format!("{} / {} tokens", tokens(self.tokens_used), tokens(budget)),
                None => format!("{} tokens", tokens(self.tokens_used)),
            });
        }
        if self.time_used_seconds >= 60 {
            usage.push(crate::limits::wait(self.time_used_seconds * 1000));
        }
        if usage.is_empty() { title.to_owned() } else { format!("{title} · {}", usage.join(" · ")) }
    }

    /// Resume is offered (`canResume`): it isn't working or done.
    pub fn can_resume(&self) -> bool {
        !matches!(self.status, GoalStatus::Active | GoalStatus::Complete)
    }

    /// `/goal` alone (`describeCodexGoal`): "Goal paused: all tests pass".
    pub fn describe(&self) -> String {
        let status = match self.status {
            GoalStatus::Active => "active",
            GoalStatus::Paused => "paused",
            GoalStatus::Blocked => "blocked",
            GoalStatus::UsageLimited => "usage limited",
            GoalStatus::BudgetLimited => "budget limited",
            GoalStatus::Complete => "complete",
        };
        format!("Goal {status}: {}", self.objective)
    }
}

fn tokens(count: i64) -> String {
    if count < 1000 {
        count.to_string()
    } else if count < 1_000_000 {
        format!("{}k", (count as f64 / 1000.).round() as i64)
    } else {
        format!("{:.1}M", count as f64 / 1_000_000.).replace(".0M", "M")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_commands_read_as_t3s() {
        assert_eq!(parse("/goal", false), Some(GoalCall::Show));
        assert_eq!(parse("  /goal edit ", false), Some(GoalCall::Show));
        assert_eq!(parse("/goal Clear", false), Some(GoalCall::Clear));
        assert_eq!(parse("/goal pause", false), Some(GoalCall::Pause));
        assert_eq!(parse("/goal resume", false), Some(GoalCall::Resume));
        assert_eq!(parse("/goal all tests in api pass", false), Some(GoalCall::Set("all tests in api pass".into())));
        assert_eq!(parse("/goals", false), None);
        assert_eq!(parse("/goal tests pass", true), None);
        assert_eq!(parse("set a /goal", false), None);
    }

    #[test]
    fn a_goal_reads_as_t3_shows_it() {
        let goal = ThreadGoal {
            objective: "Tests pass".into(),
            status: GoalStatus::Active,
            tokens_used: 12_400,
            token_budget: None,
            time_used_seconds: 190,
        };
        assert_eq!(goal.title(true), "Pursuing goal · 12k tokens · 4m");
        assert_eq!(goal.title(false), "Goal set · 12k tokens · 4m");
        let paused = ThreadGoal { status: GoalStatus::Paused, tokens_used: 0, time_used_seconds: 5, token_budget: Some(50_000), ..goal };
        assert_eq!(
            (paused.title(false), paused.can_resume(), paused.describe()),
            ("Goal paused".into(), true, "Goal paused: Tests pass".into())
        );
    }
}
