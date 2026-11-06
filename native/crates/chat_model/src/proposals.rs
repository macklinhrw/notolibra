//! Proposed task changes in replies (docs/tasks.md → Redesign, November 5,
//! 2026): the chat's Tasks tools that change the schedule add rows to a
//! proposal instead of applying them, and their answer carries a marker
//! naming it, as `html_render`'s does a visual (`crate::visuals`). The
//! timeline shows the proposal's card once, after the latest step that
//! named it, and never folds it away.

use crate::types::{ActivityKind, ActivityStatus, ChatActivity};

const OPEN: &str = "<notolibra-proposal id=\"";

/// The marker a proposing tool puts in its answer for the proposal `id`.
pub fn marker(id: &str) -> String {
    format!("{OPEN}{id}\"/>")
}

/// The proposal a step's output names: an id of letters, digits and dashes.
pub fn proposal_id(output: &str) -> Option<&str> {
    let start = output.find(OPEN)? + OPEN.len();
    let rest = &output[start..];
    let id = &rest[..rest.find('"')?];
    (!id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then_some(id)
}

/// The proposal a finished app tool step added to, if any.
pub fn of_activity(activity: &ChatActivity) -> Option<&str> {
    if activity.kind != ActivityKind::Tool || activity.status != ActivityStatus::Completed {
        return None;
    }
    proposal_id(activity.output.as_deref()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_marker() {
        let text = format!("Proposed #2.\n{}", marker("proposal-6a1-3"));
        assert_eq!(proposal_id(&text), Some("proposal-6a1-3"));
        assert_eq!(proposal_id("nothing"), None);
        assert_eq!(proposal_id("<notolibra-proposal id=\"../x\"/>"), None);
    }
}
