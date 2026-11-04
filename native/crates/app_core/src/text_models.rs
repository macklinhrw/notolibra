//! Which model generated text runs on (Settings → Text generation): chat
//! titles and the like, and note suggestions. The Chat applet keeps the
//! choices and knows which providers are available, so it answers through
//! [`set_resolver`]; the note page's suggestions ask [`model`].

use chat_model::text_generation::TextModel;
use gpui_kit::*;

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

#[derive(Default)]
struct Resolver(Option<fn(TextFeature, &App) -> TextModel>);

impl Global for Resolver {}

/// The Chat applet's answer (its `init`).
pub fn set_resolver(resolve: fn(TextFeature, &App) -> TextModel, cx: &mut App) {
    cx.set_global(Resolver(Some(resolve)));
}

/// The model `feature` runs on now; the default when no chat applet answers.
pub fn model(feature: TextFeature, cx: &App) -> TextModel {
    match cx.try_global::<Resolver>().and_then(|r| r.0) {
        Some(resolve) => resolve(feature, cx),
        None => TextModel::default_for(chat_model::ProviderId::Claude),
    }
}
