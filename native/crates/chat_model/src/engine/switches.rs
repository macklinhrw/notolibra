//! A model or effort change in a chat with messages leaves a divider in its
//! timeline (T3 Code `c65f8d552`, `V2LifecycleRow.tsx`: "Opus · High →
//! Sonnet · Medium"). It is a notice step, `switch:<time>`, whose detail
//! holds what changed ([`Switch`]); changes in a row with nothing between
//! them update one divider, from the first setting to the last.

use super::*;

/// What a divider says changed: the model and effort before and after
/// (`None`: the provider's default).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub from_model: Option<String>,
    pub from_effort: Option<String>,
    pub to_model: Option<String>,
    pub to_effort: Option<String>,
}

pub const SWITCH_PREFIX: &str = "switch:";

impl Switch {
    /// The divider's detail: four tab-separated fields.
    fn detail(&self) -> String {
        let field = |v: &Option<String>| v.clone().unwrap_or_default();
        [field(&self.from_model), field(&self.from_effort), field(&self.to_model), field(&self.to_effort)].join("\t")
    }

    /// A divider step's switch, if it is one.
    pub fn of(activity: &ChatActivity) -> Option<Switch> {
        if !activity.id.starts_with(SWITCH_PREFIX) {
            return None;
        }
        let detail = activity.detail.as_deref()?;
        let fields: Vec<Option<String>> = detail.split('\t').map(|f| (!f.is_empty()).then(|| f.to_owned())).collect();
        let [from_model, from_effort, to_model, to_effort] = <[Option<String>; 4]>::try_from(fields).ok()?;
        Some(Switch { from_model, from_effort, to_model, to_effort })
    }

    /// Nothing changed in the end (changed and changed back).
    pub fn unchanged(&self) -> bool {
        self.from_model == self.to_model && self.from_effort == self.to_effort
    }
}

impl ChatEngine {
    /// Records `before` → `after` as a divider, if the model or effort
    /// changed in a chat with messages.
    pub(super) fn note_switch(&mut self, thread: &str, before: &ChatSettings, after: &ChatSettings) {
        let Some(state) = self.threads.get(thread) else { return };
        if state.record.messages.is_empty() || (before.model == after.model && before.effort == after.effort) {
            return;
        }
        // The newest item is a divider: it carries on from where it started.
        let newest_message = state.record.messages.iter().map(|m| m.created_at).max().unwrap_or(0);
        let last = state
            .record
            .activities
            .iter()
            .max_by_key(|a| a.created_at)
            .filter(|a| a.created_at >= newest_message)
            .and_then(|a| Switch::of(a).map(|s| (a.id.clone(), s)));
        let (id, from_model, from_effort) = match last {
            Some((id, switch)) => (id, switch.from_model, switch.from_effort),
            None => (format!("{SWITCH_PREFIX}{}", self.now()), before.model.clone(), before.effort.clone()),
        };
        let switch = Switch { from_model, from_effort, to_model: after.model.clone(), to_effort: after.effort.clone() };
        let detail = switch.detail();
        self.upsert_activity(thread, id, None, ActivityKind::Notice, ActivityStatus::Completed, "Model changed".into(), move |a| {
            a.detail = Some(detail)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};

    struct Clock1(Arc<AtomicI64>);

    impl Clock for Clock1 {
        fn now(&self) -> Millis {
            self.0.fetch_add(1, Ordering::SeqCst)
        }
    }

    fn engine() -> ChatEngine {
        let mut engine = ChatEngine::new(EngineConfig::new("/vault"), Box::new(Clock1(Arc::new(AtomicI64::new(1_000)))));
        engine.command(Command::Create {
            id: "c".into(),
            settings: SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("fake-model".into())), ..Default::default() },
        });
        engine
    }

    fn switches(engine: &ChatEngine) -> Vec<Switch> {
        engine.thread("c").unwrap().record.activities.iter().filter_map(|a| Switch::of(a)).collect()
    }

    fn configure(engine: &mut ChatEngine, patch: SettingsPatch) {
        engine.command(Command::Configure { thread: "c".into(), patch });
    }

    #[test]
    fn a_new_chat_records_no_divider() {
        let mut e = engine();
        configure(&mut e, SettingsPatch { model: Some(Some("fake-large".into())), ..Default::default() });
        assert!(switches(&e).is_empty());
    }

    #[test]
    fn a_change_after_messages_records_one_divider_and_changes_in_a_row_join() {
        let mut e = engine();
        e.command(Command::Send { thread: "c".into(), client_id: "u1".into(), text: "Hello".into(), context: Vec::new(), workspace: None });
        configure(&mut e, SettingsPatch { model: Some(Some("fake-large".into())), ..Default::default() });
        configure(&mut e, SettingsPatch { effort: Some(Some("high".into())), ..Default::default() });
        let found = switches(&e);
        assert_eq!(
            found,
            [Switch {
                from_model: Some("fake-model".into()),
                from_effort: None,
                to_model: Some("fake-large".into()),
                to_effort: Some("high".into())
            }]
        );
        // Permissions alone aren't a switch.
        configure(&mut e, SettingsPatch { mode: Some(RuntimeMode::FullAccess), ..Default::default() });
        assert_eq!(switches(&e).len(), 1);
        // Changed back: still one divider, which now says nothing changed.
        configure(&mut e, SettingsPatch { model: Some(Some("fake-model".into())), effort: Some(None), ..Default::default() });
        let found = switches(&e);
        assert_eq!(found.len(), 1);
        assert!(found[0].unchanged());
    }
}
