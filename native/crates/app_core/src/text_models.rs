//! Which model generated text runs on (Settings → Text generation): chat
//! titles and the like, and note suggestions. The Chat applet keeps the
//! choices and knows which providers are available, so it answers through
//! [`set_resolver`]; the note page's suggestions ask [`model`], and get an
//! [`Asker`] rather than the chat crates' `TextModel`, so `app_core` and the
//! editor don't depend on the chat runtime.

use gpui_kit::*;
use std::sync::Arc;

/// What a text generation choice is for (Settings → Text generation, after
/// T3 Code `125b61954`'s `textGenerationModelSelection` and its per-feature
/// override): titles and other generated text, or note suggestions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextFeature {
    /// Chat titles, Learn's lesson titles and other generated text.
    Text,
    /// Note suggestions: the text generation model unless they have their own.
    Suggestions,
}

impl TextFeature {
    pub fn key(self) -> &'static str {
        match self {
            TextFeature::Text => "text",
            TextFeature::Suggestions => "suggestions",
        }
    }

    /// The file it is kept in, beside the new-chat model's.
    pub fn file(self) -> &'static str {
        match self {
            TextFeature::Text => "chat-text-generation-model.json",
            TextFeature::Suggestions => "chat-note-suggestions-model.json",
        }
    }
}

/// A model to ask for JSON (`chat_runtime::titles::ask_json` on the
/// chosen `TextModel`, from the Chat applet): its provider and model for
/// the log, and the call, which blocks for seconds (run it off the UI
/// thread).
#[derive(Clone)]
pub struct Asker {
    pub provider: String,
    pub model: String,
    ask: Arc<dyn Fn(&str, &str, u64) -> Result<serde_json::Value, String> + Send + Sync>,
}

impl Asker {
    pub fn new(
        provider: impl Into<String>,
        model: impl Into<String>,
        ask: impl Fn(&str, &str, u64) -> Result<serde_json::Value, String> + Send + Sync + 'static,
    ) -> Asker {
        Asker { provider: provider.into(), model: model.into(), ask: Arc::new(ask) }
    }

    /// Asks `prompt` for an answer in `schema` (a JSON object), within `timeout_ms`.
    pub fn ask_json(&self, prompt: &str, schema: &str, timeout_ms: u64) -> Result<serde_json::Value, String> {
        (self.ask)(prompt, schema, timeout_ms)
    }
}

#[derive(Default)]
struct Resolver(Option<fn(TextFeature, &App) -> Asker>);

impl Global for Resolver {}

/// The Chat applet's answer (its `init`).
pub fn set_resolver(resolve: fn(TextFeature, &App) -> Asker, cx: &mut App) {
    cx.set_global(Resolver(Some(resolve)));
}

/// The model `feature` runs on now; with no chat applet to answer (unit
/// tests), one that says so.
pub fn model(feature: TextFeature, cx: &App) -> Asker {
    match cx.try_global::<Resolver>().and_then(|r| r.0) {
        Some(resolve) => resolve(feature, cx),
        None => Asker::new("none", "none", |_, _, _| Err("No text generation model: the Chat applet isn't running.".to_owned())),
    }
}
