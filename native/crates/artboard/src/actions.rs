//! One registry of board actions (`src/artboard/actions.ts`), after PureRef's
//! architecture: the keyboard, the context and main menus, the command
//! palette and the shortcuts dialog all read these records, so an action
//! can't be missing from any of them.

use crate::editor::{ArtboardEditor, Request, Tool};
use crate::layout::{NormalizeRule, Side, SortKind};

/// Where key bindings apply (`Mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Board,
    Crop,
    Draw,
    Slideshow,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Board => "board",
            Mode::Crop => "crop",
            Mode::Draw => "draw",
            Mode::Slideshow => "slideshow",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grid {
    None,
    Lines,
    Dots,
}

/// What enabling and check tests read (`ActionState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActionState {
    pub selection: usize,
    pub images: usize,
    pub notes: usize,
    pub groups: usize,
    pub locked: usize,
    pub cropped: usize,
    pub empty: bool,
    pub readonly: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub mode: Mode,
    pub grid: Grid,
    pub grid_snap: bool,
    pub item_snap: bool,
    pub canvas_gray: bool,
    pub on_top: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Edit,
    Select,
    Create,
    Image,
    Arrange,
    Align,
    Normalize,
    View,
    Window,
}

impl Category {
    pub const ALL: [Category; 9] = [
        Category::Edit,
        Category::Select,
        Category::Create,
        Category::Image,
        Category::Arrange,
        Category::Align,
        Category::Normalize,
        Category::View,
        Category::Window,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Edit => "Edit",
            Category::Select => "Select",
            Category::Create => "Create",
            Category::Image => "Image",
            Category::Arrange => "Arrange",
            Category::Align => "Align",
            Category::Normalize => "Normalize",
            Category::View => "View",
            Category::Window => "Window",
        }
    }
}

/// A board action (`BoardAction`). `keys` use the registry's notation
/// (`Mod+Alt+Shift+Code`, Mod is ⌘ on macOS, Ctrl elsewhere); the first is
/// shown. `modes` default to the board and draw modes; `edits` actions are
/// unavailable in View only.
pub struct Action {
    pub id: &'static str,
    pub label: &'static str,
    pub category: Category,
    pub description: Option<&'static str>,
    pub keys: &'static [&'static str],
    pub modes: &'static [Mode],
    pub edits: bool,
    pub enabled: Option<fn(&ActionState) -> bool>,
    pub checked: Option<fn(&ActionState) -> bool>,
    pub run: fn(&mut ArtboardEditor),
}

const BOARD_DRAW: &[Mode] = &[Mode::Board, Mode::Draw];
const EDITING: &[Mode] = &[Mode::Board, Mode::Draw, Mode::Crop];
const ALL_MODES: &[Mode] = &[Mode::Board, Mode::Draw, Mode::Crop, Mode::Slideshow];

fn selected(s: &ActionState) -> bool {
    s.selection > 0
}
fn several(s: &ActionState) -> bool {
    s.selection != 1 || s.groups == 1
}
fn has_images(s: &ActionState) -> bool {
    s.images > 0
}
fn not_empty(s: &ActionState) -> bool {
    !s.empty
}

macro_rules! action {
    ($id:literal, $label:literal, $category:ident, $run:expr $(, $field:ident: $value:expr)* $(,)?) => {
        Action { id: $id, label: $label, category: Category::$category, run: $run, ..Action { $($field: $value,)* ..BASE } }
    };
}

const BASE: Action = Action {
    id: "",
    label: "",
    category: Category::Edit,
    description: None,
    keys: &[],
    modes: BOARD_DRAW,
    edits: false,
    enabled: None,
    checked: None,
    run: |_| {},
};

