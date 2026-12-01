//! The model that writes generated text: chat and lesson titles, and note
//! suggestions unless they have their own (Settings → Text generation;
//! after T3 Code's `textGenerationModelSelection` and
//! `resolveAppModelSelectionState`, read at 125b61954; behaviour only).
//!
//! A choice is a provider, a model and an optional effort. Nothing chosen
//! means the cheap model of the provider new chats start on. A chosen
//! provider that isn't installed or signed in falls back to an available
//! provider's cheap model, never a chat flagship.

use crate::models::Trait;
use crate::types::*;
use serde::{Deserialize, Serialize};

/// Claude's small, fast model (an alias the CLI resolves to the current Haiku)
/// and its effort: Haiku 5.5 thinks even for a one-shot answer, and at its
/// default a note suggestion took 6–9 s; low effort, with the one-shot
/// instruction (`chat_runtime::titles::ONE_SHOT`), takes 2–5 s for picks as
/// good (archive/electron/scripts/research/tag-suggest, "Speed").
pub const CLAUDE_TEXT_MODEL: &str = "haiku";
pub const CLAUDE_TEXT_EFFORT: &str = "low";
/// Codex's small model for text generation (T3 Code's default) and its effort.
pub const CODEX_TEXT_MODEL: &str = "gpt-6-luna";
pub const CODEX_TEXT_EFFORT: &str = "low";
/// OpenCode's: the same small model through OpenRouter (`provider/model`),
/// which OpenCode's text generation in T3 Code also leaves to the user.
pub const OPENCODE_TEXT_MODEL: &str = "openrouter/openai/gpt-6-luna";
pub const OPENCODE_TEXT_EFFORT: &str = "low";
/// Antigravity's small model (T3 Code's Antigravity default family) at its
/// lowest thinking level.
pub const ANTIGRAVITY_TEXT_MODEL: &str = "gemini-3.8-flash";
pub const ANTIGRAVITY_TEXT_EFFORT: &str = "low";

/// A provider, model and effort for a one-shot run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextModel {
    pub provider: ProviderId,
    pub model: String,
    /// `None`: the model's own default (no flag is passed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl TextModel {
    /// `provider`'s cheap default (`DEFAULT_TEXT_GENERATION_MODEL_BY_PROVIDER`).
    pub fn default_for(provider: ProviderId) -> TextModel {
        match provider {
            ProviderId::Claude => TextModel { provider, model: CLAUDE_TEXT_MODEL.into(), effort: Some(CLAUDE_TEXT_EFFORT.into()) },
            ProviderId::Codex => TextModel { provider, model: CODEX_TEXT_MODEL.into(), effort: Some(CODEX_TEXT_EFFORT.into()) },
            ProviderId::OpenCode => TextModel { provider, model: OPENCODE_TEXT_MODEL.into(), effort: Some(OPENCODE_TEXT_EFFORT.into()) },
            ProviderId::Antigravity => {
                TextModel { provider, model: ANTIGRAVITY_TEXT_MODEL.into(), effort: Some(ANTIGRAVITY_TEXT_EFFORT.into()) }
            }
        }
    }

    /// `model` on `provider` as just chosen: its own default effort, except
    /// the provider's cheap default keeps that default's effort.
    pub fn chosen(provider: ProviderId, model: &str) -> TextModel {
        let default = TextModel::default_for(provider);
        if default.model == model { default } else { TextModel { provider, model: model.to_owned(), effort: None } }
    }

    /// As chat settings, for the traits (`models::traits`).
    pub fn settings(&self) -> ChatSettings {
        ChatSettings { provider: Some(self.provider), model: Some(self.model.clone()), effort: self.effort.clone(), ..Default::default() }
    }
}

/// Whether a provider in `state` can run a one-shot request. Still being
/// checked counts as yes, so a choice isn't dropped while the app starts.
pub fn usable(state: ProviderState) -> bool {
    matches!(state, ProviderState::Ready | ProviderState::Checking)
}

/// The model to run: `chosen` (else `preferred`'s cheap default) when its
/// provider is usable, else the first usable provider's cheap default; with
/// none usable, the choice as it is (its run fails and says why).
pub fn resolve(chosen: Option<&TextModel>, preferred: ProviderId, state: impl Fn(ProviderId) -> ProviderState) -> TextModel {
    let choice = chosen.cloned().unwrap_or_else(|| TextModel::default_for(preferred));
    if usable(state(choice.provider)) {
        return choice;
    }
    let others = [preferred, ProviderId::Claude, ProviderId::Codex, ProviderId::OpenCode, ProviderId::Antigravity];
    match others.into_iter().find(|p| *p != choice.provider && state(*p) == ProviderState::Ready) {
        Some(provider) => TextModel::default_for(provider),
        None => choice,
    }
}

