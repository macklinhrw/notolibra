//! The figure engine's host in the app (docs/learn-explainer-native.md, the
//! frame contract): a QuickJS runtime per open explainer, running `core.js`
//! (the browser's engine, unchanged), then the lesson's `components.js`, the
//! page's script and each figure's script, and mounting every figure.
//!
//! The host measures text with the app's text system, in the fonts the
//! figures are drawn in (`paint`), so boxes sized from `f.measure` (graph
//! nodes, chips, callouts) fit the text drawn in them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::*;
use learn::explainer::doc::Doc;
use rquickjs::context::EvalOptions;
use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, Function, Runtime};
use serde::Deserialize;
use serde_json::Value;

/// The figure engine, as the browser runtime has it.
const CORE: &str = include_str!("../../../../../learn/explainer/core.js");

/// The host the engine is made with: `measure`, `now` and `checked` call
/// into Rust (`checked` reads the page's checklists as ticked now), `label`
/// reads the page's labels. `__event`, `__tick` and `__timing` drive a figure
/// by its place.
const HOST: &str = r#"
(function (global) {
  const labels = JSON.parse(global.__labelsJson || '{}');
  const engine = ExplainerCore.create({
    measure(spans, s) { const m = __measure(JSON.stringify([spans, s])); return { width: m[0], height: m[1] }; },
    now: () => __now(),
    label: id => Object.prototype.hasOwnProperty.call(labels, id) ? labels[id] : null,
    checked: id => { const ticks = __checked(String(id)); return ticks == null ? null : JSON.parse(ticks); },
  });
  global.__engine = engine;
  global.__defined = {};
  global.figure = function (options, setup) {
    if (global.__figure == null) throw new Error('figure() must be called from a figure\'s script');
    global.__defined[global.__figure] = engine.define(options, setup);
  };
  global.__mount = function (place) {
    const index = global.__defined[place];
    if (index == null) return null;
    return JSON.stringify(engine.mount(index));
  };
  const frameOf = fr => fr == null ? null : JSON.stringify(fr);
  global.__event = function (place, json) {
    const index = global.__defined[place];
    return index == null ? null : frameOf(engine.event(index, JSON.parse(json)));
  };
  global.__tick = function (place) {
    const index = global.__defined[place];
    return index == null ? null : frameOf(engine.tick(index));
  };
  global.__timing = function (place) {
    const index = global.__defined[place];
    if (index == null) return '[false,false,null]';
    return JSON.stringify([engine.pending(index), engine.animating(index), engine.due(index)]);
  };
})(globalThis);
"#;

/// A figure's frame (the frame contract's `Frame`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Frame {
    pub width: f32,
    pub height: f32,
    pub controls_above: bool,
    pub drawing: bool,
    pub shapes: Vec<Value>,
    pub controls: Vec<Control>,
    pub before: Vec<Part>,
    pub after: Vec<Part>,
    pub readout: Option<String>,
    pub problems: Vec<String>,
    pub error: Option<String>,
}

/// A control as last shown; its id names it in events.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "k", rename_all = "lowercase")]
pub enum Control {
    Button {
        id: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        on: bool,
    },
    Slider {
        id: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        min: Value,
        #[serde(default)]
        max: Value,
        #[serde(default)]
        step: Value,
        #[serde(default)]
        value: f64,
    },
    Choice {
        id: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        options: Vec<(Value, String)>,
        #[serde(default)]
        value: Value,
    },
    Toggle {
        id: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        value: bool,
    },
    Input {
        id: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        value: String,
        #[serde(default)]
        placeholder: String,
    },
    Stepper {
        id: String,
        #[serde(default)]
        value: f64,
        #[serde(default)]
        count: f64,
        #[serde(default)]
        word: String,
    },
    Play {
        id: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        playing: bool,
        /// Played to the end (its label already says Replay).
        #[serde(default)]
        #[allow(dead_code)]
        done: bool,
    },
    #[serde(other)]
    Unknown,
}

/// A part beside the drawing.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "k", rename_all = "lowercase")]
pub enum Part {
    Code {
        id: String,
        #[serde(default)]
        lines: Vec<String>,
        #[serde(default)]
        language: Option<String>,
        #[serde(default)]
        current: Vec<Value>,
        #[serde(default)]
        marks: HashMap<String, String>,
    },
    Panel {
        id: String,
        #[serde(default)]
        html: Option<String>,
    },
    Legend {
        id: String,
        #[serde(default)]
        items: Vec<(String, String)>,
    },
    #[serde(other)]
    Unknown,
}

/// What a figure's program gave: its first frame, or why there's none.
#[derive(Clone, Debug)]
pub enum Mounted {
    Frame(Frame),
    /// Its script failed before it made a figure (a syntax error, a throw at
    /// the top level), or it never called `figure`.
    Failed(String),
}

