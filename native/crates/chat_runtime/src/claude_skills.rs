//! Claude Code's skills for the `$` picker, found on disk as T3 Code's
//! `discoverClaudeSkills` finds them (`Drivers/ClaudeSkills.ts`, upstream
//! 5cc99e1, MIT): one `SKILL.md` folder per skill in `<config dir>/skills`
//! (user) and the vault's `.claude/skills` (project), the user's winning on a
//! name. The CLI's `reload_skills` leaves out skills marked
//! `disable-model-invocation`, which only the user can start, so it can't be
//! the picker's source.
//!
//! A skill is named by its folder, not its frontmatter `name`, as the CLI
//! names it. Skills marked `user-invocable: false`, or switched `off` by a
//! `skillOverrides` setting, are for Claude alone or not at all and aren't
//! offered.

use chat_model::ChatSkill;
use note_model::frontmatter::{Frontmatter, PropertyValue, inspect_frontmatter};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The skills `claude` would load in `cwd`, sorted by name.
pub fn discover(cwd: &Path) -> Vec<ChatSkill> {
    let config = config_dir(cwd);
    discover_in(&config, cwd, &overrides(&config, cwd))
}

fn discover_in(config: &Path, cwd: &Path, overrides: &HashMap<String, String>) -> Vec<ChatSkill> {
    let mut skills: Vec<ChatSkill> = Vec::new();
    for (root, scope) in [(config.join("skills"), "user"), (cwd.join(".claude").join("skills"), "project")] {
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        let mut names: Vec<String> = entries.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect();
        names.sort();
        for entry in names {
            let name = entry.trim().to_owned();
            if name.is_empty() || name.starts_with('.') || skills.iter().any(|s| s.name == name) {
                continue;
            }
            let file = root.join(&entry).join("SKILL.md");
            let Ok(text) = std::fs::read_to_string(&file) else { continue };
            let Some(front) = header(&text) else { continue };
            if front.user_invocable == Some(false) || overrides.get(&name).is_some_and(|v| v == "off") {
                continue;
            }
            skills.push(ChatSkill {
                name,
                description: front.description,
                path: Some(file.to_string_lossy().into_owned()),
                scope: Some(scope.into()),
                ..Default::default()
            });
        }
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

struct Header {
    description: Option<String>,
    user_invocable: Option<bool>,
}

/// The frontmatter's description and `user-invocable`; `None` when the header
/// can't be read, as Claude Code won't load that skill either.
fn header(text: &str) -> Option<Header> {
    let properties = match inspect_frontmatter(text) {
        Frontmatter::None => return Some(Header { description: None, user_invocable: None }),
        Frontmatter::Invalid { .. } => return None,
        front => front.properties().to_vec(),
    };
    let get = |name: &str| properties.iter().find(|p| p.name == name).map(|p| &p.value);
    let description = match get("description") {
        Some(PropertyValue::Text(text)) => Some(text.trim().to_owned()).filter(|t| !t.is_empty()),
        _ => None,
    };
    Some(Header { description, user_invocable: get("user-invocable").and_then(boolean) })
}

/// Claude Code reads YAML 1.1 booleans (`yes`/`no`, `on`/`off`, `1`/`0`).
fn boolean(value: &PropertyValue) -> Option<bool> {
    match value {
        PropertyValue::Bool(value) => Some(*value),
        PropertyValue::Number(n) if *n == 1.0 => Some(true),
        PropertyValue::Number(n) if *n == 0.0 => Some(false),
        PropertyValue::Text(text) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "y" => Some(true),
            "false" | "no" | "off" | "n" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// `CLAUDE_CONFIG_DIR` (relative to the cwd, unexpanded, as the CLI gets it),
/// else `~/.claude`.
fn config_dir(cwd: &Path) -> PathBuf {
    match std::env::var("CLAUDE_CONFIG_DIR").map(|v| v.trim().to_owned()) {
        Ok(dir) if !dir.is_empty() => cwd.join(dir),
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".claude"),
    }
}

/// `skillOverrides` from the settings Claude Code merges, lowest precedence
/// first: user, project, project-local, the repository root's local file
/// (when the vault sits below a `.git`), then the administrator's policy. A
/// file with any value outside the four the CLI accepts is ignored whole, as
/// the CLI ignores it.
fn overrides(config: &Path, cwd: &Path) -> HashMap<String, String> {
    let mut files = vec![config.join("settings.json"), cwd.join(".claude/settings.json"), cwd.join(".claude/settings.local.json")];
    if let Some(root) = cwd.ancestors().find(|dir| dir.join(".git").exists()).filter(|root| *root != cwd) {
        files.push(root.join(".claude/settings.local.json"));
    }
    files.push(PathBuf::from(if cfg!(target_os = "macos") {
        "/Library/Application Support/ClaudeCode/managed-settings.json"
    } else {
        "/etc/claude-code/managed-settings.json"
    }));
    let mut merged = HashMap::new();
    for file in files {
        let Some(map) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.get("skillOverrides")?.as_object().cloned())
        else {
            continue;
        };
        let valid = map.values().all(|v| matches!(v.as_str(), Some("on" | "name-only" | "user-invocable-only" | "off")));
        if valid {
            merged.extend(map.into_iter().map(|(name, v)| (name, v.as_str().unwrap_or_default().to_owned())));
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(root: &Path, name: &str, header: &str) {
        std::fs::create_dir_all(root.join(name)).unwrap();
        std::fs::write(root.join(name).join("SKILL.md"), format!("{header}\n# {name}\n")).unwrap();
    }

    #[test]
    fn finds_user_and_project_skills_as_claude_code_loads_them() {
        let root = std::env::temp_dir().join(format!("claude-skills-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (config, vault) = (root.join("config"), root.join("vault"));
        let (user, project) = (config.join("skills"), vault.join(".claude/skills"));
        skill(&user, "html-explainer", "---\nname: Explainer Documents\ndescription: Explainers\ndisable-model-invocation: true\n---");
        skill(&user, "brain", "---\ndescription: Vault\n---");
        skill(&user, "hidden", "---\ndescription: For Claude\nuser-invocable: no\n---");
        skill(&user, "switched-off", "---\ndescription: Off\n---");
        skill(&user, "broken", "---\ndescription: [unclosed\n---");
        skill(&project, "brain", "---\ndescription: Project copy\n---");
        skill(&project, "plain", "");
        std::fs::create_dir_all(user.join("no-skill-file")).unwrap();
        let overrides = HashMap::from([("switched-off".to_owned(), "off".to_owned())]);
        let skills = discover_in(&config, &vault, &overrides);
        let found: Vec<_> = skills.iter().map(|s| (s.name.as_str(), s.description.as_deref(), s.scope.as_deref())).collect();
        assert_eq!(
            found,
            [
                ("brain", Some("Vault"), Some("user")),
                ("html-explainer", Some("Explainers"), Some("user")),
                ("plain", None, Some("project"))
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