/// The catalog row for `id`: the same id, or for Claude the model an alias
/// (`haiku`) names (`claude-haiku-4-5`).
pub fn find<'a>(provider: ProviderId, id: &str, models: &'a [ModelOption]) -> Option<&'a ModelOption> {
    models.iter().find(|m| m.id == id).or_else(|| {
        (provider == ProviderId::Claude && !id.contains('-'))
            .then(|| models.iter().find(|m| m.id.starts_with(&format!("claude-{id}-"))))
            .flatten()
    })
}

/// The traits a one-shot run takes: effort only (thinking, the context
/// window and fast mode are a chat's). A model missing from the catalog
/// shows its chosen effort alone.
pub fn traits(choice: &TextModel, models: &[ModelOption]) -> Vec<Trait> {
    let settings = choice.settings();
    match find(choice.provider, &choice.model, models) {
        Some(model) => crate::models::traits(choice.provider, &settings, Some(model))
            .into_iter()
            .filter(|t| t.kind == crate::models::TraitKind::Effort)
            .collect(),
        None => choice
            .effort
            .iter()
            .map(|effort| Trait {
                kind: crate::models::TraitKind::Effort,
                label: if choice.provider == ProviderId::Claude { "Effort" } else { "Reasoning" },
                value: effort.clone(),
                options: vec![crate::models::TraitOption {
                    id: effort.clone(),
                    label: crate::models::effort_label(effort),
                    description: None,
                }],
                default: None,
            })
            .collect(),
    }
}

/// The label for `choice`: the catalog's name, else the id.
pub fn label(choice: &TextModel, models: &[ModelOption]) -> String {
    find(choice.provider, &choice.model, models).map(|m| m.label.clone()).unwrap_or_else(|| choice.model.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn states(claude: ProviderState, codex: ProviderState) -> impl Fn(ProviderId) -> ProviderState {
        move |p| if p == ProviderId::Claude { claude } else { codex }
    }

    #[test]
    fn nothing_chosen_is_the_preferred_providers_cheap_model() {
        let ready = states(ProviderState::Ready, ProviderState::Ready);
        assert_eq!(
            resolve(None, ProviderId::Claude, &ready),
            TextModel { provider: ProviderId::Claude, model: "haiku".into(), effort: Some("low".into()) }
        );
        assert_eq!(
            resolve(None, ProviderId::Codex, &ready),
            TextModel { provider: ProviderId::Codex, model: "gpt-6-luna".into(), effort: Some("low".into()) }
        );
    }

    #[test]
    fn an_unavailable_provider_falls_back_to_a_cheap_default() {
        let chosen = TextModel { provider: ProviderId::Claude, model: "claude-opus-5-5".into(), effort: Some("max".into()) };
        let codex_only = states(ProviderState::Missing, ProviderState::Ready);
        assert_eq!(resolve(Some(&chosen), ProviderId::Claude, &codex_only), TextModel::default_for(ProviderId::Codex));
        let signed_out = states(ProviderState::Unauthenticated, ProviderState::Ready);
        assert_eq!(resolve(Some(&chosen), ProviderId::Claude, &signed_out), TextModel::default_for(ProviderId::Codex));
        // Still checking keeps the choice; with nothing usable it stays too.
        assert_eq!(resolve(Some(&chosen), ProviderId::Claude, states(ProviderState::Checking, ProviderState::Ready)), chosen);
        assert_eq!(resolve(Some(&chosen), ProviderId::Claude, states(ProviderState::Missing, ProviderState::Missing)), chosen);
    }

    #[test]
    fn aliases_find_their_catalog_row_and_only_effort_is_a_trait() {
        let models = vec![
            ModelOption { id: "claude-haiku-4-5".into(), label: "Haiku 4.5".into(), thinking: true, ..Default::default() },
            ModelOption {
                id: "claude-sonnet-5-5".into(),
                label: "Sonnet 5.5".into(),
                efforts: vec!["low".into(), "high".into()],
                default_effort: Some("high".into()),
                fast_mode: true,
                ..Default::default()
            },
        ];
        let haiku = TextModel::default_for(ProviderId::Claude);
        assert_eq!(label(&haiku, &models), "Haiku 4.5");
        assert!(traits(&haiku, &models).is_empty());
        let sonnet = TextModel { provider: ProviderId::Claude, model: "claude-sonnet-5-5".into(), effort: Some("low".into()) };
        let t = traits(&sonnet, &models);
        assert_eq!((t.len(), t[0].value.as_str()), (1, "low"));
        let luna = TextModel::default_for(ProviderId::Codex);
        assert_eq!((label(&luna, &[]), traits(&luna, &[])[0].value_label()), ("gpt-6-luna".into(), "Low".into()));
        assert_eq!(TextModel::chosen(ProviderId::Codex, "gpt-6-luna"), luna);
        assert_eq!(TextModel::chosen(ProviderId::Codex, "fake-large").effort, None);
    }
}