impl Mounted {
    pub fn error(&self) -> Option<&str> {
        match self {
            Mounted::Frame(frame) => frame.error.as_deref(),
            Mounted::Failed(error) => Some(error),
        }
    }
}

/// The page's checklists as ticked now, by id (what `f.checked` reads).
pub type Ticks = Rc<RefCell<HashMap<String, Vec<bool>>>>;

/// Whether a figure waits for time (docs/learn-explainer-native.md, the frame contract).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timing {
    /// A timer waits or an animation plays.
    pub pending: bool,
    /// An animation plays: tick every display frame.
    pub animating: bool,
    /// The engine's clock time of the first timer.
    pub due: Option<f64>,
}

/// A page's figures, running.
pub struct FigureEngine {
    _runtime: Runtime,
    context: Context,
    clock: Instant,
}

impl FigureEngine {
    /// The engine's clock (`host.now()`), in milliseconds.
    pub fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64() * 1000.
    }

    fn frame_call(&self, name: &str, place: usize, arg: Option<String>) -> Option<Frame> {
        self.context.with(|ctx| {
            let function: Function = ctx.globals().get(name).ok()?;
            let result = match arg {
                Some(arg) => function.call::<_, Option<String>>((place as f64, arg)),
                None => function.call::<_, Option<String>>((place as f64,)),
            };
            match result.catch(&ctx) {
                Ok(json) => json.and_then(|json| serde_json::from_str::<Frame>(&json).map_err(|e| ::log::warn!("learn: a figure's frame couldn't be read: {e}")).ok()),
                Err(error) => {
                    ::log::warn!("learn: the figure engine's {name}: {}", caught(error));
                    None
                }
            }
        })
    }

    /// An event for the figure at `place` (`Doc::figures`): its new frame, or
    /// `None` when nothing changed.
    pub fn event(&self, place: usize, event: &Value) -> Option<Frame> {
        self.frame_call("__event", place, Some(event.to_string()))
    }

    /// Timers and animation due by now.
    pub fn tick(&self, place: usize) -> Option<Frame> {
        self.frame_call("__tick", place, None)
    }

    pub fn timing(&self, place: usize) -> Timing {
        self.context.with(|ctx| {
            let json = ctx.globals().get::<_, Function>("__timing").ok().and_then(|f| f.call::<_, String>((place as f64,)).ok()).unwrap_or_default();
            let Ok(Value::Array(v)) = serde_json::from_str::<Value>(&json) else { return Timing::default() };
            Timing { pending: v.first().and_then(Value::as_bool).unwrap_or(false), animating: v.get(1).and_then(Value::as_bool).unwrap_or(false), due: v.get(2).and_then(Value::as_f64) }
        })
    }
}

/// The fonts figure text is measured (and drawn) in.
#[derive(Clone)]
pub struct Fonts {
    pub mono: SharedString,
    pub sans: SharedString,
    pub serif: SharedString,
}

/// Fonts for what the figure fonts lack (circled digits, arrows), as a
/// browser on macOS falls back to: drawn at their size, not the system's tiny
/// last resort.
pub const FALLBACKS: [&str; 3] = ["Hiragino Sans", "Apple SD Gothic Neo", "Apple Symbols"];

/// Circled and enclosed digits and letters (①, ⓐ, ❶): the system's mono
/// font has tiny ones; a browser draws them from a fallback font, full size.
pub fn is_enclosed(ch: char) -> bool {
    matches!(ch, '\u{2460}'..='\u{24FF}' | '\u{2776}'..='\u{2793}' | '\u{3251}'..='\u{325F}' | '\u{32B1}'..='\u{32BF}')
}

/// The font enclosed characters are drawn and measured in.
pub fn enclosed_font(weight: FontWeight) -> Font {
    Font { family: FALLBACKS[0].into(), weight, ..Font::default() }
}

/// `text` split into runs of enclosed characters and the rest.
pub fn enclosed_runs(text: &str) -> Vec<(&str, bool)> {
    let mut out: Vec<(&str, bool)> = Vec::new();
    let mut start = 0;
    let mut current = None;
    for (i, ch) in text.char_indices() {
        let enclosed = is_enclosed(ch);
        if current.is_some_and(|c| c != enclosed) {
            out.push((&text[start..i], current.unwrap_or(false)));
            start = i;
        }
        current = Some(enclosed);
    }
    if start < text.len() {
        out.push((&text[start..], current.unwrap_or(false)));
    }
    out
}

