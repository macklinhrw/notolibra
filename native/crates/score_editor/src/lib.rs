//! The score editor (docs/sheet-music.md, Editing as in Dorico): a score
//! engraved by Verovio and edited with Dorico's default keys, as one
//! component with two presets ([`Preset`]): the Score applet's, with its
//! toolbar always shown, and a note embed's minimal view, which shows only
//! the music until it's clicked.
//!
//! - **Drawing.** Each change engraves the score again off the UI thread
//!   (`score::engrave_score`, a few milliseconds), as wide as the editor,
//!   and rasterizes it; until the new picture is ready the old one stays.
//!   The caret, the selection and the playhead are painted over the picture
//!   from its geometry, so moving them never engraves.
//! - **Keys** ([`keys`]) become `score::edit::Command`s, taken before any
//!   key binding while the editor is focused ([`register`]); the popovers
//!   (⇧K ⇧M ⇧C ⇧D ⇧T) take a line of text, as Dorico's do.
//! - **Sound** (macOS): each note written or selected sounds through the
//!   system's General MIDI piano; Space or P plays the score with the
//!   playhead following.
//! - **Saving** is the host's: [`ScoreEvent::Changed`] carries the
//!   score as LilyPond after each change.

pub mod keys;

pub mod roll;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use score::edit::{Caret, Command, Editor, Popover, parse_popover};
use score::frac::Frac;
use score::geometry::Geometry;
use score::model::{Kind, Score};
use std::sync::Arc;
use std::time::Duration;
use ui::StyledExt as _;

/// Where the editor is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// The Score applet: the toolbar always, room around the music.
    Applet,
    /// In a note: the music alone until focused, then a slim toolbar.
    Embed,
}

#[derive(Clone, Debug)]
pub enum ScoreEvent {
    /// The music changed: its LilyPond, to save.
    Changed(String),
    /// Esc with nothing selected: the host takes the keys back (a note).
    Done,
}

struct Picture {
    image: Arc<RenderImage>,
    /// Its size in points.
    natural: (f32, f32),
    geometry: Geometry,
    /// The width it was engraved at.
    width: f32,
    /// The score it shows (positions refer to it).
    score: Score,
}

pub struct ScoreEditor {
    editor: Editor,
    preset: Preset,
    focus: FocusHandle,
    picture: Option<Picture>,
    /// Bumped by each change; a picture of an older revision is replaced.
    revision: u64,
    drawn_revision: Option<u64>,
    drawing: bool,
    /// The width available, from the last layout.
    width: f32,
    colour: Option<Hsla>,
    error: Option<String>,
    retired: Vec<Arc<RenderImage>>,
    popover: Option<(Popover, String, Option<String>)>,
    #[cfg(target_os = "macos")]
    player: Option<score::playback::Player>,
    /// Play waits for these sounds to load (Settings → Music).
    loading: Option<Vec<String>>,
    /// The Instruments panel, while open.
    instruments: Option<InstrumentsPanel>,
    /// The Instruments button's window bounds, where the panel opens.
    instruments_button: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// The playhead, in whole notes, while playing.
    playhead: Option<Frac>,
    _playing: Option<Task<()>>,
    /// Where the music area was last laid out (window coordinates).
    area: Bounds<Pixels>,
    hovered: bool,
    /// Note input's shadow note under the pointer: staff, time, pitch.
    shadow: Option<(usize, Frac, i32)>,
    /// The Source view: the LilyPond, editable; why it doesn't read, if so.
    source_view: Option<SourceView>,
    /// The file's text when it couldn't be read, for the Source view.
    unread: Option<String>,
}

impl EventEmitter<ScoreEvent> for ScoreEditor {}

/// The Instruments panel (docs/sheet-music.md, Playback): each staff and
/// what plays it; a staff's row opens a search of every sound. A choice is
/// the staff's `midiInstrument`, saved in the score; Default leaves it to
/// Settings → Music.
struct InstrumentsPanel {
    /// The staff whose sound is being chosen.
    picking: Option<usize>,
    query: String,
    /// The highlighted row (a staff, or a search result).
    active: usize,
    scroll: ScrollHandle,
    catalog: std::rc::Rc<Vec<score::instruments::Entry>>,
}

/// Search results shown at most.
const RESULTS: usize = 150;

impl InstrumentsPanel {
    /// Default, then the sounds whose name and group hold every word typed.
    fn results(&self) -> Vec<score::instruments::Entry> {
        let words: Vec<String> = self.query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let default = score::instruments::Entry { value: None, label: "Default".into(), group: "Settings → Music".into() };
        let matches = |e: &score::instruments::Entry| {
            let text = format!("{} {}", e.label, e.group).to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        };
        std::iter::once(default)
            .filter(|e| words.is_empty() || matches(e))
            .chain(self.catalog.iter().filter(|e| matches(e)).cloned())
            .take(RESULTS)
            .collect()
    }
}

/// The score's LilyPond, edited as text (docs/sheet-music.md, the subset).
struct SourceView {
    text: Entity<ui::TextareaState>,
    error: Option<String>,
    /// The music changed by other means: the text follows when it isn't
    /// being typed in.
    stale: bool,
    _changes: Subscription,
}

/// Every score editor, for the keystroke interceptor.
struct Editors {
    views: Vec<WeakEntity<ScoreEditor>>,
    _intercept: Subscription,
}

impl Global for Editors {}

/// A focused score editor takes its keys before any key binding: gpui
/// matches bindings before an element's key listeners, and a score embedded
/// in a note sits inside the note editor's key context, whose bindings
/// (⌥↑ moves a line, Escape…) would otherwise win. Keys it doesn't use
/// (⌘S, ⌘T…) go on as usual.
fn register(view: WeakEntity<ScoreEditor>, cx: &mut App) {
    if !cx.has_global::<Editors>() {
        let intercept = cx.intercept_keystrokes(|event, window, cx| {
            let views = cx.global::<Editors>().views.clone();
            for view in views.iter().filter_map(WeakEntity::upgrade) {
                if !view.read(cx).focus.is_focused(window) {
                    continue;
                }
                let handled = view.update(cx, |view, cx| view.keystroke(&event.keystroke, window, cx));
                if handled {
                    cx.stop_propagation();
                }
                return;
            }
        });
        cx.set_global(Editors { views: Vec::new(), _intercept: intercept });
    }
    let editors = cx.global_mut::<Editors>();
    editors.views.retain(|v| v.upgrade().is_some());
    editors.views.push(view);
}

