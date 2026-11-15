//! Questions that survive a restart (T3 Code `867112cda`, at 67eebaca2:
//! "agent questions stay answerable after a server restart"; behaviour
//! only). A question an agent asks is stored with its chat. If the agent's
//! request is gone (the app restarted, the session ended) the card comes
//! back, and answering it sends the answers as your next message, each
//! question then its answer, as T3's `message` response does. Approvals
//! aren't kept: T3 cancels those with the lost request too.

use crate::types::*;
use serde::{Deserialize, Serialize};

/// Where a chat's questions are stored (`ThreadMeta::extra`).
const KEY: &str = "pendingQuestions";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredQuestion {
    pub request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    pub questions: Vec<ChatQuestion>,
    pub created_at: Millis,
}

impl StoredQuestion {
    /// A question card worth keeping: not a secret (its answer would go into the chat as text).
    pub fn of(approval: &ChatApproval) -> Option<StoredQuestion> {
        let questions = approval.questions.clone().filter(|q| !q.is_empty())?;
        if approval.kind != ApprovalKind::Question || questions.iter().any(|q| q.secret == Some(true) || q.question.trim().is_empty()) {
            return None;
        }
        Some(StoredQuestion {
            request_id: approval.request_id.clone(),
            turn_id: approval.turn_id.clone(),
            questions,
            created_at: approval.created_at,
        })
    }

    /// The card it comes back as.
    pub fn approval(&self) -> ChatApproval {
        ChatApproval {
            request_id: self.request_id.clone(),
            turn_id: self.turn_id.clone(),
            item: None,
            kind: ApprovalKind::Question,
            command: None,
            cwd: None,
            reason: None,
            files: None,
            created_at: self.created_at,
            questions: Some(self.questions.clone()),
            app: None,
            message: None,
            permissions: None,
            choices: None,
        }
    }
}

impl ThreadMeta {
    pub fn pending_questions(&self) -> Vec<StoredQuestion> {
        self.extra.get(KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    pub fn set_pending_questions(&mut self, questions: Vec<StoredQuestion>) {
        match serde_json::to_value(&questions).ok().filter(|_| !questions.is_empty()) {
            Some(value) => {
                self.extra.insert(KEY.into(), value);
            }
            None => {
                self.extra.remove(KEY);
            }
        }
    }
}

/// The message that answers `questions`: each answered one, then its answer
/// (several choices joined by commas); `None` when none is answered.
pub fn answer_text(questions: &[ChatQuestion], answers: &QuestionAnswers) -> Option<String> {
    let replies: Vec<String> = questions
        .iter()
        .filter_map(|q| {
            let answer = answers.get(&q.id)?.iter().map(|a| a.trim()).filter(|a| !a.is_empty()).collect::<Vec<_>>().join(", ");
            (!answer.is_empty()).then(|| format!("{}\n{answer}", q.question.trim()))
        })
        .collect();
    (!replies.is_empty()).then(|| replies.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_read_as_t3s_message() {
        let q = |id: &str, text: &str| ChatQuestion {
            id: id.into(),
            header: String::new(),
            question: text.into(),
            options: Vec::new(),
            multi_select: false,
            other: true,
            secret: None,
        };
        let questions = vec![q("a", "Which tone?"), q("b", "How long?"), q("c", "Anything else?")];
        let answers = QuestionAnswers::from([
            ("a".into(), vec!["Formal".into(), "Warm".into()]),
            ("b".into(), vec!["Short".into()]),
            ("c".into(), vec![" ".into()]),
        ]);
        assert_eq!(answer_text(&questions, &answers).as_deref(), Some("Which tone?\nFormal, Warm\n\nHow long?\nShort"));
        assert_eq!(answer_text(&questions, &QuestionAnswers::new()), None);
    }
}