impl Fonts {
    /// A figure font, with [`FALLBACKS`].
    pub fn font(&self, name: &str, weight: FontWeight, italic: bool) -> Font {
        Font {
            family: self.family(name),
            weight,
            style: if italic { FontStyle::Italic } else { FontStyle::Normal },
            fallbacks: Some(FontFallbacks::from_fonts(FALLBACKS.iter().map(|f| (*f).to_owned()).collect())),
            ..Font::default()
        }
    }

    pub fn family(&self, name: &str) -> SharedString {
        match name {
            "sans" => self.sans.clone(),
            "serif" => self.serif.clone(),
            _ => self.mono.clone(),
        }
    }
}

/// Text widths as a browser's SVG `getBBox` gives them: each character's
/// advance in the resolved font (shaped with the system's fallbacks when the
/// font lacks it), and the font's ascent plus descent for the height.
struct Measurer {
    text: Arc<TextSystem>,
    fonts: Fonts,
    advances: RefCell<HashMap<(FontId, u32, char), f32>>,
}

/// A CSS font weight (`700`, `"bold"`, `"600"`).
pub fn css_weight(value: Option<&Value>) -> FontWeight {
    match value {
        Some(Value::Number(n)) => FontWeight(n.as_f64().unwrap_or(400.) as f32),
        Some(Value::String(s)) if s == "bold" => FontWeight::BOLD,
        Some(Value::String(s)) if s == "normal" => FontWeight::NORMAL,
        Some(Value::String(s)) => s.parse::<f32>().map(FontWeight).unwrap_or(FontWeight::NORMAL),
        _ => FontWeight::NORMAL,
    }
}

fn number(value: Option<&Value>) -> Option<f32> {
    value.and_then(|v| v.as_f64().map(|n| n as f32).or_else(|| v.as_str().and_then(|s| s.trim().trim_end_matches("px").parse().ok())))
}

impl Measurer {
    fn measure(&self, json: &str) -> Vec<f64> {
        let Ok(Value::Array(args)) = serde_json::from_str::<Value>(json) else { return vec![0., 0.] };
        let (spans, s) = (args.first().cloned().unwrap_or(Value::Null), args.get(1).cloned().unwrap_or(Value::Null));
        let family = s.get("font").and_then(Value::as_str).unwrap_or("mono");
        let base_size = number(s.get("size")).unwrap_or(14.);
        let base_weight = s.get("weight").filter(|v| !v.is_null());
        let base_italic = s.get("style").and_then(Value::as_str) == Some("italic");
        let (mut width, mut height) = (0f32, 0f32);
        let mut any = false;
        for span in spans.as_array().into_iter().flatten() {
            let text = span.get("t").and_then(Value::as_str).unwrap_or("");
            if text.is_empty() {
                continue;
            }
            any = true;
            let size = number(span.get("size")).unwrap_or(base_size);
            let weight = css_weight(span.get("weight").filter(|v| !v.is_null()).or(base_weight));
            let italic = span.get("style").and_then(Value::as_str).map_or(base_italic, |st| st == "italic");
            let font = self.fonts.font(family, weight, italic);
            let id = self.text.resolve_font(&font);
            let mut cache = self.advances.borrow_mut();
            let enclosed = self.text.resolve_font(&enclosed_font(weight));
            for ch in text.chars() {
                let id = if is_enclosed(ch) { enclosed } else { id };
                let key = (id, size.to_bits(), ch);
                let advance = *cache.entry(key).or_insert_with(|| {
                    // The font's own glyph, else the first fallback that has one (as `paint` draws it).
                    let fallbacks = FALLBACKS.iter().map(|f| self.text.resolve_font(&Font { family: (*f).into(), ..font.clone() }));
                    std::iter::once(id).chain(fallbacks).find_map(|f| self.text.advance(f, px(size), ch).ok()).map_or_else(|| f32::from(self.text.layout_width(id, px(size), ch)), |a| f32::from(a.width))
                });
                width += advance;
            }
            height = height.max(f32::from(self.text.ascent(id, px(size)) + self.text.descent(id, px(size)).abs()));
        }
        if !any {
            return vec![0., 0.];
        }
        vec![width as f64, height as f64]
    }
}

fn caught(error: CaughtError) -> String {
    match error {
        CaughtError::Exception(exception) => {
            let message = exception.message().unwrap_or_default();
            let stack = exception.stack().unwrap_or_default();
            let name = exception.get::<_, String>("name").unwrap_or_else(|_| "Error".into());
            let head = format!("{name}: {message}");
            if stack.trim().is_empty() { head } else { format!("{head}\n{}", stack.trim_end()) }
        }
        CaughtError::Value(value) => format!("{value:?}"),
        CaughtError::Error(error) => error.to_string(),
    }
}