/// `boardActions`, in Electron's order.
pub static ACTIONS: &[Action] = &[
    // Edit
    action!("undo", "Undo", Edit, |e| e.undo(), keys: &["Mod+KeyZ"], modes: EDITING, edits: true, enabled: Some(|s| s.can_undo)),
    action!("redo", "Redo", Edit, |e| e.redo(), keys: &["Mod+Shift+KeyZ", "Mod+KeyY"], modes: EDITING, edits: true, enabled: Some(|s| s.can_redo)),
    action!("cut", "Cut", Edit, |e| e.cut(), keys: &["Mod+KeyX"], edits: true, enabled: Some(selected)),
    action!("copy", "Copy", Edit, |e| e.copy(), keys: &["Mod+KeyC"], enabled: Some(selected)),
    action!("duplicate", "Duplicate", Edit, |e| e.duplicate(), keys: &["Mod+KeyD"], edits: true, enabled: Some(selected)),
    action!("delete", "Delete", Edit, |e| e.delete_selection(), keys: &["Backspace", "Delete"], edits: true, enabled: Some(selected)),
    action!("edit-note", "Edit note", Edit, |e| e.edit_selected_note(), keys: &["Enter"], edits: true, enabled: Some(|s| s.notes == 1 && s.selection == 1)),
    // Select
    action!("select-all", "Select all", Select, |e| e.select_all(), keys: &["Mod+KeyA"], enabled: Some(not_empty)),
    action!("clear-selection", "Clear selection", Select, |e| e.clear_selection(), keys: &["Escape"], modes: &[Mode::Board], enabled: Some(selected)),
    action!("group", "Group", Select, |e| e.group(), keys: &["Mod+KeyG"], edits: true, enabled: Some(|s| s.selection > 1)),
    action!("ungroup", "Ungroup", Select, |e| e.ungroup(), keys: &["Mod+Shift+KeyG"], edits: true, enabled: Some(|s| s.groups > 0)),
    action!("lock", "Lock or unlock", Select, |e| e.toggle_lock(), description: Some("Locked items can’t be picked on the canvas; Unlock all frees them."), keys: &["Alt+KeyL"], edits: true, enabled: Some(selected)),
    action!("unlock-all", "Unlock all", Select, |e| e.unlock_all(), edits: true),
    action!("front", "Bring to front", Select, |e| e.reorder(true), keys: &["ArrowUp", "Shift+BracketRight"], edits: true, enabled: Some(selected)),
    action!("back", "Send to back", Select, |e| e.reorder(false), keys: &["ArrowDown", "Shift+BracketLeft"], edits: true, enabled: Some(selected)),
    // Create
    action!("note", "Add note", Create, |e| e.add_note(None), keys: &["KeyN"], edits: true),
    action!("draw", "Draw", Create, |e| { let next = if matches!(e.tool(), Tool::Draw | Tool::Eraser) { Tool::Select } else { Tool::Draw }; e.set_tool(next) },
        description: Some("Freehand ink. ⌘ while drawing erases whole strokes."), keys: &["KeyB"], modes: BOARD_DRAW, edits: true, checked: Some(|s| s.mode == Mode::Draw)),
    action!("eraser", "Eraser", Create, |e| e.set_tool(Tool::Eraser), keys: &["KeyE"], modes: &[Mode::Draw], edits: true),
    action!("exit-draw", "Finish drawing", Create, |e| e.set_tool(Tool::Select), keys: &["Escape"], modes: &[Mode::Draw]),
    action!("insert-images", "Insert images…", Create, |e| e.request(Request::InsertImages), keys: &["Mod+KeyI"], edits: true),
    // Image
    action!("crop", "Crop image", Image, |e| e.toggle_crop_mode(None), description: Some("Adjust the crop with handles; drag inside to pan the picture. Hold C and drag to crop a region directly."),
        keys: &["Mod+Shift+Alt+KeyC"], modes: &[Mode::Board, Mode::Crop], edits: true, enabled: Some(|s| s.mode == Mode::Crop || (s.images == 1 && s.selection == 1)), checked: Some(|s| s.mode == Mode::Crop)),
    action!("finish-crop", "Finish cropping", Image, |e| e.toggle_crop_mode(Some(false)), keys: &["Escape", "Enter"], modes: &[Mode::Crop]),
    action!("reset-crop", "Reset crop", Image, |e| e.reset_crop(), keys: &["Mod+Shift+KeyC"], modes: &[Mode::Board, Mode::Crop], edits: true, enabled: Some(|s| s.cropped > 0)),
    action!("grayscale", "Grayscale", Image, |e| e.toggle_image_flag(false), keys: &["Alt+KeyG"], edits: true, enabled: Some(has_images)),
    action!("pixelated", "Pixelated sampling", Image, |e| e.toggle_image_flag(true), description: Some("Nearest-neighbour sampling, for pixel art."), keys: &["Alt+KeyT"], edits: true, enabled: Some(has_images)),
    action!("flip-x", "Flip horizontally", Image, |e| e.flip(true), keys: &["Shift+Alt+KeyH"], edits: true, enabled: Some(selected)),
    action!("flip-y", "Flip vertically", Image, |e| e.flip(false), keys: &["Shift+Alt+KeyV"], edits: true, enabled: Some(selected)),
    action!("reset-transform", "Reset transform", Image, |e| e.reset_transform(), description: Some("Natural size, upright and unmirrored, in place."), keys: &["Shift+Alt+KeyR"], edits: true, enabled: Some(not_empty)),
    action!("open-source", "Reveal image in Files", Image, |e| e.reveal_image(), keys: &["Mod+Shift+KeyO"], enabled: Some(|s| s.images == 1)),
    // Arrange
    action!("arrange-optimal", "Arrange optimally", Arrange, |e| e.arrange_optimal(), description: Some("Pack the selection, or everything, tightly in the shape of the view."), keys: &["Mod+Ctrl+KeyP"], edits: true, enabled: Some(several)),
    action!("arrange-name", "Arrange by name", Arrange, |e| e.arrange_sorted(SortKind::Name), description: Some("Repeat to reverse the order."), keys: &["Mod+Alt+KeyN"], edits: true, enabled: Some(several)),
    action!("arrange-order", "Arrange by order", Arrange, |e| e.arrange_sorted(SortKind::Order), description: Some("By stacking order. Repeat to reverse."), keys: &["Mod+Alt+KeyO"], edits: true, enabled: Some(several)),
    action!("arrange-added", "Arrange by time added", Arrange, |e| e.arrange_sorted(SortKind::Added), description: Some("Repeat to reverse the order."), keys: &["Mod+Alt+KeyA"], edits: true, enabled: Some(several)),
    action!("arrange-random", "Arrange randomly", Arrange, |e| e.arrange_sorted(SortKind::Random), keys: &["Mod+Alt+KeyR"], edits: true, enabled: Some(several)),
    action!("pack-fit", "Pack all and fit", Arrange, |e| e.pack_and_fit(), description: Some("Arrange optimally, then fit the view to the board."), keys: &["Mod+Alt+KeyP"], edits: true, enabled: Some(not_empty)),
    action!("stack", "Stack", Arrange, |e| e.stack(), description: Some("Pile the selection on its centre."), keys: &["Mod+Alt+KeyS"], edits: true, enabled: Some(several)),
    // Align
    action!("align-left", "Push left", Align, |e| e.align(Side::Left), description: Some("Slide items left until they meet the edge or each other."), keys: &["Mod+ArrowLeft"], edits: true, enabled: Some(several)),
    action!("align-right", "Push right", Align, |e| e.align(Side::Right), keys: &["Mod+ArrowRight"], edits: true, enabled: Some(several)),
    action!("align-top", "Push up", Align, |e| e.align(Side::Top), keys: &["Mod+ArrowUp"], edits: true, enabled: Some(several)),
    action!("align-bottom", "Push down", Align, |e| e.align(Side::Bottom), keys: &["Mod+ArrowDown"], edits: true, enabled: Some(several)),
    action!("distribute-x", "Row", Align, |e| e.distribute(true), description: Some("Line up in a row with even gaps."), keys: &["Mod+Shift+Alt+ArrowUp"], edits: true, enabled: Some(several)),
    action!("distribute-y", "Column", Align, |e| e.distribute(false), description: Some("Line up in a column with even gaps."), keys: &["Mod+Shift+Alt+ArrowDown"], edits: true, enabled: Some(several)),
    // Normalize
    action!("normalize-height", "Same height", Normalize, |e| e.normalize(NormalizeRule::Height), keys: &["Mod+Alt+ArrowLeft"], edits: true, enabled: Some(several)),
    action!("normalize-width", "Same width", Normalize, |e| e.normalize(NormalizeRule::Width), keys: &["Mod+Alt+ArrowRight"], edits: true, enabled: Some(several)),
    action!("normalize-size", "Same size", Normalize, |e| e.normalize(NormalizeRule::Size), description: Some("Longest sides match."), keys: &["Mod+Alt+ArrowUp"], edits: true, enabled: Some(several)),
    action!("normalize-scale", "Same scale", Normalize, |e| e.normalize(NormalizeRule::Scale), keys: &["Mod+Alt+ArrowDown"], edits: true, enabled: Some(several)),
    action!("normalize-area", "Same area", Normalize, |e| e.normalize(NormalizeRule::Area), edits: true, enabled: Some(several)),
    // View
    action!("focus", "Focus selection", View, |e| e.focus_selection(), description: Some("Zoom to the selection, or everything. Repeat to go back."), keys: &["Space", "Shift+Digit2"], modes: EDITING, enabled: Some(not_empty)),
    action!("fit", "Fit everything", View, |e| e.fit_all(true), keys: &["Shift+Digit1"], modes: EDITING, enabled: Some(not_empty)),
    action!("next-image", "Next image", View, |e| e.step_image(1), keys: &["ArrowRight"], modes: &[Mode::Board, Mode::Slideshow], enabled: Some(not_empty)),
    action!("previous-image", "Previous image", View, |e| e.step_image(-1), keys: &["ArrowLeft"], modes: &[Mode::Board, Mode::Slideshow], enabled: Some(not_empty)),
    action!("zoom-in", "Zoom in", View, |e| e.zoom_by(1.1), keys: &["Mod+Equal"], modes: ALL_MODES),
    action!("zoom-out", "Zoom out", View, |e| e.zoom_by(1. / 1.1), keys: &["Mod+Minus"], modes: ALL_MODES),
    action!("zoom-reset", "Zoom to 100%", View, |e| e.reset_zoom(), keys: &["Mod+Digit0", "Shift+Digit0"], modes: EDITING),
    action!("slideshow", "Slideshow", View, |e| e.toggle_slideshow(None), description: Some("Show the selected images, or all of them, one at a time."), keys: &["Alt+KeyS"], modes: &[Mode::Board, Mode::Slideshow],
        enabled: Some(|s| s.mode == Mode::Slideshow || !s.empty), checked: Some(|s| s.mode == Mode::Slideshow)),
    action!("slideshow-pause", "Pause or play slideshow", View, |e| e.pause_slideshow(), keys: &["Space"], modes: &[Mode::Slideshow]),
    action!("slideshow-stop", "Stop slideshow", View, |e| e.toggle_slideshow(Some(false)), keys: &["Escape"], modes: &[Mode::Slideshow]),
    action!("grid", "Show grid", View, |e| e.toggle_grid(), description: Some("Lines grid with snapping. Change the style in the menu."), keys: &["KeyG"], checked: Some(|s| s.grid != Grid::None)),
    action!("grid-snap", "Snap to grid", View, |e| { let mut p = e.preferences().clone(); p.grid_snap = !p.grid_snap; e.set_preferences(p) }, checked: Some(|s| s.grid_snap)),
    action!("item-snap", "Always snap to items", View, |e| { let mut p = e.preferences().clone(); p.item_snap = !p.item_snap; e.set_preferences(p) }, description: Some("Otherwise hold ⇧ and Space while dragging."), checked: Some(|s| s.item_snap)),
    action!("canvas-gray", "Grayscale view", View, |e| { let mut p = e.preferences().clone(); p.canvas_gray = !p.canvas_gray; e.set_preferences(p) }, description: Some("Show the whole board in grayscale, to judge values."), keys: &["Mod+Alt+KeyG"], modes: ALL_MODES, checked: Some(|s| s.canvas_gray)),
    action!("palette", "Command palette", View, |e| e.request(Request::OpenPalette), keys: &["Mod+Shift+KeyP"], modes: EDITING),
    action!("shortcuts", "Keyboard shortcuts", View, |e| e.request(Request::OpenShortcuts), keys: &["Shift+Slash"], modes: EDITING),
    action!("copy-png", "Copy as PNG", View, |e| e.request(Request::ExportPng { copy: true }), description: Some("The selection, or the whole board."), enabled: Some(not_empty)),
    action!("export-png", "Export as PNG…", View, |e| e.request(Request::ExportPng { copy: false }), enabled: Some(not_empty)),
    // Window
    action!("on-top", "Keep window on top", Window, |e| e.request(Request::AlwaysOnTop), description: Some("Float Notolibra above other apps, for tracing and reference."), keys: &["Mod+Shift+KeyA"], modes: ALL_MODES, checked: Some(|s| s.on_top)),
    action!("window-more-opaque", "Window more opaque", Window, |e| e.request(Request::WindowOpacity(0.05)), keys: &["Mod+Shift+Equal"], modes: ALL_MODES),
    action!("window-less-opaque", "Window more transparent", Window, |e| e.request(Request::WindowOpacity(-0.05)), keys: &["Mod+Shift+Minus"], modes: ALL_MODES),
];

