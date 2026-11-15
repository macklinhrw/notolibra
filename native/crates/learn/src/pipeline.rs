//! The lesson pipeline (docs/learn-pipeline.md; docs/learn-course-design.md,
//! section 8, for lessons shaped like courses): the stages a lesson goes
//! through as its agents make it, and the agents' roles with their
//! instructions (`prompts/`, compiled in).
//!
//! Since November 2, 2026 a lesson is planned backwards from its
//! deliverables: the researcher records each course's structure, the
//! curriculum plans assignments first, the assignment builder turns them
//! into assignment atoms beside the question pools, the diagnostic is the
//! first placement (and counts), and the rebuild is a course adjustment.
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
    /// The researcher builds and filters the source pool, and records each
    /// course's structure (what it assigns, its assignments, checks and grading).
    Research,
    /// The learner supplies paid sources, when any are needed.
    Sources,
    /// The librarian downloads and converts the short list.
    Ingest,
    /// Planned backwards from the deliverables: assignments, units, the
    /// atoms as the vocabulary for diagnosis, the grading breakdown; the
    /// lists it assigns imported as decks (`crate::list`), each import's
    /// report seen by the learner before the stage ends.
    Curriculum,
    /// Each objective's question pool (production questions first) and the
    /// assignment atoms, verified.
    Questions,
    /// The first placement is written; the learner takes it (the note's
    /// HALT). It counts as evidence.
    Diagnostic,
    /// A course adjustment from the placement.
    Rebuild,
    /// The teaching loop.
    Teaching,
}

impl Stage {
    pub const ALL: [Stage; 10] = [
        Stage::Goal,
        Stage::Clarify,
        Stage::Research,
        Stage::Sources,
        Stage::Ingest,
        Stage::Curriculum,
        Stage::Questions,
        Stage::Diagnostic,
        Stage::Rebuild,
        Stage::Teaching,
    ];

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
            Stage::Research => {
                "The researcher builds and filters the source pool, and records each course's structure: what it assigns, its assignments, checks and grading."
            }
            Stage::Sources => "The learner supplies the paid sources the short list needs.",
            Stage::Ingest => "The librarian downloads and converts the short list.",
            Stage::Curriculum => {
                "Planned backwards from the deliverables: assignments, then units of study, check and assignment, then the atoms, each skill's content and the grading breakdown; lists become decks, imported by the deck builder and their reports shown to the learner."
            }
            Stage::Questions => {
                "Question pools (written and code answers first, human-written first) and the assignment atoms, each verified."
            }
            Stage::Diagnostic => {
                "The first placement: written, then taken question by question where an answer settles the most. It counts."
            }
            Stage::Rebuild => "A course adjustment from the placement: credit, add, drop and reorder, logged and undoable.",
            Stage::Teaching => {
                "Study, checks and assignments, re-checks until mastery, and course adjustments, until the lesson's grade is reached."
            }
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
    Role {
        id: TUTOR,
        name: "Tutor",
        summary: "Orchestrates the lesson: talks with the learner, keeps its stage, starts the other agents and makes every teaching decision.",
        instructions: include_str!("../prompts/tutor.md"),
    },
    Role {
        id: "researcher",
        name: "Researcher",
        summary: "Builds the source pool, researches each source in depth, rates and filters them, records each course's structure and grading, and writes Research/Sources.md with the short list.",
        instructions: include_str!("../prompts/researcher.md"),
    },
    Role {
        id: "librarian",
        name: "Librarian",
        summary: "Downloads and converts the short list's sources (OCR, transcripts) and records where each lives.",
        instructions: include_str!("../prompts/librarian.md"),
    },
    Role {
        id: "curriculum",
        name: "Curriculum designer",
        summary: "Plans backwards from the deliverables: the content map, the assignments, the units, the atoms with their content and kind, the sequence and the grading breakdown.",
        instructions: include_str!("../prompts/curriculum.md"),
    },
    Role {
        id: "question-researcher",
        name: "Question researcher",
        summary: "Builds an objective's question pool: written and code questions first, with rubrics and `uses`; human-written first, then adaptations, then original ones, each with its source.",
        instructions: include_str!("../prompts/question-researcher.md"),
    },
    Role {
        id: "assignment-builder",
        name: "Assignment builder",
        summary: "Turns a source's assignment into an assignment atom: spec, parts, starter files, visible and hidden checks, a rubric whose criteria name skills, the reference and exemplar kept hidden.",
        instructions: include_str!("../prompts/assignment-builder.md"),
    },
    Role {
        id: "deck-builder",
        name: "Deck builder",
        summary: "Turns one list (CSV, TSV, a Markdown table, an Anki export) into decks: inspects it, cleans a copy if needed, maps its columns and imports it with the app, and chooses the links a pack's import couldn't.",
        instructions: include_str!("../prompts/deck-builder.md"),
    },
    Role {
        id: "question-verifier",
        name: "Question verifier",
        summary: "Solves every new pool question cold and checks its key, steps, rubric, Bloom level, difficulty and clarity; runs assignments' references and starters through their checks; rejects or repairs.",
        instructions: include_str!("../prompts/question-verifier.md"),
    },
    Role {
        id: "quiz-writer",
        name: "Quiz writer",
        summary: "Assembles placements, quizzes and re-checks from unused, verified pool questions, production first.",
        instructions: include_str!("../prompts/quiz-writer.md"),
    },
    Role {
        id: "explainer",
        name: "Explainer writer",
        summary: "Writes the explainers the plan or a repair calls for (first pass, bridge, repair), in the explainer format.",
        instructions: include_str!("../prompts/explainer.md"),
    },
    Role {
        id: "reviewer-correctness",
        name: "Reviewer A",
        summary: "Reviews an explainer as a learner: correctness, consistency and explanation gaps.",
        instructions: include_str!("../prompts/reviewer-correctness.md"),
    },
    Role {
        id: "reviewer-experience",
        name: "Reviewer B",
        summary: "Reviews an explainer as a learner: pacing, flow, visual grounding and friction.",
        instructions: include_str!("../prompts/reviewer-experience.md"),
    },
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
