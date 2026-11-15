//! Who wrote a user-role message (T3 Code `5569a42bf`: prompt history skips
//! automation and agent messages). The app's own sends carry it in their
//! client id, which is also the message's id: `wake:` for a chat it started
//! reporting back (`engine::delegation`), `schedule:` for a scheduled run
//! (`chat_runtime::service::schedules`), `limit-resume:` and `resume:` for
//! picking a reply up again, `learn:` and `learn-event:` for Learn's
//! messages, `delegate:` and `prompt:` for an agent's prompt to a chat it
//! started. Anything else is the user's. Read from the id, it holds for
//! chats stored before it existed too.

use crate::types::{ChatMessage, Role};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageOrigin {
    /// Typed (or pasted, or recalled) by the user.
    User,
    /// A chat this one started, reporting that it ended.
    Wake,
    /// A scheduled run's prompt.
    Schedule,
    /// "Continue where you left off." after a limit or a quit.
    Resume,
    /// An applet's message (Learn's events and first messages).
    App,
    /// Another chat's agent, starting or prompting this chat.
    Agent,
}

/// The origin a client id (a message's id) names.
pub fn origin_of(id: &str) -> MessageOrigin {
    const PREFIXES: [(&str, MessageOrigin); 8] = [
        ("wake:", MessageOrigin::Wake),
        ("schedule:", MessageOrigin::Schedule),
        ("limit-resume:", MessageOrigin::Resume),
        ("resume:", MessageOrigin::Resume),
        ("learn-event:", MessageOrigin::App),
        ("learn:", MessageOrigin::App),
        ("delegate:", MessageOrigin::Agent),
        ("prompt:", MessageOrigin::Agent),
    ];
    PREFIXES.iter().find(|(prefix, _)| id.starts_with(prefix)).map_or(MessageOrigin::User, |(_, origin)| *origin)
}

impl ChatMessage {
    /// Who wrote it: the user, or the app on someone's behalf. A reply is
    /// the agent's; a user-role message by its id (and, for those stored
    /// before the ids said so, Learn's event markup or the resume text).
    pub fn origin(&self) -> MessageOrigin {
        if self.role != Role::User {
            return MessageOrigin::Agent;
        }
        match origin_of(&self.id) {
            MessageOrigin::User if self.text.trim_start().starts_with("<learn_event") => MessageOrigin::App,
            MessageOrigin::User if self.text == crate::limits::RESUME_TEXT => MessageOrigin::Resume,
            origin => origin,
        }
    }

    /// Typed by the user (what ↑ recalls).
    pub fn typed_by_user(&self) -> bool {
        self.origin() == MessageOrigin::User
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: &str, text: &str) -> ChatMessage {
        ChatMessage {
            id: id.into(),
            role: Role::User,
            text: text.into(),
            created_at: 1,
            turn_id: None,
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        }
    }

    #[test]
    fn reads_the_origin_from_the_id() {
        assert_eq!(user("6f1c0c1e-uuid", "Hello").origin(), MessageOrigin::User);
        assert_eq!(user("wake:child:turn", "The chat “X” ended [completed]").origin(), MessageOrigin::Wake);
        assert_eq!(user("schedule:s1:1700", "Morning digest").origin(), MessageOrigin::Schedule);
        assert_eq!(user("limit-resume:t:0", crate::limits::RESUME_TEXT).origin(), MessageOrigin::Resume);
        assert_eq!(user("resume:c:1", "Continue").origin(), MessageOrigin::Resume);
        assert_eq!(user("learn-event:t:1", "x").origin(), MessageOrigin::App);
        assert_eq!(user("delegate:c", "Do this").origin(), MessageOrigin::Agent);
        assert_eq!(user("prompt:a:1", "Do that").origin(), MessageOrigin::Agent);
    }

    #[test]
    fn older_messages_by_their_text() {
        assert_eq!(user("uuid", crate::limits::RESUME_TEXT).origin(), MessageOrigin::Resume);
        assert_eq!(user("uuid", "<learn_event type=\"quiz\">x</learn_event>").origin(), MessageOrigin::App);
        assert!(user("uuid", "Continue where you left off, please").typed_by_user());
    }
}
