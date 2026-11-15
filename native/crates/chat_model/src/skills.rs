//! Skills and the composer's `/` and `$` menus (`src/shared/chat-skills.ts`,
//! `dispatchSkill` in `electron/claude/skills.ts`, `composerTrigger` in
//! `src/chat/composer-editor.ts`; after T3 Code's SkillInlineText,
//! ClaudeSkillDispatch and detectComposerTrigger, upstream ff1db03 and
//! 5cc99e1, MIT).
//!
//! A prompt names a skill as Codex's own mention, `$name`: Codex gets the
//! text unchanged and loads the skill; Claude Code reads skills as slash
//! commands, so its last mention becomes `/name …` ([`dispatch_skill`]).
//! A name needs a letter, so `$20` stays prose.

use crate::types::ChatSkill;

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-')
}

/// A `$name` mention: its byte range (the `$` included) and the name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillReference {
    pub start: usize,
    pub end: usize,
    pub name: String,
}

/// `skillReferences`: every `$name` that starts the text or follows
/// whitespace and ends at whitespace or the end.
pub fn skill_references(text: &str) -> Vec<SkillReference> {
    let mut out = Vec::new();
    for (at, c) in text.char_indices() {
        if c != '$' || text[..at].chars().next_back().is_some_and(|b| !b.is_whitespace()) {
            continue;
        }
        let rest = &text[at + 1..];
        let len = rest.find(|c: char| !name_char(c)).unwrap_or(rest.len());
        let name = &rest[..len];
        let ends = rest[len..].chars().next().is_none_or(char::is_whitespace);
        if !name.is_empty()
            && ends
            && name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && name.chars().any(|c| c.is_ascii_alphabetic())
        {
            out.push(SkillReference { start: at, end: at + 1 + len, name: name.to_owned() });
        }
    }
    out
}

fn title_case(name: &str) -> String {
    name.split(|c: char| c.is_whitespace() || matches!(c, ':' | '_' | '-'))
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `skillLabel`: the skill's own display name, else its name in title case.
pub fn skill_label(skill: &ChatSkill) -> String {
    skill.display_name.as_deref().map(str::trim).filter(|d| !d.is_empty()).map(str::to_owned).unwrap_or_else(|| title_case(&skill.name))
}

/// `searchSkills`: skills whose name, label or description match every word
/// of `query`; names starting with the first word first, then containing it.
pub fn search_skills<'a>(skills: &'a [ChatSkill], query: &str) -> Vec<&'a ChatSkill> {
    let terms: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let mut scored: Vec<(u8, &ChatSkill)> = skills
        .iter()
        .filter_map(|skill| {
            let name = skill.name.to_lowercase();
            let text =
                format!("{name} {} {}", skill_label(skill).to_lowercase(), skill.description.as_deref().unwrap_or("").to_lowercase());
            if !terms.iter().all(|t| text.contains(t.as_str())) {
                return None;
            }
            let score = match terms.first() {
                Some(first) if name.starts_with(first.as_str()) => 0,
                Some(first) if name.contains(first.as_str()) => 1,
                _ => 2,
            };
            Some((score, skill))
        })
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
    scored.into_iter().map(|(_, s)| s).collect()
}

/// `dispatchSkill`: Claude Code expands a slash command only at the start of
/// the last text block, so the last mentioned skill becomes `/name …` with
/// the rest of the message as its arguments, and earlier mentions are
/// written `/name`. `None` for the command when no known skill is named.
pub fn dispatch_skill(text: &str, known: &dyn Fn(&str) -> bool) -> (String, Option<String>) {
    let mentions: Vec<SkillReference> = skill_references(text).into_iter().filter(|r| known(&r.name)).collect();
    let Some(last) = mentions.last() else { return (text.to_owned(), None) };
    let mut leading = String::new();
    let mut at = 0;
    for mention in &mentions[..mentions.len() - 1] {
        leading.push_str(&text[at..mention.start]);
        leading.push('/');
        leading.push_str(&mention.name);
        at = mention.end;
    }
    leading.push_str(&text[at..last.start]);
    (leading.trim_end().to_owned(), Some(format!("/{}{}", last.name, &text[last.end..])))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerKind {
    /// `/` as a line's first word: commands and skills.
    Command,
    /// `$` anywhere: skills.
    Skill,
}

/// What the text before the caret asks for (`composerTrigger`): its kind,
/// the byte range to replace and the query typed so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub kind: TriggerKind,
    pub from: usize,
    pub to: usize,
    pub query: String,
}