/// `actionById`.
pub fn action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

/// Actions the menus and palette leave out (they belong to a mode's own controls).
pub const MODE_ONLY: &[&str] = &["exit-draw", "finish-crop", "slideshow-pause", "slideshow-stop", "eraser"];

/// `gestureHelp`: drag gestures, shown in the shortcuts dialog.
pub const GESTURE_HELP: &[(&str, &str)] = &[
    ("Move", "Drag"),
    ("Move along one axis", "⇧ drag"),
    ("Snap to neighbours", "⇧ Space drag"),
    ("Rotate", "⌘ drag"),
    ("Rotate in 45° steps", "⇧⌘ drag"),
    ("Scale", "⌘⌥ drag"),
    ("Flip", "⇧⌥ drag"),
    ("Change opacity", "⇧⌘⌥ drag left or right"),
    ("Pan", "⌥ drag, Space drag, middle drag or two fingers"),
    ("Zoom", "Z drag, pinch or ⌘ scroll"),
    ("Crop a region", "C drag"),
    ("Pan inside the crop", "V drag"),
    ("Zoom inside the crop", "⇧V drag"),
    ("Colour under the pointer", "Hold S (click copies)"),
    ("Image pixel coordinates", "Hold D"),
    ("Scale from the centre", "⌥ on a handle"),
    ("Scale each item in place", "⇧⌥ on a handle"),
    ("Rotate", "Drag just outside a corner (⇧ for 45°)"),
    ("Focus an image", "Double-click"),
];