impl Focusable for ScoreEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The widths music is engraved at: the editor's, in 40px steps.
fn engrave_width(available: f32) -> f32 {
    ((available / 40.).floor() * 40.).clamp(240., 2000.)
}

fn hex(color: Hsla) -> String {
    let rgba = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(rgba.r), byte(rgba.g), byte(rgba.b))
}

impl ScoreEditor {
    /// An editor of `source` (LilyPond in the app's subset); a blank score
    /// when it's empty. A source that can't be read is an error the editor
    /// shows (and doesn't overwrite).
    pub fn new(source: &str, preset: Preset, cx: &mut Context<Self>) -> ScoreEditor {
        let (score, error) = if source.trim().is_empty() {
            (Editor::blank(), None)
        } else {
            match score::read_lilypond(source) {
                Ok(score) => (score, None),
                Err(error) => (Editor::blank(), Some(error)),
            }
        };
        register(cx.weak_entity(), cx);
        let unread = error.as_ref().map(|_| source.to_owned());
        ScoreEditor {
            editor: Editor::new(score),
            preset,
            focus: cx.focus_handle(),
            picture: None,
            revision: 0,
            drawn_revision: None,
            drawing: false,
            width: 0.,
            colour: None,
            error,
            retired: Vec::new(),
            popover: None,
            #[cfg(target_os = "macos")]
            player: None,
            loading: None,
            instruments: None,
            instruments_button: Default::default(),
            playhead: None,
            _playing: None,
            area: Bounds::default(),
            hovered: false,
            shadow: None,
            source_view: None,
            unread,
        }
    }

    /// The file couldn't be read: why (the editor shows it and won't save).
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The music as LilyPond.
    pub fn source(&self) -> String {
        score::write::write(&self.editor.score)
    }