/// `composerTrigger` for `/` and `$` (the `@` menu is the chips'). `caret`
/// is a byte offset; chips (`brain-context://` links) never trigger.
pub fn composer_trigger(text: &str, caret: usize) -> Option<Trigger> {
    let caret = caret.min(text.len());
    if !text.is_char_boundary(caret) {
        return None;
    }
    let line_start = text[..caret].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..caret];
    // A path (`/tmp/x.sh`) isn't a command (T3 deb5b3941).
    if let Some(query) = before.strip_prefix('/')
        && !query.contains(char::is_whitespace)
        && !query.contains('/')
        && query.chars().count() <= 60
    {
        return Some(Trigger { kind: TriggerKind::Command, from: line_start, to: caret, query: query.to_owned() });
    }
    let dollar = before.rfind('$')?;
    let query = &before[dollar + 1..];
    let preceded = before[..dollar].chars().next_back().is_none_or(char::is_whitespace);
    // A price (`$5`) isn't a skill: a name starts with a letter (T3 1ee024173).
    if !preceded || query.chars().count() > 60 || !query.chars().all(name_char) || query.chars().next().is_some_and(|c| !c.is_alphabetic())
    {
        return None;
    }
    let from = line_start + dollar;
    let in_chip = crate::context::context_references(text).iter().any(|r| from >= r.start && from < r.end);
    (!in_chip).then(|| Trigger { kind: TriggerKind::Skill, from, to: caret, query: query.to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(name: &str, display: Option<&str>, description: Option<&str>) -> ChatSkill {
        ChatSkill {
            name: name.into(),
            display_name: display.map(str::to_owned),
            description: description.map(str::to_owned),
            ..Default::default()
        }
    }

    #[test]
    fn finds_mentions_that_need_a_letter() {
        let refs = skill_references("Use $brain then $20 and $code-review: x$y $done");
        let names: Vec<&str> = refs.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["brain", "code-review:", "done"]);
        assert_eq!((refs[0].start, refs[0].end), (4, 10));
        assert_eq!(skill_references("$a:b-c_d").first().map(|r| r.name.as_str()), Some("a:b-c_d"));
    }

    #[test]
    fn labels_and_searches_as_t3_does() {
        assert_eq!(skill_label(&skill("code-review", None, None)), "Code Review");
        assert_eq!(skill_label(&skill("brain", Some(" Brain notes "), None)), "Brain notes");
        let skills = [
            skill("vault-brain", None, Some("Vault notes")),
            skill("brain", None, None),
            skill("dataviz", None, Some("Charts for the brain")),
        ];
        let names: Vec<&str> = search_skills(&skills, "brain").iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["brain", "vault-brain", "dataviz"]);
        assert_eq!(search_skills(&skills, "").len(), 3);
    }

    #[test]
    fn claude_gets_the_last_skill_as_a_slash_command() {
        let known = |name: &str| ["brain", "review"].contains(&name);
        assert_eq!(
            dispatch_skill("Please $brain then $review the note", &known),
            ("Please /brain then".to_owned(), Some("/review the note".to_owned()))
        );
        assert_eq!(dispatch_skill("$review", &known), (String::new(), Some("/review".to_owned())));
        assert_eq!(dispatch_skill("Costs $20 and $other", &known), ("Costs $20 and $other".to_owned(), None));
    }

    #[test]
    fn triggers_on_slash_at_line_start_and_dollar_anywhere() {
        assert_eq!(composer_trigger("/comp", 5), Some(Trigger { kind: TriggerKind::Command, from: 0, to: 5, query: "comp".into() }));
        assert_eq!(composer_trigger("hi\n/", 4).map(|t| (t.kind, t.from)), Some((TriggerKind::Command, 3)));
        assert_eq!(composer_trigger("a /x", 4), None);
        assert_eq!(composer_trigger("/compact now", 12), None);
        assert_eq!(composer_trigger("use $bra", 8), Some(Trigger { kind: TriggerKind::Skill, from: 4, to: 8, query: "bra".into() }));
        assert_eq!(composer_trigger("x$bra", 5), None);
        assert_eq!(composer_trigger("[Note](brain-context://v1/note/$a)", 33), None);
    }

    #[test]
    fn paths_and_prices_open_no_menu() {
        assert!(composer_trigger("/tmp/x.sh", 9).is_none());
        assert!(composer_trigger("/tmp/", 5).is_none());
        assert_eq!(composer_trigger("/tmp", 4).map(|t| t.kind), Some(TriggerKind::Command));
        assert!(composer_trigger("It costs $5", 11).is_none());
        assert!(composer_trigger("It costs $50.", 13).is_none());
        assert_eq!(composer_trigger("Use $", 5).map(|t| t.kind), Some(TriggerKind::Skill));
        assert_eq!(composer_trigger("Use $br", 7).map(|t| t.query), Some("br".to_owned()));
    }
}