/// A key press as the registry matches it (`KeyInput`): `code` is
/// `KeyboardEvent.code` (`KeyZ`, `Digit1`, `Space`, `ArrowLeft`, …).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyInput {
    pub code: String,
    pub meta: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub repeat: bool,
}

impl KeyInput {
    pub fn new(code: &str) -> Self {
        KeyInput { code: code.to_owned(), ..Default::default() }
    }
    /// Whether this is a modifier key itself (`event.key` Shift, Alt, Meta, Control).
    pub fn is_modifier(&self) -> bool {
        matches!(
            self.code.as_str(),
            "ShiftLeft"
                | "ShiftRight"
                | "AltLeft"
                | "AltRight"
                | "MetaLeft"
                | "MetaRight"
                | "ControlLeft"
                | "ControlRight"
                | "Shift"
                | "Alt"
                | "Meta"
                | "Control"
        )
    }
}

/// `bindingOf`: the binding string for a key event.
pub fn binding_of(event: &KeyInput, mac: bool) -> String {
    let modifier = if mac { event.meta } else { event.ctrl };
    let mut parts = Vec::new();
    if modifier {
        parts.push("Mod");
    }
    if mac && event.ctrl {
        parts.push("Ctrl");
    }
    if event.shift {
        parts.push("Shift");
    }
    if event.alt {
        parts.push("Alt");
    }
    parts.push(&event.code);
    parts.join("+")
}

