//! The installed `claude` and `codex` writing one title each, through
//! `chat_runtime::titles` exactly as the app runs them (one small-model
//! call each, no tools, no saved session), with the time each took.
//!
//! Never run by default: it uses the CLIs' own logins and calls a model.
//! `NOTOLIBRA_LIVE_TITLES=1 cargo test -p chat_runtime --test live_titles -- --ignored --nocapture`.

use chat_model::*;
use std::time::Instant;

#[test]
#[ignore]
fn installed_clis_write_a_title() {
    if std::env::var_os("NOTOLIBRA_LIVE_TITLES").is_none() {
        println!("skipped: set NOTOLIBRA_LIVE_TITLES=1 to call the installed claude and codex once each");
        return;
    }
    let message = "How do I keep a sourdough starter alive while I'm away for two weeks?";
    for provider in [ProviderId::Claude, ProviderId::Codex] {
        let launch = match provider {
            ProviderId::Claude => chat_runtime::process::resolve_claude(),
            ProviderId::Codex => chat_runtime::process::resolve_codex(),
        }
        .expect("the CLI is installed");
        let request = TitleRequest { provider, model: None, effort: None, prompt: instructions::title_prompt(message, 0, None), images: Vec::new(), timeout_ms: FIRST_TITLE_TIMEOUT_MS };
        let started = Instant::now();
        let result = chat_runtime::titles::generate(&launch, &request);
        let ms = started.elapsed().as_millis();
        println!("{}: {ms} ms → {result:?} → {:?}", provider.name(), result.as_deref().ok().and_then(instructions::sanitize_title));
        let title = instructions::sanitize_title(&result.expect("a title")).expect("a usable title");
        assert!(title.split_whitespace().count() <= 10, "{title}");
    }
}