    /// Replaces the music (the file changed elsewhere), keeping undo.
    pub fn reload(&mut self, source: &str, cx: &mut Context<Self>) {
        if let Ok(score) = score::read_lilypond(source)
            && score::write::write(&score) != self.source()
        {
            self.editor = Editor::new(score);
            self.error = None;
            self.revision += 1;
            cx.notify();
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    /// Runs a command; engraves, saves and sounds what it asks.
    pub fn apply(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.error.is_some() {
            return;
        }
        let effect = self.editor.apply(command);
        if effect.changed {
            self.revision += 1;
            cx.emit(ScoreEvent::Changed(self.source()));
            if let Some(view) = &mut self.source_view {
                view.stale = true;
            }
        }
        if !effect.sound.is_empty() && self.player.is_none() {
            self.sound(&effect.sound, cx);
        }
        cx.notify();
    }

    /// What plays each staff (Settings → Music; docs/sheet-music.md,
    /// Playback).
    fn casting(&self) -> (Vec<score::instruments::Casting>, Vec<score::perform::Sound>) {
        let castings = score::instruments::cast(&self.editor.score);
        let library = score::perform::library();
        let installed = installed();
        let sounds = castings
            .iter()
            .map(|c| {
                let sound = score::perform::sound_for(c, library);
                if available(sound, installed) { sound } else { score::perform::sound_for(&c.unforced(), library) }
            })
            .collect();
        (castings, sounds)
    }

    pub fn open_instruments(&mut self, cx: &mut Context<Self>) {
        let catalog = std::rc::Rc::new(score::instruments::catalog(installed()));
        self.instruments = Some(InstrumentsPanel { picking: None, query: String::new(), active: 0, scroll: ScrollHandle::new(), catalog });
        self.warm();
        cx.notify();
    }

    /// Each staff: its label, what plays it, and whether the score chose it.
    fn staff_sounds(&self) -> Vec<(String, String, bool)> {
        let (castings, sounds) = self.casting();
        let installed = installed();
        castings
            .iter()
            .zip(sounds)
            .enumerate()
            .map(|(i, (c, sound))| {
                let staff = &self.editor.score.staves[i];
                let label = staff.name.clone().or_else(|| staff.short_name.clone()).unwrap_or_else(|| format!("Staff {}", i + 1));
                let text = match c.forced {
                    Some(forced) if available(forced, installed) => score::instruments::describe(forced, c.program),
                    Some(forced) => format!(
                        "{} isn't installed: {}",
                        score::instruments::describe(forced, c.program),
                        score::instruments::describe(sound, c.program)
                    ),
                    None => format!("Default · {}", score::instruments::describe(sound, c.program)),
                };
                (label, text, c.forced.is_some())
            })
            .collect()
    }

    fn choose_sound(&mut self, staff: usize, value: Option<String>, cx: &mut Context<Self>) {
        self.apply(Command::SetSound { staff, value }, cx);
        if let Some(panel) = &mut self.instruments {
            panel.picking = None;
            panel.query.clear();
            panel.active = staff;
        }
        self.warm();
        cx.notify();
    }

    /// Keys while the panel is open: ↑ ↓ Return Esc, and typing to search.
    fn instruments_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let staves = self.editor.score.staves.len();
        let Some(panel) = &mut self.instruments else { return false };
        if keystroke.modifiers.platform || keystroke.modifiers.control {
            return false;
        }
        let rows = match panel.picking {
            Some(_) => panel.results().len(),
            None => staves,
        };
        match keystroke.key.as_str() {
            "escape" => {
                if panel.picking.take().is_some() {
                    panel.query.clear();
                } else {
                    self.instruments = None;
                }
            }
            "up" => panel.active = panel.active.saturating_sub(1),
            "down" => panel.active = (panel.active + 1).min(rows.saturating_sub(1)),
            "enter" => match panel.picking {
                None if staves > 0 => {
                    panel.picking = Some(panel.active.min(staves - 1));
                    panel.active = 0;
                }
                Some(staff) => {
                    if let Some(entry) = panel.results().get(panel.active).cloned() {
                        self.choose_sound(staff, entry.value, cx);
                    }
                }
                None => {}
            },
            "backspace" if panel.picking.is_some() => {
                panel.query.pop();
                panel.active = 0;
            }
            _ if panel.picking.is_some() => {
                let Some(text) = keystroke.key_char.clone().filter(|t| !t.chars().any(char::is_control)) else { return true };
                panel.query.push_str(&text);
                panel.active = 0;
            }
            _ => {}
        }
        if let Some(panel) = &self.instruments {
            panel.scroll.scroll_to_item(panel.active);
        }
        cx.notify();
        true
    }

    fn render_instruments(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.instruments.as_ref()?;
        let c = ui::colors(cx);
        let bounds = self.instruments_button.get();
        let at = point(bounds.origin.x, bounds.origin.y + bounds.size.height + px(4.));
        let mut body = ui::Panel::popover().w(px(340.));
        match panel.picking {
            None => {
                body = body.child(ui::menu_label("Instruments: what plays each staff", cx));
                let mut list = div().id("score-staves").flex().flex_col().max_h(px(320.)).overflow_y_scroll().track_scroll(&panel.scroll);
                for (i, (label, sound, chosen)) in self.staff_sounds().into_iter().enumerate() {
                    list = list.child(
                        ui::MenuRow::new(("score-staff", i), label)
                            .icon("music")
                            .description(sound)
                            .checked(chosen)
                            .active(i == panel.active)
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                if let Some(panel) = &mut this.instruments {
                                    panel.picking = Some(i);
                                    panel.query.clear();
                                    panel.active = 0;
                                }
                                this.focus(window, cx);
                                cx.notify();
                            })),
                    );
                }
                body = body.child(list).child(
                    div()
                        .px(px(8.))
                        .py(px(6.))
                        .text_style(ui::Type::Caption)
                        .text_color(c.muted_foreground)
                        .child("Saved in the score. Default follows Settings → Music."),
                );
            }
            Some(staff) => {
                let label = self.staff_sounds().get(staff).map(|r| r.0.clone()).unwrap_or_default();
                let current = self.editor.score.staves.get(staff).and_then(|s| s.midi_instrument.clone());
                body = body.child(ui::menu_label(format!("{label}: choose a sound"), cx)).child(
                    div()
                        .mx(px(6.))
                        .my(px(4.))
                        .px_2()
                        .py_1()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(c.ring)
                        .text_color(if panel.query.is_empty() { c.muted_foreground } else { c.foreground })
                        .child(if panel.query.is_empty() {
                            "Type to search: violin, pad, ivory…▏".to_string()
                        } else {
                            format!("{}▏", panel.query)
                        }),
                );
                let results = panel.results();
                let mut list = div().id("score-sounds").flex().flex_col().max_h(px(320.)).overflow_y_scroll().track_scroll(&panel.scroll);
                if results.is_empty() {
                    list = list.child(div().px(px(8.)).py(px(6.)).text_color(c.muted_foreground).child("No sound has that name."));
                }
                for (i, entry) in results.into_iter().enumerate() {
                    let checked = entry.value == current;
                    let value = entry.value.clone();
                    list = list.child(
                        ui::MenuRow::new(("score-sound", i), entry.label.clone())
                            .detail(entry.group.clone())
                            .checked(checked)
                            .active(i == panel.active)
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.choose_sound(staff, value.clone(), cx);
                                this.focus(window, cx);
                            })),
                    );
                }
                body = body.child(list).child(
                    div()
                        .px(px(8.))
                        .py(px(6.))
                        .text_style(ui::Type::Caption)
                        .text_color(c.muted_foreground)
                        .child("↑ ↓ and Return choose; Esc goes back."),
                );
            }
        }
        let view = cx.entity().downgrade();
        Some(
            ui::popover_at("score-instruments", at, body, move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.instruments = None;
                    cx.notify();
                });
            })
            .into_any_element(),
        )
    }

    /// Starts loading the sounds this score plays on, so Play needn't wait.
    #[cfg(target_os = "macos")]
    fn warm(&self) {
        let (_, mut sounds) = self.casting();
        if sounds.iter().all(|s| *s == score::perform::Sound::BuiltIn) {
            return;
        }
        sounds.push(score::perform::Sound::BuiltIn);
        if let Ok(engine) = score::playback::engine() {
            let _ = engine.prepare(&sounds);
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn warm(&self) {}

    /// Note input's sound: the notes just written, on their staff's sound.
    #[cfg(target_os = "macos")]
    fn sound(&mut self, keys: &[u8], cx: &mut Context<Self>) {
        let staff = self.editor.caret.map(|c| c.staff).or_else(|| self.editor.selection.first().map(|s| s.0)).unwrap_or(0);
        let (castings, sounds) = self.casting();
        let sound = sounds.get(staff).copied().unwrap_or(score::perform::Sound::BuiltIn);
        let program = castings.get(staff).map(|c| c.program).unwrap_or(0);
        score::playback::preview(sound, program, keys, true);
        let keys = keys.to_vec();
        cx.spawn(async move |_: WeakEntity<ScoreEditor>, cx: &mut AsyncApp| {
            cx.background_executor().timer(Duration::from_millis(450)).await;
            score::playback::preview(sound, program, &keys, false);
        })
        .detach();
    }

    #[cfg(not(target_os = "macos"))]
    fn sound(&mut self, _: &[u8], _: &mut Context<Self>) {}

    pub fn playing(&self) -> bool {
        self.playhead.is_some()
    }

    /// Plays from `from` (whole notes), or stops. Sounds still loading
    /// are waited for (the toolbar says so; Play again cancels).
    #[cfg(target_os = "macos")]
    pub fn toggle_play(&mut self, from: Option<Frac>, cx: &mut Context<Self>) {
        if self.player.take().is_some() || self.loading.take().is_some() {
            self.playhead = None;
            self._playing = None;
            cx.notify();
            return;
        }
        let mut start = from.unwrap_or(Frac::ZERO);
        if start >= self.music_end() {
            start = Frac::ZERO;
        }
        if self.music_end() <= Frac::ZERO {
            return;
        }
        let engine = match score::playback::engine() {
            Ok(engine) => engine,
            Err(error) => {
                log::warn!("score: can't play: {error}");
                return;
            }
        };
        let (_, mut sounds) = self.casting();
        sounds.push(score::perform::Sound::BuiltIn);
        match engine.prepare(&sounds) {
            score::playback::Readiness::Ready => self.start_playing(start, cx),
            score::playback::Readiness::Loading(names) => {
                self.loading = Some(names);
                self._playing = Some(cx.spawn(async move |this: WeakEntity<ScoreEditor>, cx: &mut AsyncApp| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(100)).await;
                        let waiting = this
                            .update(cx, |this, cx| {
                                if this.loading.is_none() {
                                    return false;
                                }
                                let (_, mut sounds) = this.casting();
                                sounds.push(score::perform::Sound::BuiltIn);
                                match engine.prepare(&sounds) {
                                    score::playback::Readiness::Ready => {
                                        this.loading = None;
                                        this.start_playing(start, cx);
                                        false
                                    }
                                    score::playback::Readiness::Loading(names) => {
                                        if this.loading.as_ref() != Some(&names) {
                                            this.loading = Some(names);
                                            cx.notify();
                                        }
                                        true
                                    }
                                }
                            })
                            .unwrap_or(false);
                        if !waiting {
                            break;
                        }
                    }
                }));
            }
        }
        cx.notify();
    }

    /// Plays from `start` on the sounds loaded; one that failed to load
    /// plays built-in.
    #[cfg(target_os = "macos")]
    fn start_playing(&mut self, start: Frac, cx: &mut Context<Self>) {
        let Ok(engine) = score::playback::engine() else { return };
        let (castings, sounds) = self.casting();
        let sounds: Vec<score::perform::Sound> = sounds.into_iter().map(|s| engine.usable(s)).collect();
        let performance = score::perform::perform(&self.editor.score, &castings, &sounds, &|s| engine.keyswitches(s));
        // Stops after the last note, not the rest that fills its bar.
        let end = self.music_end().to_f64() * 4.;
        match score::playback::Player::start(&performance, start.to_f64() * 4., end) {
            Ok(player) => {
                self.player = Some(player);
                self.playhead = Some(start);
                // The playhead follows every frame (about 60 times a second).
                self._playing = Some(cx.spawn(async move |this: WeakEntity<ScoreEditor>, cx: &mut AsyncApp| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(16)).await;
                        let going = this
                            .update(cx, |this, cx| {
                                let Some(player) = &this.player else { return false };
                                if player.finished() {
                                    this.player = None;
                                    this.playhead = None;
                                    cx.notify();
                                    return false;
                                }
                                let beats = player.beats();
                                this.playhead = Some(Frac::new((beats * 960.).round() as i64, 3840));
                                cx.notify();
                                true
                            })
                            .unwrap_or(false);
                        if !going {
                            break;
                        }
                    }
                }));
            }
            Err(error) => log::warn!("score: can't play: {error}"),
        }
        cx.notify();
    }

    #[cfg(not(target_os = "macos"))]
    pub fn toggle_play(&mut self, _: Option<Frac>, _: &mut Context<Self>) {}

    /// The score being edited (verification runs).
    pub fn score(&self) -> &Score {
        &self.editor.score
    }

    pub fn editing(&self) -> &Editor {
        &self.editor
    }

    /// Whether the engraving shows the latest change.
    /// The Instruments panel's rows (staff, sound, chosen), while it's open.
    pub fn instruments_for_test(&self) -> Option<Vec<(String, String, bool)>> {
        self.instruments.as_ref().map(|_| self.staff_sounds())
    }

    /// The sounds Play waits for, while it waits.
    pub fn loading_for_test(&self) -> Option<Vec<String>> {
        self.loading.clone()
    }

    /// The playhead while playing (whole notes).
    pub fn playhead_for_test(&self) -> Option<Frac> {
        self.playhead
    }

    pub fn drawn(&self) -> bool {
        self.picture.is_some() && self.drawn_revision == Some(self.revision) && !self.drawing
    }

    /// Where an event's notehead (a chord's first) is, in window coordinates.
    pub fn item_position(&self, id: &str) -> Option<Point<Pixels>> {
        let picture = self.picture.as_ref()?;
        let item = picture.geometry.items.get(id).or_else(|| picture.geometry.items.get(&format!("{id}-p0")))?;
        let scale = self.scale(picture);
        Some(self.area.origin + point(px((item.x + 4.) * scale), px(item.y * scale)))
    }

    /// Whether the Source view is open, and why its text doesn't read
    /// (verification runs).
    pub fn source_for_test(&self) -> Option<Option<String>> {
        self.source_view.as_ref().map(|v| v.error.clone())
    }

    /// Where a click writes `diatonic` at `time` on `staff`, in window
    /// coordinates (verification runs).
    pub fn point_for_test(&self, staff: usize, time: Frac, diatonic: i32) -> Option<Point<Pixels>> {
        let picture = self.picture.as_ref()?;
        let (x, staff_box) = picture.geometry.x_at(&picture.score, staff, time)?;
        let y = Geometry::y_of(&staff_box, self.editor.clef_at(staff, time), diatonic);
        let scale = self.scale(picture);
        Some(self.area.origin + point(px((x + 3.) * scale), px(y * scale)))
    }

    /// Where playing starts: the selection, else the caret, else the start.
    /// Shows or hides the Source view.
    pub fn toggle_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.source_view.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        let initial = self.unread.clone().unwrap_or_else(|| self.source());
        let text = cx.new(|cx| ui::TextareaState::new(window, cx).auto_grow(4, 24));
        text.update(cx, |text, cx| text.set_value(initial, window, cx));
        let changes = cx.subscribe(&text, |this, text, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                let value = text.read(cx).value().to_string();
                this.source_edited(value, cx);
            }
        });
        let error = self.error.clone();
        self.source_view = Some(SourceView { text: text.clone(), error, stale: false, _changes: changes });
        let handle = text.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// The LilyPond was typed in: the music follows when it reads (the text
    /// is saved as typed); otherwise the reason shows and the music waits.
    fn source_edited(&mut self, text: String, cx: &mut Context<Self>) {
        match score::read_lilypond(&text) {
            Ok(score) => {
                self.editor.set_score(score);
                self.error = None;
                self.unread = None;
                self.revision += 1;
                if let Some(view) = &mut self.source_view {
                    view.error = None;
                }
                cx.emit(ScoreEvent::Changed(text));
            }
            Err(message) => {
                if let Some(view) = &mut self.source_view {
                    view.error = Some(message);
                }
            }
        }
        cx.notify();
    }

    /// From the selection, else the caret; from the start when that's at
    /// or past the last note (after writing, the caret is past it).
    fn play_from(&self) -> Option<Frac> {
        let selected = self
            .editor
            .selection
            .iter()
            .filter_map(|(s, v, id)| self.editor.score.staves.get(*s)?.voices.get(*v)?.iter().find(|e| &e.id == id))
            .map(|e| e.time)
            .min();
        let from = selected.or(self.editor.caret.map(|c| c.time)).unwrap_or(Frac::ZERO);
        Some(if from >= self.music_end() { Frac::ZERO } else { from })
    }

    /// Where the last note ends.
    fn music_end(&self) -> Frac {
        self.editor
            .score
            .staves
            .iter()
            .flat_map(|s| s.voices.iter().flatten())
            .filter(|e| matches!(e.kind, Kind::Note { .. }))
            .map(|e| e.time + e.length)
            .max()
            .unwrap_or(Frac::ZERO)
    }

    /// A key while focused; whether the editor used it.
    fn keystroke(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.instruments.is_some() && self.instruments_key(keystroke, cx) {
            return true;
        }
        if let Some((kind, text, _)) = &mut self.popover {
            match keystroke.key.as_str() {
                "escape" => self.popover = None,
                "enter" => {
                    let (kind, text) = (*kind, text.clone());
                    match parse_popover(kind, &text) {
                        Ok(command) => {
                            self.popover = None;
                            self.apply(command, cx);
                        }
                        Err(message) => {
                            if let Some(popover) = &mut self.popover {
                                popover.2 = Some(message);
                            }
                        }
                    }
                }
                "backspace" => {
                    text.pop();
                }
                _ => {
                    if let Some(typed) = &keystroke.key_char
                        && !keystroke.modifiers.platform
                        && !keystroke.modifiers.control
                    {
                        text.push_str(typed);
                    }
                }
            }
            cx.notify();
            return true;
        }
        match keys::action(keystroke, self.editor.caret.is_some()) {
            Some(keys::Action::Command(Command::Escape))
                if self.editor.caret.is_none() && self.editor.selection.is_empty() && self.popover.is_none() =>
            {
                cx.emit(ScoreEvent::Done);
            }
            Some(keys::Action::Command(command)) => self.apply(command, cx),
            Some(keys::Action::Popover(kind)) => self.popover = Some((kind, String::new(), None)),
            Some(keys::Action::Play) => {
                let from = self.play_from();
                self.toggle_play(if self.playing() { None } else { from }, cx);
            }
            Some(keys::Action::PlayFromStart) => self.toggle_play(Some(Frac::ZERO), cx),
            None => return false,
        }
        let _ = window;
        cx.notify();
        true
    }

    /// A click on the music: an item selects it (⇧ or ⌘ adds); in note
    /// input, an empty place on a staff moves the caret there.
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.warm();
        cx.stop_propagation();
        let Some(picture) = &self.picture else { return };
        let scale = self.scale(picture);
        let local = event.position - self.area.origin;
        let (x, y) = (f32::from(local.x) / scale, f32::from(local.y) / scale);
        let extend = event.modifiers.shift || event.modifiers.platform;
        // Note input: a click writes a note where it lands (Dorico's mouse input).
        if self.editor.caret.is_some() {
            if let Some((staff, time, diatonic)) = self.target_at(picture, x, y) {
                self.apply(Command::WriteAt { caret: Caret { staff, voice: 0, time }, diatonic }, cx);
                self.shadow = None;
            }
            return;
        }
        if let Some(id) = picture.geometry.hit(x, y, 9.) {
            let id = id.split("-p").next().unwrap_or(id).to_owned();
            // The event's staff and voice.
            let found = picture.score.staves.iter().enumerate().find_map(|(s, staff)| {
                staff.voices.iter().enumerate().find_map(|(v, voice)| voice.iter().any(|e| e.id == id).then_some((s, v)))
            });
            if let Some((staff, voice)) = found {
                self.apply(Command::Select { staff, voice, id, extend }, cx);
                return;
            }
        }
        // An empty place on a staff: note input starts there; the next
        // click writes.
        if let Some((staff, time, diatonic)) = self.target_at(picture, x, y) {
            self.apply(Command::Place(Caret { staff, voice: 0, time }), cx);
            self.shadow = Some((staff, time, diatonic));
        } else if !extend {
            self.editor.selection.clear();
        }
        cx.notify();
    }

    /// What a point on the music means in note input: the staff, the time
    /// (on the input grid; after the music, the next bar) and the pitch.
    fn target_at(&self, picture: &Picture, x: f32, y: f32) -> Option<(usize, Frac, i32)> {
        let geometry = &picture.geometry;
        let (staff_box, time) = match geometry.staff_at(x, y).copied() {
            Some(staff_box) => (staff_box, self.time_at(picture, staff_box.measure, staff_box.staff, x)),
            None => {
                // Right of the music on a staff's row: the bar after the last.
                let row = geometry
                    .staves
                    .iter()
                    .filter(|b| y >= b.top - b.space * 4. && y <= b.bottom() + b.space * 4. && x > b.right)
                    .max_by(|a, b| a.right.total_cmp(&b.right))?;
                let barlines = picture.score.barlines();
                (*row, barlines.get(row.measure + 1).copied().unwrap_or(picture.score.end()))
            }
        };
        let clef = self.editor.clef_at(staff_box.staff, time);
        let diatonic = Geometry::diatonic_at(&staff_box, clef, y);
        Some((staff_box.staff, time, diatonic))
    }

    /// The pointer over the music: in note input, the shadow note follows.
    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let shadow = match (&self.picture, self.editor.caret) {
            (Some(picture), Some(_)) => {
                let scale = self.scale(picture);
                let local = event.position - self.area.origin;
                self.target_at(picture, f32::from(local.x) / scale, f32::from(local.y) / scale)
            }
            _ => None,
        };
        if shadow != self.shadow {
            self.shadow = shadow;
            cx.notify();
        }
    }

    /// The time on a staff nearest `x`, on an eighth.
    fn time_at(&self, picture: &Picture, measure: usize, staff: usize, x: f32) -> Frac {
        let barlines = picture.score.barlines();
        let (start, end) = (barlines.get(measure).copied().unwrap_or(Frac::ZERO), barlines.get(measure + 1).copied().unwrap_or(Frac::ZERO));
        let mut best = (start, f32::MAX);
        let mut t = start;
        // The input grid: eighths, or the note value when it's shorter.
        let value = Frac::of_value(self.editor.value.0, self.editor.value.1);
        let grid = if value < Frac::new(1, 8) { value } else { Frac::new(1, 8) };
        while t < end {
            if let Some((tx, _)) = picture.geometry.x_at(&picture.score, staff, t) {
                let d = (tx - x).abs();
                if d < best.1 {
                    best = (t, d);
                }
            }
            t = t + grid;
        }
        best.0
    }

    fn scale(&self, picture: &Picture) -> f32 {
        let available = f32::from(self.area.size.width);
        if available > 0. && picture.natural.0 > available { available / picture.natural.0 } else { 1. }
    }

    /// Engraves again when the score, the width or the colour changed.
    fn draw_if_stale(&mut self, colour: Hsla, cx: &mut Context<Self>) {
        let width = engrave_width(self.width);
        let stale_width = self.picture.as_ref().is_some_and(|p| p.width != width);
        if self.colour != Some(colour) {
            self.colour = Some(colour);
            self.drawn_revision = None;
        }
        if self.width <= 0. || self.drawing || (self.drawn_revision == Some(self.revision) && !stale_width) {
            return;
        }
        self.drawing = true;
        let revision = self.revision;
        let score = self.editor.score.clone();
        let palette = score::Palette { text: hex(colour) };
        let svg = cx.svg_renderer();
        // The applet's music is larger than a note's (Verovio's scale).
        let scale = match self.preset {
            Preset::Applet => 55.,
            Preset::Embed => score::SCALE,
        };
        let task = cx.background_executor().spawn(async move {
            let (engraving, geometry) = score::engrave_score_at(&score, &palette, width, scale)?;
            let image = Image::from_bytes(ImageFormat::Svg, engraving.svg.into_bytes());
            let image = image.to_image_data(svg).map_err(|e| e.to_string())?;
            let pixels = image.size(0);
            let natural = (pixels.width.0 as f32 / SMOOTH_SVG_SCALE_FACTOR, pixels.height.0 as f32 / SMOOTH_SVG_SCALE_FACTOR);
            Ok::<_, String>(Picture { image, natural, geometry, width, score })
        });
        cx.spawn(async move |this: WeakEntity<ScoreEditor>, cx: &mut AsyncApp| {
            let drawn = task.await;
            let _ = this.update(cx, |this, cx| {
                this.drawing = false;
                match drawn {
                    Ok(picture) => {
                        if let Some(old) = this.picture.replace(picture) {
                            this.retired.push(old.image);
                        }
                    }
                    Err(message) => log::debug!("score: {message}"),
                }
                this.drawn_revision = Some(revision);
                cx.notify();
            });
        })
        .detach();
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = ui::colors(cx);
        let input = self.editor.caret.is_some();
        let value = self.editor.value;
        let duration = |key: u8, log: i32, symbol: &'static str, name: &'static str| {
            ui::Button::new(("score-value", key as usize))
                .label(symbol)
                .quiet()
                .small()
                .selected(value.0 == log)
                .tooltip(format!("{name} ({key})"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply(Command::Duration(key), cx);
                    this.focus(window, cx);
                }))
        };
        let toggle = |id: &'static str, label: &'static str, on: bool, tip: &'static str, command: Command| {
            ui::Button::new(id).label(label).quiet().small().selected(on).tooltip(tip).on_click(cx.listener(move |this, _, window, cx| {
                this.apply(command.clone(), cx);
                this.focus(window, cx);
            }))
        };
        let accidental = self.editor.accidental;
        div()
            .flex()
            .items_center()
            .gap_1()
            .flex_wrap()
            .px_1()
            .py_0p5()
            .text_color(c.muted_foreground)
            .child(
                ui::Button::new("score-play")
                    .icon(if self.playing() || self.loading.is_some() { "square" } else { "play" })
                    .quiet()
                    .small()
                    .tooltip(if self.playing() || self.loading.is_some() { "Stop (Space)" } else { "Play (Space; P from the selection)" })
                    .on_click(cx.listener(|this, _, window, cx| {
                        let from = this.play_from();
                        this.toggle_play(from, cx);
                        this.focus(window, cx);
                    })),
            )
            .when_some(self.loading.as_ref(), |row, names| {
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .child(ui::Spinner::new("score-loading").size_px(px(12.)))
                        .child(format!("Loading {}…", names.join(", "))),
                )
            })
            .child(
                ui::Button::new("score-input")
                    .icon("pencil")
                    .quiet()
                    .small()
                    .selected(input)
                    .tooltip(if input { "Stop note input (Esc)" } else { "Note input (⇧N)" })
                    .on_click(cx.listener(|this, _, window, cx| {
                        let command = if this.editor.caret.is_some() { Command::Escape } else { Command::StartInput };
                        this.apply(command, cx);
                        this.focus(window, cx);
                    })),
            )
            .child(
                div()
                    .relative()
                    .child(
                        ui::Button::new("score-instruments")
                            .icon("sliders-horizontal")
                            .quiet()
                            .small()
                            .selected(self.instruments.is_some())
                            .tooltip("Instruments: what plays each staff")
                            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                                if ui::press::reopens_click("score-instruments", event) {
                                    return;
                                }
                                if this.instruments.take().is_none() {
                                    this.open_instruments(cx);
                                }
                                this.focus(window, cx);
                                cx.notify();
                            })),
                    )
                    .child(ui::measure(self.instruments_button.clone())),
            )
            .child(
                ui::Button::new("score-source")
                    .icon("code-xml")
                    .quiet()
                    .small()
                    .selected(self.source_view.is_some())
                    .tooltip(if self.source_view.is_some() { "Hide the LilyPond" } else { "Edit the LilyPond" })
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_source(window, cx))),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(c.border))
            .child(duration(8, 0, "𝅝", "Whole"))
            .child(duration(7, 1, "𝅗𝅥", "Half"))
            .child(duration(6, 2, "♩", "Quarter"))
            .child(duration(5, 3, "♪", "Eighth"))
            .child(duration(4, 4, "𝅘𝅥𝅯", "Sixteenth"))
            .child(toggle("score-dot", "•", value.1 > 0, "Dotted (.)", Command::ToggleDot))
            .child(div().w(px(1.)).h(px(16.)).bg(c.border))
            .child(toggle("score-flat", "♭", accidental == Some(-1), "Flat (-)", Command::Accidental(-1)))
            .child(toggle("score-natural", "♮", accidental == Some(0), "Natural (0)", Command::Accidental(0)))
            .child(toggle("score-sharp", "♯", accidental == Some(1), "Sharp (=)", Command::Accidental(1)))
            .child(div().w(px(1.)).h(px(16.)).bg(c.border))
            .child(toggle("score-rest", "Rest", self.editor.rests, "Rests (,)", Command::ToggleRests))
            .child(toggle("score-chord", "Chord", self.editor.chord, "Chords (Q)", Command::ToggleChord))
            .child(toggle("score-tie", "Tie", false, "Tie (T)", Command::Tie))
            .when(input, |this| {
                this.child(div().text_style(ui::Type::Caption).child("Click or A–G to write · ⌥⇧ above · ⌃ below · Space next · Esc done"))
            })
            .when(!input && self.editor.selection.is_empty(), |this| {
                this.child(div().text_style(ui::Type::Caption).child("Click the staff or ⇧N to write notes · click a note to select"))
            })
    }

    /// The caret, the selection and the playhead, over the picture.
    fn paint_overlays(&self, picture: &Picture, origin: Point<Pixels>, scale: f32, window: &mut Window, cx: &App) {
        let c = ui::colors(cx);
        let at = |x: f32, y: f32| point(origin.x + px(x * scale), origin.y + px(y * scale));
        // The selection: a tint behind each selected notehead or rest.
        for (s, v, id) in &self.editor.selection {
            let Some(event) =
                picture.score.staves.get(*s).and_then(|st| st.voices.get(*v)).and_then(|voice| voice.iter().find(|e| &e.id == id))
            else {
                continue;
            };
            let ids: Vec<String> = match &event.kind {
                Kind::Note { pitches, chord: true } => (0..pitches.len()).map(|i| format!("{id}-p{i}")).collect(),
                _ => vec![id.clone()],
            };
            for item in ids.iter().filter_map(|i| picture.geometry.items.get(i)) {
                let space = picture.geometry.staff_box(item.measure, item.staff).map(|b| b.space).unwrap_or(7.);
                let bounds =
                    Bounds::new(at(item.x - space * 0.35, item.y - space * 0.8), size(px(space * 1.9 * scale), px(space * 1.6 * scale)));
                window.paint_quad(fill(bounds, c.accent.opacity(0.35)).corner_radii(px(3.)));
            }
        }
        // The shadow note: where a click writes, with ledger lines off the staff.
        if let Some((staff, time, diatonic)) = self.shadow
            && self.editor.caret.is_some()
            && let Some((x, staff_box)) = picture.geometry.x_at(&picture.score, staff, time)
        {
            let clef = self.editor.clef_at(staff, time);
            let y = Geometry::y_of(&staff_box, clef, diatonic);
            let space = staff_box.space;
            let head = Bounds::new(at(x, y - space * 0.5), size(px(space * 1.3 * scale), px(space * scale)));
            window.paint_quad(fill(head, c.accent.opacity(0.55)).corner_radii(px(space * 0.5 * scale)));
            let mut ledger = |line_y: f32| {
                let bounds = Bounds::new(at(x - space * 0.4, line_y), size(px(space * 2.1 * scale), px(1.2)));
                window.paint_quad(fill(bounds, c.accent.opacity(0.55)));
            };
            let mut line = staff_box.top - space;
            while line >= y - 0.5 {
                ledger(line);
                line -= space;
            }
            let mut line = staff_box.bottom() + space;
            while line <= y + 0.5 {
                ledger(line);
                line += space;
            }
        }
        // The caret: a line across its staff, in the accent.
        if let Some(caret) = self.editor.caret
            && let Some((x, staff)) = picture.geometry.x_at(&picture.score, caret.staff, caret.time)
        {
            let top = at(x - 1., staff.top - staff.space * 1.5);
            let height = staff.space * 7. * scale;
            window.paint_quad(fill(Bounds::new(top, size(px(2.), px(height))), c.accent));
        }
        // The playhead: a line through every staff.
        if let Some(time) = self.playhead {
            for staff in 0..picture.score.staves.len() {
                if let Some((x, staff_box)) = picture.geometry.x_at(&picture.score, staff, time) {
                    let top = at(x, staff_box.top - staff_box.space);
                    window.paint_quad(fill(Bounds::new(top, size(px(2.), px(staff_box.space * 6. * scale))), c.success));
                }
            }
        }
    }
}

