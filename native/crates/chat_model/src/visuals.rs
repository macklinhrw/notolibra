//! Visuals in replies (docs/native-chat.md → Visuals in replies, after T3
//! Code's `html_render`, upstream d897d3f): an agent shows a page in the
//! explainer format above its reply with the app tool `html_render`. The
//! tool's answer carries a marker naming the stored page; the timeline
//! reads it from the step's output (as T3's `htmlRenderFromToolItem` reads
//! the tool item) and shows the visual as its own row, never folded.

use crate::types::{ActivityKind, ActivityStatus, ChatActivity};

const OPEN: &str = "<notolibra-visual id=\"";

/// The marker `html_render` puts in its answer for the visual `id`.
pub fn marker(id: &str) -> String {
    format!("{OPEN}{id}\"/>")
}

/// The visual a step's output names: an id of letters, digits and dashes.
pub fn visual_id(output: &str) -> Option<&str> {
    let start = output.find(OPEN)? + OPEN.len();
    let rest = &output[start..];
    let id = &rest[..rest.find('"')?];
    (!id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then_some(id)
}

/// The visual a finished app tool step showed, if any.
pub fn of_activity(activity: &ChatActivity) -> Option<&str> {
    if activity.kind != ActivityKind::Tool || activity.status != ActivityStatus::Completed {
        return None;
    }
    visual_id(activity.output.as_deref()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_names_its_visual() {
        let text = format!("Shown above your reply.\n{}", marker("3f2a-9c"));
        assert_eq!(visual_id(&text), Some("3f2a-9c"));
        assert_eq!(visual_id("no visual here"), None);
        assert_eq!(visual_id("<notolibra-visual id=\"../etc\"/>"), None);
        assert_eq!(visual_id("<notolibra-visual id=\"\"/>"), None);
    }
}
