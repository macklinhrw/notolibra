//! The figure engine's host in the app (docs/learn-explainer-native.md, the
//! frame contract): a QuickJS runtime per open explainer, running the
//! engine (`learn::explainer::ENGINE`: `core.js` and its modules, the files
//! the browser runtime starts with), then the lesson's `components.js`, the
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

/// The host the engine is made with: `measure`, `measureHtml`, `now` and
/// `checked` call into Rust (`checked` reads the page's checklists as ticked
/// now), `label` reads the page's labels, `palette` gives the theme's
/// colours as last set (`__setPalette`), `reducedMotion` whether the system
/// asks for less motion, as last set (`__setReducedMotion`). `__event`,
/// `__tick` and `__timing` drive a figure by its place; `__buffer` fetches a
/// buffer a frame names.
const HOST: &str = r#"
(function (global) {
  const labels = JSON.parse(global.__labelsJson || '{}');
  // The same object until the theme changes: the engine computes colours from it once.
  let palette = JSON.parse(global.__paletteJson || 'null');
  global.__setPalette = json => { palette = JSON.parse(json); };
  // The system's reduced motion: tweens and transitions jump to their ends (motion.js).
  let reduced = !!global.__reducedMotion;
  global.__setReducedMotion = on => { reduced = !!on; };
  const engine = ExplainerCore.create({
    reducedMotion: () => reduced,
    measure(spans, s) { const m = __measure(JSON.stringify([spans, s])); return { width: m[0], height: m[1] }; },
    measureHtml(html, width, size) { const m = __measureHtml(String(html), width == null ? -1 : +width, +size || 14); return { width: m[0], height: m[1] }; },
    palette: () => palette,
    now: () => __now(),
    label: id => Object.prototype.hasOwnProperty.call(labels, id) ? labels[id] : null,
    checked: id => { const ticks = __checked(String(id)); return ticks == null ? null : JSON.parse(ticks); },
  });
  global.__engine = engine;
  global.__defined = {};
  // The globals of the libraries a figure's parts mimic: reached for by habit, each says where its like is.
  const habits = {
    THREE: 'THREE comes from the figure: const { THREE, scene, camera } = f.three() (visual_format topic "3d")',
    OrbitControls: 'f.orbit(camera, { target }) is OrbitControls (visual_format topic "3d")',
    SpriteText: 'it is THREE.SpriteText, from const { THREE } = f.three() (visual_format topic "3d")',
    gsap: 'GSAP\'s tweens and timelines are f.to, f.from, f.fromTo and f.timeline (visual_format topic "motion")',
    Plotly: 'Plotly.newPlot(el, data, layout) is f.plot(data, layout) (visual_format topic "charts")',
    Chart: 'new Chart(ctx, config) is f.chart(config) (visual_format topic "charts")',
    d3: 'f.graph and f.tree take d3\'s node, link and hierarchy data, f.scale is its colour scales, and shapes are f\'s own calls (visual_format topic "kits")',
  };
  for (const name of Object.keys(habits)) if (!(name in global)) Object.defineProperty(global, name, { configurable: true, get() { throw new Error(`${name} isn't defined in a figure: ${habits[name]}`); } });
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
  global.__buffer = function (place, id) {
    const index = global.__defined[place];
    const data = index == null ? null : engine.buffer(index, String(id));
    return data == null ? null : JSON.stringify(data);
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
    /// The display list, shared with what draws it (a frame's shapes never change).
    #[serde(deserialize_with = "shared_shapes")]
    pub shapes: Rc<Vec<Value>>,
    pub controls: Vec<Control>,
    pub before: Vec<Part>,
    pub after: Vec<Part>,
    pub readout: Option<String>,
    pub problems: Vec<String>,
    pub error: Option<String>,
}

fn shared_shapes<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Rc<Vec<Value>>, D::Error> {
    Vec::<Value>::deserialize(deserializer).map(Rc::new)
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
        /// A track to drag through it (`f.play`'s `scrub`): where it is and how long it runs.
        #[serde(default)]
        scrub: Option<Scrub>,
        /// How long it plays, in seconds (a timeline's length, one pass of one that repeats for ever).
        #[serde(default)]
        duration: f64,
    },
    #[serde(other)]
    Unknown,
}

/// A play control's track: the second it shows, of how many.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
pub struct Scrub {
    #[serde(default)]
    pub time: f64,
    #[serde(default)]
    pub duration: f64,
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
    /// Milliseconds the clock was moved on (`skip`): an agent's film strip goes to a moment without waiting for it.
    skipped: Rc<std::cell::Cell<f64>>,
    /// Which engine this is, of all made while the app runs (its buffers' ids are only its own).
    serial: u64,
}

static ENGINES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl FigureEngine {
    /// The engine's clock (`host.now()`), in milliseconds.
    pub fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64() * 1000. + self.skipped.get()
    }

    /// Moves the engine's clock on by `ms`: timers, tweens and transitions due in that time are due now.
    pub fn skip(&self, ms: f64) {
        self.skipped.set(self.skipped.get() + ms.max(0.));
    }

    fn frame_call(&self, name: &str, place: usize, arg: Option<String>) -> Option<Frame> {
        self.context.with(|ctx| {
            let function: Function = ctx.globals().get(name).ok()?;
            let result = match arg {
                Some(arg) => function.call::<_, Option<String>>((place as f64, arg)),
                None => function.call::<_, Option<String>>((place as f64,)),
            };
            match result.catch(&ctx) {
                Ok(json) => json.and_then(|json| {
                    serde_json::from_str::<Frame>(&json).map_err(|e| ::log::warn!("learn: a figure's frame couldn't be read: {e}")).ok()
                }),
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

    /// The theme's palette changed (`Palette::host_json`): the engine computes its colours again on its next call.
    pub fn set_palette(&self, json: &str) {
        self.context.with(|ctx| {
            if let Ok(set) = ctx.globals().get::<_, Function>("__setPalette")
                && let Err(error) = set.call::<_, ()>((json.to_owned(),)).catch(&ctx)
            {
                ::log::warn!("learn: the figure engine's palette: {}", caught(error));
            }
        });
    }

    /// The system's reduced motion changed: tweens and transitions jump to their ends from now on.
    pub fn set_reduced_motion(&self, reduced: bool) {
        self.context.with(|ctx| {
            if let Ok(set) = ctx.globals().get::<_, Function>("__setReducedMotion")
                && let Err(error) = set.call::<_, ()>((reduced,)).catch(&ctx)
            {
                ::log::warn!("learn: the figure engine's reduced motion: {}", caught(error));
            }
        });
    }

    /// A buffer a frame names (`kit.buffer`: a 3D scene's geometry), by the figure's place and the buffer's id.
    pub fn buffer(&self, place: usize, id: &str) -> Option<Value> {
        serde_json::from_str(&self.buffer_text(place, id)?).ok()
    }

    /// As [`FigureEngine::buffer`], as the JSON the engine gave (a large geometry is read straight into its own type).
    pub fn buffer_text(&self, place: usize, id: &str) -> Option<String> {
        self.context.with(|ctx| {
            let function: Function = ctx.globals().get("__buffer").ok()?;
            function.call::<_, Option<String>>((place as f64, id.to_owned())).catch(&ctx).ok()?
        })
    }

    /// Which engine this is: no two made while the app runs share it.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn timing(&self, place: usize) -> Timing {
        self.context.with(|ctx| {
            let json = ctx
                .globals()
                .get::<_, Function>("__timing")
                .ok()
                .and_then(|f| f.call::<_, String>((place as f64,)).ok())
                .unwrap_or_default();
            let Ok(Value::Array(v)) = serde_json::from_str::<Value>(&json) else { return Timing::default() };
            Timing {
                pending: v.first().and_then(Value::as_bool).unwrap_or(false),
                animating: v.get(1).and_then(Value::as_bool).unwrap_or(false),
                due: v.get(2).and_then(Value::as_f64),
            }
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
pub struct Measurer {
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
    pub fn new(text: Arc<TextSystem>, fonts: Fonts) -> Measurer {
        Measurer { text, fonts, advances: RefCell::default() }
    }

    fn measure(&self, json: &str) -> Vec<f64> {
        let Ok(Value::Array(args)) = serde_json::from_str::<Value>(json) else { return vec![0., 0.] };
        let (spans, s) = (args.first().cloned().unwrap_or(Value::Null), args.get(1).cloned().unwrap_or(Value::Null));
        let (width, ascent, descent) = self.extent(&spans, &s);
        vec![width as f64, (ascent + descent) as f64]
    }

    /// A text's width, and its font's ascent and descent, from a frame's
    /// `spans` and style (the frame's short names: `size`, `font`, `weight`,
    /// `style`, `spacing`): what `host.measure` gives the engine, with the
    /// height in its two parts.
    pub fn extent(&self, spans: &Value, s: &Value) -> (f32, f32, f32) {
        let family = s.get("font").and_then(Value::as_str).unwrap_or("mono");
        let base_size = number(s.get("size")).unwrap_or(14.);
        let base_weight = s.get("weight").filter(|v| !v.is_null());
        let base_italic = s.get("style").and_then(Value::as_str) == Some("italic");
        let (mut width, mut ascent, mut descent) = (0f32, 0f32, 0f32);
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
                    std::iter::once(id)
                        .chain(fallbacks)
                        .find_map(|f| self.text.advance(f, px(size), ch).ok())
                        .map_or_else(|| f32::from(self.text.layout_width(id, px(size), ch)), |a| f32::from(a.width))
                });
                width += advance;
            }
            ascent = ascent.max(f32::from(self.text.ascent(id, px(size))));
            descent = descent.max(f32::from(self.text.descent(id, px(size)).abs()));
        }
        if !any {
            return (0., 0., 0.);
        }
        // SVG's letter-spacing: after every character.
        if let Some(spacing) = number(s.get("spacing")) {
            width += spacing
                * spans
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|span| span.get("t").and_then(Value::as_str).map_or(0, |t| t.chars().count()))
                    .sum::<usize>() as f32;
        }
        (width, ascent, descent)
    }

    /// A label's box (`host.measureHtml`): as `label` lays it out, and the painter draws it.
    fn measure_html(&self, html: &str, width: f64, size: f64) -> Vec<f64> {
        let laid = super::label::laid(html, (width >= 0.).then_some(width as f32), size as f32, &self.fonts, &self.text);
        vec![laid.width as f64, laid.height as f64]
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

/// The engine's 3D module (docs/learn-visuals.md, 3D).
const SCENE3D: &str = "scene3d.js";

/// Whether any of the page's scripts names something of 3D: `f.three`, or
/// one of Plotly's 3D traces (`scatter3d`, `mesh3d`, `surface`, `cone`).
fn uses_3d(doc: &Doc, components: Option<&str>) -> bool {
    let names = |text: &str| ["three", "3d", "surface", "cone"].iter().any(|word| text.contains(word));
    components.is_some_and(names) || doc.page_script.as_deref().is_some_and(names) || doc.figures.iter().any(|figure| names(&figure.script))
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
/// checklists, read live by `f.checked`; `reduced_motion` whether the system
/// asks for less motion now.
pub fn run(
    doc: &Doc,
    components: Option<&str>,
    ticks: Ticks,
    text: Arc<TextSystem>,
    fonts: Fonts,
    palette: &str,
    reduced_motion: bool,
) -> Run {
    let started = Instant::now();
    let failed = |problem: String, n: usize| Run {
        engine: None,
        figures: vec![Mounted::Failed(problem.clone()); n],
        problems: vec![problem],
        millis: 0.,
    };
    let n = doc.figures.len();
    let Ok(runtime) = Runtime::new() else { return failed("The figure engine couldn't start.".into(), n) };
    runtime.set_memory_limit(512 << 20);
    runtime.set_max_stack_size(8 << 20);
    let Ok(context) = Context::full(&runtime) else { return failed("The figure engine couldn't start.".into(), n) };
    let measurer = Arc::new(Measurer::new(text, fonts));
    let mut problems = Vec::new();
    let mut figures = Vec::with_capacity(n);
    let clock = Instant::now();
    let skipped = Rc::new(std::cell::Cell::new(0f64));
    let skipped_by = skipped.clone();
    context.with(|ctx| {
        let globals = ctx.globals();
        let m = measurer.clone();
        let set = || -> rquickjs::Result<()> {
            globals.set("__measure", Function::new(ctx.clone(), move |json: String| m.measure(&json))?)?;
            let m = measurer.clone();
            globals.set(
                "__measureHtml",
                Function::new(ctx.clone(), move |html: String, width: f64, size: f64| m.measure_html(&html, width, size))?,
            )?;
            globals.set("__paletteJson", palette)?;
            globals.set("__reducedMotion", reduced_motion)?;
            let skipped = skipped_by.clone();
            globals.set("__now", Function::new(ctx.clone(), move || clock.elapsed().as_secs_f64() * 1000. + skipped.get())?)?;
            globals.set("__labelsJson", serde_json::to_string(&doc.labels).unwrap_or_default())?;
            let ticks = ticks.clone();
            globals.set(
                "__checked",
                Function::new(ctx.clone(), move |id: String| {
                    ticks.borrow().get(&id).map(|t| serde_json::to_string(t).unwrap_or_default())
                })?,
            )?;
            Ok(())
        };
        if let Err(error) = set() {
            problems.push(format!("the figure engine's host: {error}"));
            return;
        }
        // The engine: the core, then its modules, as the browser runtime has them. The 3D module is
        // the largest (about 7 ms to evaluate, as long as the rest together): a page whose scripts
        // name nothing of 3D goes without it.
        let spatial = uses_3d(doc, components);
        let engine = learn::explainer::ENGINE
            .iter()
            .filter(|(name, _)| spatial || *name != SCENE3D)
            .try_for_each(|(name, source)| eval(&ctx, source, name));
        if let Err(error) = engine.and_then(|_| eval(&ctx, HOST, "host.js")) {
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
    Run {
        engine: Some(FigureEngine {
            _runtime: runtime,
            context,
            clock,
            skipped,
            serial: ENGINES.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }),
        figures,
        problems,
        millis: started.elapsed().as_secs_f32() * 1000.,
    }
}