impl Render for ScoreEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for image in self.retired.drain(..) {
            let _ = window.drop_image(image);
        }
        let c = ui::colors(cx).clone();
        // The music or its Source text has the keys.
        let focused = self.focus.contains_focused(window, cx);
        self.draw_if_stale(c.foreground, cx);
        // The Source text follows changes made in the music, unless it's
        // being typed in.
        if let Some(view) = &mut self.source_view
            && view.stale
            && !view.text.read(cx).focus_handle(cx).is_focused(window)
        {
            view.stale = false;
            let text = score::write::write(&self.editor.score);
            view.text.update(cx, |state, cx| state.set_value(text, window, cx));
        }
        let entity = cx.entity();
        let height = self.picture.as_ref().map(|p| p.natural.1 * self.scale(p)).unwrap_or(90.);
        let show_toolbar = match self.preset {
            Preset::Applet => true,
            Preset::Embed => focused || self.editor.caret.is_some() || self.error.is_some() || self.instruments.is_some(),
        };
        let music = canvas(
            {
                let entity = entity.clone();
                move |bounds, _, cx| {
                    // The width the music has; a new one engraves again.
                    entity.update(cx, |this, cx| {
                        this.area = bounds;
                        let width = f32::from(bounds.size.width);
                        if (engrave_width(width) - engrave_width(this.width)).abs() > 0.5 || this.width <= 0. {
                            this.width = width;
                            cx.notify();
                        }
                    });
                }
            },
            {
                let entity = entity.clone();
                move |bounds, _, window, cx| {
                    let this = entity.read(cx);
                    let Some(picture) = &this.picture else { return };
                    let scale = this.scale(picture);
                    let shown = Bounds::new(bounds.origin, size(px(picture.natural.0 * scale), px(picture.natural.1 * scale)));
                    let _ = window.paint_image(shown, shown, Corners::default(), picture.image.clone(), 0, false);
                    this.paint_overlays(picture, bounds.origin, scale, window, cx);
                }
            },
        )
        .w_full()
        .h(px(height));
        let error = self.error.clone();
        let popover = self.popover.clone();
        div()
            .id("score-editor")
            .key_context("ScoreEditor VimText")
            .track_focus(&self.focus)
            .w_full()
            .flex()
            .flex_col()
            .relative()
            // Clicks are the music's (a note embedding it doesn't move its
            // caret); the wheel still scrolls what holds it.
            .block_mouse_except_scroll()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                }),
            )
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.hovered = *hovered;
                cx.notify();
            }))
            .when(self.preset == Preset::Embed, |this| {
                // A frame while focused, so it's clear the keys go to the music.
                this.rounded(px(6.)).border_1().border_color(if focused {
                    c.ring
                } else if self.hovered {
                    c.border
                } else {
                    transparent_black()
                })
            })
            .when(show_toolbar, |this| this.child(self.toolbar(cx)))
            .when_some(error.filter(|_| self.source_view.is_none()), |this, error| {
                this.child(
                    div()
                        .p_2()
                        .text_style(ui::Type::Small)
                        .text_color(c.danger)
                        .child(format!("This music can't be read: {error}. Edit the LilyPond (</>) to fix it.")),
                )
            })
            .when_some(self.source_view.as_ref().map(|v| (v.text.clone(), v.error.clone())), |this, (text, problem)| {
                this.child(
                    div()
                        .px_1()
                        .pb_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .font_family(ui::MONO)
                        .child(ui::TextArea::new(&text).invalid(problem.is_some()))
                        .child(
                            div()
                                .text_style(ui::Type::Caption)
                                .font_family(ui::FONT)
                                .text_color(if problem.is_some() { c.danger } else { c.muted_foreground })
                                .child(problem.unwrap_or_else(|| {
                                    "LilyPond (the subset in docs/sheet-music.md); the music follows as you type".into()
                                })),
                        ),
                )
            })
            .child(
                div()
                    .id("score-music")
                    .w_full()
                    .cursor(if self.editor.caret.is_some() { CursorStyle::Crosshair } else { CursorStyle::Arrow })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| this.mouse_down(event, window, cx)),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.mouse_move(event, cx)))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !*hovered && this.shadow.take().is_some() {
                            cx.notify();
                        }
                    }))
                    // A file that can't be read shows why, not an empty bar.
                    .when(self.error.is_none(), |this| this.child(music)),
            )
            .children(self.render_instruments(cx))
            .when_some(popover, |this, (kind, text, message)| {
                this.child(
                    ui::floating_surface(&c)
                        .absolute()
                        .top(px(4.))
                        .left(px(4.))
                        .p_2()
                        .w(px(300.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(kind.label()))
                        .child(div().px_2().py_1().rounded(px(4.)).border_1().border_color(c.input).child(format!("{text}▏")))
                        .when_some(message, |this, message| {
                            this.child(div().text_style(ui::Type::Caption).text_color(c.danger).child(message))
                        }),
                )
            })
    }
}

/// The sound libraries installed (none off macOS).
fn installed() -> score::perform::Library {
    #[cfg(target_os = "macos")]
    return score::playback::installed();
    #[cfg(not(target_os = "macos"))]
    score::perform::Library::default()
}

/// Whether a sound's library is installed.
fn available(sound: score::perform::Sound, installed: score::perform::Library) -> bool {
    use score::perform::Sound;
    match sound {
        Sound::BuiltIn => true,
        Sound::Ivory => installed.ivory,
        Sound::Bbc(..) => installed.bbc,
        Sound::Pigments(_) => installed.pigments,
    }
}
