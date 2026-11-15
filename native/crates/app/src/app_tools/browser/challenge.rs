//! Bot checks (Macklin, October 22, 2026, after the human-browser skill,
//! which waits out Cloudflare's "Just a moment…" and hands it to the person
//! when it stays): after a tool loads or acts in a page (`wait::after`), a
//! page that looks like a bot check (its title or opening text, or a
//! challenge form or frame) is given [`CLEAR_WAIT`] to clear by itself, as
//! it usually does in a real browser. One that stays is reported with a
//! pointer to `hand_over_tab`, so the user completes it; the check never
//! clicks the challenge itself.

use super::*;

/// How long a check is given to clear by itself (shorter in the checks).
fn clear_wait() -> Duration {
    if std::env::var_os("NOTOLIBRA_AGENT_TOOLS_TEST").is_some() { Duration::from_secs(4) } else { CLEAR_WAIT }
}
pub(super) const CLEAR_WAIT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(500);

/// What a check page says, in its title or its first lines.
const PHRASES: [&str; 14] = [
    "just a moment",
    "security verification",
    "verify you are human",
    "verifying you are human",
    "checking your browser",
    "checking if the site connection is secure",
    "enable javascript and cookies to continue",
    "attention required",
    "are you a robot",
    "please complete the security check",
    "press & hold",
    "ddos protection by",
    "one more step",
    "验证您是真人",
];

/// The page's title, opening text, its length, and whether a challenge
/// form or frame is in it.
const SCRIPT: &str = r#"(() => {
  const text = (document.body && document.body.innerText) || '';
  const frames = [...document.querySelectorAll('iframe')].map((f) => f.src || '');
  return {
    title: document.title || '',
    text: text.slice(0, 600),
    length: text.length,
    challenge: !!document.querySelector('#challenge-form, #challenge-stage, #cf-challenge-running, .cf-browser-verification, #px-captcha') || frames.some((s) => /challenges\.cloudflare\.com|\/cdn-cgi\/challenge-platform/.test(s)),
    captcha: frames.some((s) => /hcaptcha\.com|google\.com\/recaptcha|recaptcha\.net/.test(s)),
  };
})()"#;

#[derive(Debug, Default, Deserialize)]
struct Seen {
    title: String,
    text: String,
    length: usize,
    challenge: bool,
    captcha: bool,
}

/// The page is a bot check: its title says so, a challenge form or frame
/// is there, or a short page's text says so (a CAPTCHA frame alone is
/// often just a sign-in form's).
fn is_check(seen: &Seen) -> bool {
    let says = |text: &str| {
        let text = text.to_lowercase();
        PHRASES.iter().any(|p| text.contains(p))
    };
    seen.challenge
        || says(&seen.title)
        || (seen.length < 1500 && (says(&seen.text) || (seen.captcha && seen.text.to_lowercase().contains("captcha"))))
}

async fn look(tab: &WebTab, cx: &mut AsyncApp) -> Option<Seen> {
    let task = cx.update(|cx| evaluate_json(&tab.pane, SCRIPT.to_owned(), cx));
    serde_json::from_value(task.await.ok()?).ok()
}

/// A note for the tool's answer when the page is a bot check: it cleared
/// (after how long), or it stays and the user should complete it; empty
/// when the page isn't one.
pub(super) async fn note(tab: &WebTab, cx: &mut AsyncApp) -> String {
    let Some(seen) = look(tab, cx).await.filter(is_check) else { return String::new() };
    let title = if seen.title.trim().is_empty() { "a bot check".to_owned() } else { format!("“{}”", seen.title.trim()) };
    let started = Instant::now();
    let limit = clear_wait();
    while started.elapsed() < limit {
        cx.background_executor().timer(POLL).await;
        match look(tab, cx).await {
            Some(now) if !is_check(&now) => {
                return format!(
                    "\nThe site showed a bot check ({title}); it cleared by itself after {:.0} s.",
                    started.elapsed().as_secs_f32().max(1.)
                );
            }
            _ => {}
        }
    }
    format!(
        "\nThe site shows a bot check ({title}) that didn't clear in {} s. Don't try to solve it: call hand_over_tab with this tab and task “Complete the site's check”, then read the page again once the user is done.",
        limit.as_secs()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn knows_a_check_page() {
        let page = |title: &str, text: &str, length: usize| Seen { title: title.into(), text: text.into(), length, ..Default::default() };
        assert!(is_check(&page("Just a moment...", "", 0)));
        assert!(is_check(&page("example.com", "Verifying you are human. This may take a few seconds.", 80)));
        assert!(is_check(&Seen { challenge: true, ..page("Example", "", 0) }));
        // A long article that mentions the words is not a check, nor is a sign-in form with a CAPTCHA.
        assert!(!is_check(&page("How Cloudflare checks", "Just a moment, says the page…", 9000)));
        assert!(!is_check(&Seen { captcha: true, ..page("Sign in", "Email Password Sign in", 40) }));
        assert!(is_check(&Seen { captcha: true, ..page("Blocked", "Please solve this CAPTCHA to continue", 50) }));
    }
}