/// `canonical`: Mod, Ctrl, Shift, Alt, code, so bindings compare as strings.
pub fn canonical(binding: &str) -> String {
    let parts: Vec<&str> = binding.split('+').collect();
    let code = parts.last().copied().unwrap_or("");
    let mut out: Vec<&str> = ["Mod", "Ctrl", "Shift", "Alt"].into_iter().filter(|p| parts.contains(p)).collect();
    out.push(code);
    out.join("+")
}

fn key_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "ArrowUp" => "↑",
        "ArrowDown" => "↓",
        "ArrowLeft" => "←",
        "ArrowRight" => "→",
        "Backspace" => "⌫",
        "Delete" => "⌦",
        "Escape" => "Esc",
        "Enter" => "↩",
        "Space" => "Space",
        "Equal" => "=",
        "Minus" => "−",
        "Slash" => "/",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Comma" => ",",
        "Period" => ".",
        _ => return None,
    })
}

/// `formatBinding`: `Mod+Shift+KeyP` → `⇧⌘P` on macOS, `Ctrl+Shift+P` elsewhere.
pub fn format_binding(binding: &str, mac: bool) -> String {
    let parts: Vec<&str> = binding.split('+').collect();
    let code = parts.last().copied().unwrap_or("");
    let has = |p: &str| parts.contains(&p);
    if code == "Slash" && has("Shift") {
        return "?".into();
    }
    let key = key_name(code)
        .map(str::to_owned)
        .unwrap_or_else(|| code.strip_prefix("Key").or_else(|| code.strip_prefix("Digit")).unwrap_or(code).to_owned());
    let mods = if mac {
        [("Ctrl", "⌃"), ("Alt", "⌥"), ("Shift", "⇧"), ("Mod", "⌘")].iter().filter(|(p, _)| has(p)).map(|(_, s)| *s).collect::<String>()
    } else {
        [("Mod", "Ctrl+"), ("Shift", "Shift+"), ("Alt", "Alt+")].iter().filter(|(p, _)| has(p)).map(|(_, s)| *s).collect::<String>()
    };
    mods + &key
}

