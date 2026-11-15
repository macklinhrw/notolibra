//! Frames for the page tools: a page's child frames (iframes, same-origin
//! or not) are read like its main frame, each in its own isolated app world
//! (`Page::evaluate_in_frame`). A ref names its frame: `14` is the main
//! frame's element 14, `f7:14` element 14 of frame 7 (the engine's frame
//! id, which lasts as long as the frame).

use super::*;
use crate::browser_engine::FrameInfo;

/// How long a child frame has to answer: a frame that never does (a
/// crashed one, an ad's stuck renderer) holds a tool up no longer.
pub(super) const FRAME_TIMEOUT: Duration = Duration::from_secs(3);
/// At most this many child frames are read.
const MAX_FRAMES: usize = 40;

/// An element's ref: its frame (`None`: the main frame) and its number there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ref {
    pub frame: Option<String>,
    pub n: i64,
}

impl std::fmt::Display for Ref {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.frame {
            Some(frame) => write!(f, "f{frame}:{}", self.n),
            None => write!(f, "{}", self.n),
        }
    }
}

/// A ref as an agent writes it: `14`, `"14"`, `"[14]"` or `"f7:14"`.
pub(super) fn parse_ref(value: &Value) -> Result<Ref, String> {
    let bad = || format!("`ref` is an element's ref from page_elements, like 14 or \"f7:14\" (not {value}).");
    if let Some(n) = value.as_i64() {
        return if n >= 1 { Ok(Ref { frame: None, n }) } else { Err(bad()) };
    }
    let text = value.as_str().ok_or_else(bad)?.trim().trim_start_matches('[').trim_end_matches(']').trim();
    let (frame, number) = match text.strip_prefix('f').or_else(|| text.strip_prefix('F')) {
        Some(rest) => {
            let (frame, number) = rest.split_once(':').ok_or_else(bad)?;
            if frame.is_empty() || !frame.chars().all(|c| c.is_ascii_digit()) {
                return Err(bad());
            }
            (Some(frame.to_owned()), number)
        }
        None => (None, text),
    };
    match number.trim().parse::<i64>() {
        Ok(n) if n >= 1 => Ok(Ref { frame, n }),
        _ => Err(bad()),
    }
}

/// The call's `ref`, if it has one.
pub(super) fn ref_of(call: &Call) -> Result<Option<Ref>, String> {
    match call.args.get("ref") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => parse_ref(value).map(Some),
    }
}

/// The schema of a `ref` argument.
pub(super) fn ref_schema(what: &str) -> Value {
    string(&format!("{what}: its ref from page_elements, like 14, or \"f7:14\" for one inside a frame."))
}

/// The page's child frames, at most `MAX_FRAMES`, in the engine's order.
pub(super) fn child_frames(pane: &Entity<BrowserPane>, cx: &App) -> Vec<FrameInfo> {
    let Some(page) = pane.read(cx).page() else { return Vec::new() };
    page.frames().into_iter().filter(|frame| !frame.main && frame.id != "0").take(MAX_FRAMES).collect()
}

/// One frame's answer to a script run everywhere: the frame (`None`: the
/// main frame) and its JSON, or why there is none.
pub(super) struct FrameAnswer {
    pub frame: Option<FrameInfo>,
    pub answer: Result<Value, String>,
}

impl FrameAnswer {
    pub fn id(&self) -> Option<String> {
        self.frame.as_ref().map(|f| f.id.clone())
    }
}

/// Runs `script` in the main frame and in every child frame, at once; the
/// answers, main frame first. A child frame that doesn't answer in
/// `FRAME_TIMEOUT` answers with an error.
pub(super) fn evaluate_everywhere(pane: &Entity<BrowserPane>, script: String, cx: &App) -> Task<Vec<FrameAnswer>> {
    let mut asked = vec![(None, evaluate_json_in(pane, None, script.clone(), cx))];
    for frame in child_frames(pane, cx) {
        let task = evaluate_json_in(pane, Some(&frame.id), script.clone(), cx);
        asked.push((Some(frame), task));
    }
    cx.background_spawn(async move {
        let (frames, tasks): (Vec<_>, Vec<_>) = asked.into_iter().unzip();
        let answers = futures::future::join_all(tasks).await;
        for (frame, answer) in frames.iter().zip(&answers) {
            if let (Some(frame), Err(error)) = (frame, answer) {
                log::info!("app tools: frame {} ({}) didn't answer: {error}", frame.id, frame.url);
            }
        }
        frames.into_iter().zip(answers).map(|(frame, answer)| FrameAnswer { frame, answer }).collect()
    })
}

/// Where a frame is, said short: its host and path.
pub(super) fn frame_label(frame: &FrameInfo) -> String {
    let url = frame.url.split('#').next().unwrap_or(&frame.url);
    let bare = url.split("://").nth(1).unwrap_or(url).trim_end_matches('/');
    if bare.is_empty() || url.starts_with("about:") {
        return "a frame".into();
    }
    let short: String =
        if bare.chars().count() > 60 { format!("{}…", bare.chars().take(59).collect::<String>()) } else { bare.to_owned() };
    format!("a frame showing {short}")
}

/// A cross-origin frame's box in the main frame: the `<iframe>` showing
/// `ARGS.url` (only one may), and the point `ARGS.x`, `ARGS.y` of the frame
/// in the main frame's coordinates, and whether a press there reaches it.
pub(super) const FRAME_BOX: &str = r#"
const boxes = all('iframe, frame').filter((f) => { try { return new URL(f.getAttribute('src') || 'about:blank', location.href).href === ARGS.url; } catch (e) { return false; } });
if (boxes.length !== 1) return { found: false };
const box = boxes[0], b = box.getBoundingClientRect(), s = getComputedStyle(box);
const x = b.left + box.clientLeft + parseFloat(s.paddingLeft) + ARGS.x, y = b.top + box.clientTop + parseFloat(s.paddingTop) + ARGS.y;
const root = box.getRootNode();
const hit = (root.elementFromPoint ? root : document).elementFromPoint(x, y);
return { found: true, x, y, reachable: hit === box };
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn refs_name_their_frame() {
        assert_eq!(parse_ref(&json!(14)), Ok(Ref { frame: None, n: 14 }));
        assert_eq!(parse_ref(&json!("[14]")), Ok(Ref { frame: None, n: 14 }));
        assert_eq!(parse_ref(&json!("f7:3")), Ok(Ref { frame: Some("7".into()), n: 3 }));
        assert_eq!(Ref { frame: Some("7".into()), n: 3 }.to_string(), "f7:3");
        assert!(parse_ref(&json!("f:3")).is_err() && parse_ref(&json!(0)).is_err() && parse_ref(&json!("button")).is_err());
        assert_eq!(
            frame_label(&FrameInfo { id: "4".into(), url: "https://ads.example.com/frame?x=1".into(), main: false }),
            "a frame showing ads.example.com/frame?x=1"
        );
    }
}
