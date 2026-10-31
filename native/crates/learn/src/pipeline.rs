//! The lesson pipeline (docs/learn-pipeline.md): the stages a lesson goes
//! through as its agents make it, and the agents' roles with their
//! instructions (`prompts/`, compiled in).
//!
//! A lesson's tutor chat (`tutor` in the lesson note) is the orchestrator;
//! every other role runs as a chat the tutor starts. A role is named on its
//! chat, and the chat engine adds the role's instructions to the standing
//! ones when a session starts, so improved prompts reach existing lessons.

/// Where a lesson is in its making (`stage` in the lesson note).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// The goal is given (New lesson).
    Goal,
    /// The tutor and the learner make the goal unambiguous.
    Clarify,
    /// The researcher builds and filters the source pool.
    Research,
    /// The learner supplies paid sources, when any are needed.
    Sources,
    /// The librarian downloads and converts the short list.
    Ingest,
    /// Content map, objectives with Bloom levels, sequence and atoms.
    Curriculum,
    /// Each objective's question pool, verified.
    Questions,
    /// The diagnostic is written; the learner takes it (the note's HALT).
    Diagnostic,
    /// The graph is rebuilt from the diagnostic.
    Rebuild,
    /// The teaching loop.
    Teaching,
}

impl Stage {
    pub const ALL: [Stage; 10] = [Stage::Goal, Stage::Clarify, Stage::Research, Stage::Sources, Stage::Ingest, Stage::Curriculum, Stage::Questions, Stage::Diagnostic, Stage::Rebuild, Stage::Teaching];

    pub fn id(self) -> &'static str {
        match self {
            Stage::Goal => "goal",
            Stage::Clarify => "clarify",
            Stage::Research => "research",
            Stage::Sources => "sources",
            Stage::Ingest => "ingest",
            Stage::Curriculum => "curriculum",
            Stage::Questions => "questions",
            Stage::Diagnostic => "diagnostic",
            Stage::Rebuild => "rebuild",
            Stage::Teaching => "teaching",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Stage::Goal => "Goal",
            Stage::Clarify => "Clarify",
            Stage::Research => "Research",
            Stage::Sources => "Sources",
            Stage::Ingest => "Ingest",
            Stage::Curriculum => "Curriculum",
            Stage::Questions => "Questions",
            Stage::Diagnostic => "Diagnostic",
            Stage::Rebuild => "Rebuild",
            Stage::Teaching => "Teaching",
        }
    }

    /// What happens in it, one line.
    pub fn description(self) -> &'static str {
        match self {
            Stage::Goal => "The learner gives the goal.",
            Stage::Clarify => "The tutor and the learner make the goal unambiguous.",
            Stage::Research => "The researcher builds, researches and filters the source pool.",
            Stage::Sources => "The learner supplies the paid sources the short list needs.",
            Stage::Ingest => "The librarian downloads and converts the short list.",
            Stage::Curriculum => "Content map, learning objectives with Bloom levels, the sequence and the atoms.",
            Stage::Questions => "Each objective's question pool, human-written questions first, verified.",
            Stage::Diagnostic => "The diagnostic is written, then the learner takes it.",
            Stage::Rebuild => "The graph is rebuilt from the diagnostic's results.",
            Stage::Teaching => "Explainers, quizzes and decisions, one skill at a time.",
        }
    }

    pub fn parse(text: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|s| s.id() == text.trim())
    }
}

/// An agent's role: its id (on its chat), name, what it does and its instructions.
#[derive(Clone, Copy, Debug)]
pub struct Role {
    pub id: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
    pub instructions: &'static str,
}

/// The tutor: the lesson's orchestrator, the chat the learner talks to.
pub const TUTOR: &str = "tutor";

/// Every role, the tutor first.
pub const ROLES: &[Role] = &[
    Role { id: TUTOR, name: "Tutor", summary: "Orchestrates the lesson: talks with the learner, keeps its stage, starts the other agents and makes every teaching decision.", instructions: include_str!("../prompts/tutor.md") },
    Role { id: "researcher", name: "Researcher", summary: "Builds the source pool, researches each source in depth, rates and filters them, and writes Research/Sources.md with the short list.", instructions: include_str!("../prompts/researcher.md") },
    Role { id: "librarian", name: "Librarian", summary: "Downloads and converts the short list's sources (OCR, transcripts) and records where each lives.", instructions: include_str!("../prompts/librarian.md") },
    Role { id: "curriculum", name: "Curriculum designer", summary: "Writes the content map, the learning objectives with Bloom levels, the sequence and its plan, and the atoms.", instructions: include_str!("../prompts/curriculum.md") },
    Role { id: "question-researcher", name: "Question researcher", summary: "Builds an objective's question pool: human-written questions first, then adaptations, then original ones, each with its source.", instructions: include_str!("../prompts/question-researcher.md") },
    Role { id: "question-verifier", name: "Question verifier", summary: "Solves every new pool question cold and checks its key, steps, Bloom level, difficulty and clarity; rejects or repairs.", instructions: include_str!("../prompts/question-verifier.md") },
    Role { id: "quiz-writer", name: "Quiz writer", summary: "Assembles a diagnostic or quiz from unused, verified pool questions.", instructions: include_str!("../prompts/quiz-writer.md") },
    Role { id: "explainer", name: "Explainer writer", summary: "Writes one skill's HTML explainer, just in time, ending with a pointer to its quiz.", instructions: include_str!("../prompts/explainer.md") },
    Role { id: "reviewer-correctness", name: "Reviewer A", summary: "Reviews an explainer as a learner: correctness, consistency and explanation gaps.", instructions: include_str!("../prompts/reviewer-correctness.md") },
    Role { id: "reviewer-experience", name: "Reviewer B", summary: "Reviews an explainer as a learner: pacing, flow, visual grounding and friction.", instructions: include_str!("../prompts/reviewer-experience.md") },
];

pub fn role(id: &str) -> Option<&'static Role> {
    ROLES.iter().find(|r| r.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_and_roles_are_well_formed() {
        for stage in Stage::ALL {
            assert_eq!(Stage::parse(stage.id()), Some(stage));
        }
        let mut ids = std::collections::HashSet::new();
        for role in ROLES {
            assert!(ids.insert(role.id), "{} twice", role.id);
            assert!(role.instructions.len() > 400, "{} has instructions", role.id);
            assert!(role.instructions.starts_with("# "), "{} starts with its title", role.id);
        }
        assert_eq!(ROLES[0].id, TUTOR);
    }
}