fn eval(ctx: &Ctx, source: &str, name: &str) -> Result<(), String> {
    let mut options = EvalOptions::default();
    options.strict = false;
    options.filename = Some(name.to_owned());
    ctx.eval_with_options::<(), _>(source, options).catch(ctx).map_err(caught)
}

/// The page's figures run and mounted: one [`Mounted`] per program in
/// `doc.figures` (`FigureContent::Program`'s index), the engine kept for
/// later frames, and problems from the page's own scripts.
pub struct Run {
    pub engine: Option<FigureEngine>,
    pub figures: Vec<Mounted>,
    pub problems: Vec<String>,
    pub millis: f32,
}

/// Runs a page's scripts and mounts its figures. `components` is the
/// lesson's `components.js` when the page loads it; `ticks` the page's
/// checklists, read live by `f.checked`.
pub fn run(doc: &Doc, components: Option<&str>, ticks: Ticks, text: Arc<TextSystem>, fonts: Fonts) -> Run {
    let started = Instant::now();
    let failed = |problem: String, n: usize| Run { engine: None, figures: vec![Mounted::Failed(problem.clone()); n], problems: vec![problem], millis: 0. };
    let n = doc.figures.len();
    let Ok(runtime) = Runtime::new() else { return failed("The figure engine couldn't start.".into(), n) };
    runtime.set_memory_limit(512 << 20);
    runtime.set_max_stack_size(8 << 20);
    let Ok(context) = Context::full(&runtime) else { return failed("The figure engine couldn't start.".into(), n) };
    let measurer = Arc::new(Measurer { text, fonts, advances: RefCell::default() });
    let mut problems = Vec::new();
    let mut figures = Vec::with_capacity(n);
    let clock = Instant::now();
    context.with(|ctx| {
        let globals = ctx.globals();
        let m = measurer.clone();
        let set = || -> rquickjs::Result<()> {
            globals.set("__measure", Function::new(ctx.clone(), move |json: String| m.measure(&json))?)?;
            globals.set("__now", Function::new(ctx.clone(), move || clock.elapsed().as_secs_f64() * 1000.)?)?;
            globals.set("__labelsJson", serde_json::to_string(&doc.labels).unwrap_or_default())?;
            let ticks = ticks.clone();
            globals.set("__checked", Function::new(ctx.clone(), move |id: String| ticks.borrow().get(&id).map(|t| serde_json::to_string(t).unwrap_or_default()))?)?;
            Ok(())
        };
        if let Err(error) = set() {
            problems.push(format!("the figure engine's host: {error}"));
            return;
        }
        if let Err(error) = eval(&ctx, CORE, "core.js").and_then(|_| eval(&ctx, HOST, "host.js")) {
            problems.push(format!("the figure engine: {error}"));
            return;
        }
        if let Some(components) = components
            && let Err(error) = eval(&ctx, components, learn::explainer::COMPONENTS_FILE)
        {
            problems.push(format!("{}: {error}", learn::explainer::COMPONENTS_FILE));
        }
        if let Some(script) = &doc.page_script
            && let Err(error) = eval(&ctx, script, "the page's script")
        {
            problems.push(format!("the page's script: {error}"));
        }
        // Each figure's script with `__figure` naming its place, so `figure()` registers it there.
        let mut errors: Vec<Option<String>> = Vec::with_capacity(n);
        for (i, figure) in doc.figures.iter().enumerate() {
            let _ = globals.set("__figure", i as f64);
            let name = figure.id.as_ref().map_or_else(|| format!("figure {}", figure.figure + 1), |id| format!("figure #{id}"));
            errors.push(eval(&ctx, &figure.script, &name).err());
        }
        let _ = globals.set("__figure", rquickjs::Value::new_null(ctx.clone()));
        let mount: Option<Function> = globals.get("__mount").ok();
        for (i, error) in errors.into_iter().enumerate() {
            let frame = mount.as_ref().map(|m| m.call::<_, Option<String>>((i as f64,)).catch(&ctx).map_err(caught));
            figures.push(match (frame, error) {
                (Some(Ok(Some(json))), _) => match serde_json::from_str::<Frame>(&json) {
                    Ok(frame) => Mounted::Frame(frame),
                    Err(e) => Mounted::Failed(format!("its frame couldn't be read: {e}")),
                },
                (_, Some(error)) => Mounted::Failed(error),
                (Some(Err(error)), None) => Mounted::Failed(error),
                _ => Mounted::Failed("its script didn't call figure()".into()),
            });
        }
    });
    while figures.len() < n {
        figures.push(Mounted::Failed("the figure engine didn't run".into()));
    }
    Run { engine: Some(FigureEngine { _runtime: runtime, context, clock }), figures, problems, millis: started.elapsed().as_secs_f32() * 1000. }
}