/// The first binding of an action, formatted (what menus show).
pub fn shortcut(action: &Action, mac: bool) -> Option<String> {
    action.keys.first().map(|k| format_binding(k, mac))
}

/// `bindingConflicts`: bindings that two actions share in a mode where both
/// apply; the registry must have none.
pub fn binding_conflicts(actions: &[Action]) -> Vec<String> {
    let mut seen: std::collections::HashMap<String, &str> = std::collections::HashMap::new();
    let mut conflicts = Vec::new();
    for action in actions {
        for key in action.keys {
            for mode in action.modes {
                let slot = format!("{}:{}", mode.as_str(), canonical(key));
                if let Some(other) = seen.get(&slot)
                    && *other != action.id
                {
                    conflicts.push(format!("{slot} ({other}, {})", action.id));
                }
                seen.insert(slot, action.id);
            }
        }
    }
    conflicts
}

/// `actionForKey`: the action a key runs in this mode, if any is bound.
pub fn action_for_key(event: &KeyInput, mode: Mode, mac: bool) -> Option<&'static Action> {
    let binding = canonical(&binding_of(event, mac));
    ACTIONS.iter().find(|a| a.modes.contains(&mode) && a.keys.iter().any(|k| canonical(k) == binding))
}

/// `fuzzyScore`: case-insensitive subsequence match with word-start and run
/// bonuses; matched character positions for highlighting.
pub fn fuzzy_score(query: &str, text: &str) -> Option<(i64, Vec<usize>)> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let lower: Vec<char> = text.to_lowercase().chars().collect();
    if words.is_empty() {
        return Some((1, Vec::new()));
    }
    let (mut score, mut positions) = (0i64, Vec::<usize>::new());
    for word in words {
        let (mut from, mut run, mut first) = (0usize, 0i64, None);
        for character in word.chars() {
            let at = (from..lower.len()).find(|i| lower[*i] == character)?;
            first.get_or_insert(at);
            let word_start = at == 0 || matches!(lower[at - 1], '/' | '_' | '-') || lower[at - 1].is_whitespace();
            run = if positions.last().is_some_and(|p| *p + 1 == at) { run + 1 } else { 0 };
            score += 5 + if word_start { 20 } else { 0 } + run * 20;
            positions.push(at);
            from = at + 1;
        }
        score -= (first.unwrap_or(0) as i64 * 2).min(10);
    }
    Some((score, positions))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: &str, meta: bool, ctrl: bool, shift: bool, alt: bool) -> KeyInput {
        KeyInput { code: code.into(), meta, ctrl, shift, alt, repeat: false }
    }

    #[test]
    fn no_conflicts_and_labelled() {
        assert_eq!(binding_conflicts(ACTIONS), Vec::<String>::new());
        assert!(ACTIONS.iter().all(|a| !a.label.is_empty()));
    }

    #[test]
    fn matches_keys_by_code_and_exact_modifiers() {
        // ⌃⌘P: ⌘P is the app's Commands palette (docs/keymaps.md).
        assert_eq!(action_for_key(&key("KeyP", true, true, false, false), Mode::Board, true).unwrap().id, "arrange-optimal");
        assert!(action_for_key(&key("KeyP", true, false, false, false), Mode::Board, true).is_none());
        assert_eq!(action_for_key(&key("KeyN", true, false, false, true), Mode::Board, true).unwrap().id, "arrange-name");
        assert_eq!(action_for_key(&key("KeyN", false, false, false, false), Mode::Board, true).unwrap().id, "note");
        assert_eq!(action_for_key(&key("Escape", false, false, false, false), Mode::Draw, true).unwrap().id, "exit-draw");
        assert_eq!(action_for_key(&key("Escape", false, false, false, false), Mode::Crop, true).unwrap().id, "finish-crop");
        assert_eq!(canonical("Alt+Shift+KeyH"), "Shift+Alt+KeyH");
        assert_eq!(format_binding("Mod+Shift+KeyP", true), "⇧⌘P");
        assert_eq!(format_binding("Mod+Alt+ArrowLeft", true), "⌥⌘←");
        assert_eq!(format_binding("Shift+Slash", true), "?");
    }

    #[test]
    fn fuzzy_ranks_word_starts() {
        assert!(fuzzy_score("arr opt", "Arrange optimally").is_some());
        assert!(fuzzy_score("xyz", "Arrange optimally").is_none());
        assert!(fuzzy_score("gs", "Grayscale").unwrap().0 < fuzzy_score("gr", "Grayscale").unwrap().0);
    }
}
