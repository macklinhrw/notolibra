//! The app tools catalogue (docs/native-chat.md, D14): every tool the chat's
//! agents can call, defined once. The specs the agents are offered, the
//! instructions' tool paragraphs, the work-log titles and the developer
//! screen all read [`catalogue`].
//!
//! - **A tool** is a [`Tool`]: name, category, effect, description, input
//!   schema, work-log title and handler.
//! - **A handler** is `fn(Call, &mut App) -> Task<ToolResult>`, run on the
//!   UI thread: it reads live state (tabs, drafts, readers) there and moves
//!   slow work (index queries, text extraction) to a background task, or
//!   answers at once with [`ready`].
//! - **Domains** (`workspace`, `notes`, `search`, `readers`, `web`,
//!   `browser`, `terminal`, `tasks`, `app`) each list their tools; [`host`] serves them to the chats.

pub mod agent_control;
pub mod app;
pub use app_core::agent_args as args;
pub mod browser;
pub use crate::chat::chat_tools as chats;
pub mod check;
pub use crate::learn::learn_tools as learn;
pub mod host;
pub mod notes;
pub mod readers;
pub mod screen;
pub mod search;
pub mod tab_control;
pub mod tasks;
pub mod terminal;
pub use crate::learn::visual_tools as visuals;
pub mod web;
pub mod workspace;

pub use crate::agent_tools::*;
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Every tool, by category.
pub fn catalogue() -> &'static [Tool] {
    static ALL: OnceLock<Vec<Tool>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = Vec::new();
        all.extend(workspace::tools());
        all.extend(notes::tools());
        all.extend(search::tools());
        all.extend(readers::tools());
        all.extend(web::tools());
        all.extend(browser::tools());
        all.extend(tab_control::tools());
        all.extend(terminal::tools());
        all.extend(tasks::tools());
        all.extend(chats::tools());
        all.extend(learn::tools());
        all.extend(crate::learn::list_tools::tools());
        all.extend(crate::learn::packs::tools());
        all.extend(app::tools());
        all.extend(visuals::tools());
        all
    })
}

pub fn find(name: &str) -> Option<&'static Tool> {
    catalogue().iter().find(|tool| tool.name == name)
}

/// What chat sessions run with (`crate::agent_tools::session_tools`).
pub fn session_tools(vault: PathBuf, learn: bool, cx: &mut App) -> (std::sync::Arc<dyn chat_runtime::tools::ToolHost>, String) {
    let space = if learn { crate::chat::Space::Learn } else { crate::chat::Space::Chat };
    (host::host(vault, space, cx), guide(space))
}

/// The instructions' paragraphs for the categories a space's chats are offered.
pub fn guide(space: crate::chat::Space) -> String {
    Category::ALL
        .iter()
        .filter(|c| c.offered_in(space == crate::chat::Space::Learn) && catalogue().iter().any(|t| t.category == **c))
        .map(|c| c.guide())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The work log's wording for a call, for every session
/// (`chat_runtime::tools::set_titles`).
pub fn install_titles() {
    chat_runtime::tools::set_titles(std::sync::Arc::new(|name, args, running| {
        find(name).map(|tool| (tool.title)(&Args::from_value(args), running))
    }));
    chat_runtime::tools::set_sites(std::sync::Arc::new(browser::site::site_for));
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui_kit's glob brings its own `test` attribute.
    use core::prelude::v1::test;

    #[test]
    fn the_catalogue_is_well_formed() {
        let mut names = std::collections::HashSet::new();
        for tool in catalogue() {
            assert!(names.insert(tool.name), "{} is defined twice", tool.name);
            assert!(tool.name.chars().all(|c| c.is_ascii_lowercase() || c == '_'), "{} is snake_case", tool.name);
            assert!(tool.description.len() > 20, "{} says what it does", tool.name);
            let schema = tool.input_schema();
            let properties = schema["properties"].as_object().expect("properties");
            for required in schema["required"].as_array().unwrap() {
                assert!(properties.contains_key(required.as_str().unwrap()), "{}: {required} is a property", tool.name);
            }
            for (key, property) in properties {
                assert!(property.get("type").is_some() || property.get("enum").is_some(), "{}.{key} has a type", tool.name);
            }
        }
    }

    #[test]
    fn electrons_tools_keep_their_names() {
        for name in [
            "reader_state",
            "document_outline",
            "read_pdf",
            "read_book",
            "search_document",
            "tasks_schedule",
            "tasks_find",
            "task_add",
            "task_update",
            "task_complete",
            "task_skip",
            "task_move_occurrence",
            "task_change_following",
            "day_reset",
            "task_delete",
        ] {
            assert!(find(name).is_some(), "{name}");
        }
    }

    #[test]
    fn clip_cuts_at_a_line_and_says_so() {
        let text = "one\ntwo\nthree\nfour";
        assert_eq!(clip(text, 100, "x"), text);
        let cut = clip(text, 10, "pass offset");
        assert!(cut.starts_with("one\ntwo\n") && cut.contains("pass offset"), "{cut}");
    }
}
