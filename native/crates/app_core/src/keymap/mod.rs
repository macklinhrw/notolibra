//! The shortcut registry (docs/keymaps.md): every key the app binds, as
//! data, in one place. Each action has an id in Zed's form
//! (`pane::FocusLeft`), a title, a group, the gpui key context it works in,
//! its keys in both modes (the ⌘ layer and the regular keys), and the keys
//! Vim mode adds. Menus (AppKit reads the keymap), tooltips ([`hint`]), the
//! Commands palette (`crate::tools::commands`) and Settings → Hotkeys read
//! from it, so no shortcut text is typed by hand.
//!
//! - **Defaults** are [`defaults::actions`] (the regular-mode keymap of
//!   docs/research/keymaps.md §5, decided November 3, 2026).
//! - **Modes.** [`Mode::Regular`] binds the [`Layer::Both`] and
//!   [`Layer::Regular`] keys; [`Mode::Vim`] binds [`Layer::Both`] and, once
//!   the Vim layer ships, [`Layer::Vim`] ([`VIM_LAYER_BOUND`]). The mode is
//!   app-wide (`<support>/keyboard.json`), switched in Settings → Hotkeys or
//!   the palette's Toggle Vim mode.
//! - **The user's `keymap.json`** (`<support>/keymap.json`, Zed's shape) is
//!   bound after the defaults, so it wins over them; read at launch and by
//!   Reload keymap ([`user`]).
//! - **Precedence** is gpui's (Zed's): the deeper context wins, then the
//!   later binding. Bindings without a context are bound first, so a
//!   binding in the focused view's own context beats a context-less one.
//!   [`Release`]s give a key back to a view that reads it itself (the
//!   Artboard's PureRef keys).
//!
//! Bindings made outside this registry (gpui-component's own) are kept as
//! they are when the keymap is installed again. `build.rs` stops the build
//! if a `KeyBinding::new` appears anywhere else in the app's source
//! (`design_debt_rules.rs`).

pub mod defaults;
pub mod display;
pub mod keys;
pub mod user;

use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

actions!(keymap, [ReloadKeymap, ToggleVimMode, OpenKeymapFile, KeysHere]);

/// Whether the keys recorded for Vim mode are bound. On since stage 3a
/// (November 3, 2026): Vim mode's keys go to the app's Vim layer
/// (`crate::vim_layer`), which scopes them to normal-mode focus, and
/// `.regular(..)` keys are dropped in Vim mode (Space becomes the leader).
pub const VIM_LAYER_BOUND: bool = true;

/// The keymap's two modes (docs/research/keymaps.md).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// No modes: macOS conventions.
    #[default]
    Regular,
    /// Modal: normal, insert and visual, with a leader key.
    Vim,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::Regular, Mode::Vim];

    pub fn id(self) -> &'static str {
        match self {
            Mode::Regular => "regular",
            Mode::Vim => "vim",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Regular => "Regular",
            Mode::Vim => "Vim",
        }
    }

    pub fn from_id(id: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.id() == id)
    }
}

/// Which modes a key is bound in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// Both modes: the ⌘ layer, and regular keys Vim mode keeps.
    Both,
    /// Regular mode only (a key Vim mode gives to something else).
    Regular,
    /// Vim mode only: its additions (letters, ⌃W, the leader).
    Vim,
    /// Shown in both modes and never bound: a key a view reads in its own
    /// handler (the Artboard's and the Drawing's, `display`).
    Display,
}

impl Layer {
    /// Bound when `mode` is on. Until the Vim layer binds
    /// ([`VIM_LAYER_BOUND`]), Vim mode keeps the regular keys it will give
    /// to the leader (Space in Files and readers), so none goes dead.
    pub fn bound_in(self, mode: Mode) -> bool {
        match self {
            Layer::Both => true,
            Layer::Regular => mode == Mode::Regular || !VIM_LAYER_BOUND,
            Layer::Vim => mode == Mode::Vim && VIM_LAYER_BOUND,
            Layer::Display => false,
        }
    }

    /// Listed for `mode` (Hotkeys shows Vim's recorded keys before they bind).
    pub fn listed_in(self, mode: Mode) -> bool {
        match self {
            Layer::Both => true,
            Layer::Regular => mode == Mode::Regular,
            Layer::Vim => mode == Mode::Vim,
            Layer::Display => true,
        }
    }
}

/// Settings → Hotkeys' sections, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    App,
    Palette,
    Workspace,
    Panes,
    Tabs,
    Navigation,
    Audio,
    Notes,
    NoteText,
    Code,
    Notebook,
    Terminal,
    Chat,
    Browser,
    Pdf,
    Books,
    Files,
    Outline,
    Calendar,
    Graph,
    Tasks,
    Launcher,
    Learn,
    Artboard,
    Drawing,
    Library,
    Dialogs,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::App => "App",
            Group::Palette => "Search and commands",
            Group::Workspace => "Workspaces and notes",
            Group::Panes => "Panes",
            Group::Tabs => "Tabs",
            Group::Navigation => "History",
            Group::Audio => "Audio",
            Group::Notes => "Notes",
            Group::NoteText => "Note text",
            Group::Code => "Code",
            Group::Notebook => "Notebooks",
            Group::Terminal => "Terminal",
            Group::Chat => "Chat",
            Group::Browser => "Web pages",
            Group::Pdf => "PDF",
            Group::Books => "Books",
            Group::Files => "Files",
            Group::Outline => "Outline",
            Group::Calendar => "Calendar",
            Group::Graph => "Graph",
            Group::Tasks => "Tasks",
            Group::Launcher => "Applets launcher",
            Group::Learn => "Learn",
            Group::Artboard => "Artboard",
            Group::Drawing => "Drawing",
            Group::Library => "Library",
            Group::Dialogs => "Dialogs",
        }
    }
}

/// One key for an action, in a context and layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Bind {
    /// gpui's keystrokes (`cmd-shift-k`, a sequence `ctrl-w h`).
    pub keys: &'static str,
    /// A gpui context predicate (`PaneWorkspace`, `LearnPane > NotolibraEditor`);
    /// `None` binds it for the whole window.
    pub context: Option<&'static str>,
    pub layer: Layer,
}

/// A registry entry.
#[derive(Clone, Debug)]
pub struct Action {
    /// The id the palette, Hotkeys and `keymap.json` use (`pane::SplitRight`).
    pub id: &'static str,
    /// The gpui action it dispatches (`pane_workspace::SplitRight`).
    pub action: &'static str,
    pub title: &'static str,
    pub group: Group,
    /// Where it works (its keys' default context).
    pub context: Option<&'static str>,
    pub binds: Vec<Bind>,
    /// Listed in the Commands palette (cursor motions and keys handed to a
    /// page or shell aren't).
    pub palette: bool,
}

impl Action {
    /// Keys in both modes, in the action's context. The first is the one
    /// tooltips and the palette show.
    pub fn keys(mut self, keys: &[&'static str]) -> Self {
        let context = self.context;
        self.binds.extend(keys.iter().map(|&keys| Bind { keys, context, layer: Layer::Both }));
        self
    }

    /// Keys in both modes in another context (the same action in a find bar).
    pub fn also(mut self, context: Option<&'static str>, keys: &[&'static str]) -> Self {
        self.binds.extend(keys.iter().map(|&keys| Bind { keys, context, layer: Layer::Both }));
        self
    }

    /// Keys in regular mode only.
    pub fn regular(mut self, keys: &[&'static str]) -> Self {
        let context = self.context;
        self.binds.extend(keys.iter().map(|&keys| Bind { keys, context, layer: Layer::Regular }));
        self
    }

    /// Keys in regular mode only, in a context of their own (a notebook's
    /// command-mode `i i` for an action that also works in its cells).
    pub fn regular_in(mut self, context: &'static str, keys: &[&'static str]) -> Self {
        self.binds.extend(keys.iter().map(|&keys| Bind { keys, context: Some(context), layer: Layer::Regular }));
        self
    }

    /// Keys Vim mode adds, in the action's context (`<leader>` is written
    /// `space`). Recorded now; bound with [`VIM_LAYER_BOUND`].
    pub fn vim(mut self, keys: &[&'static str]) -> Self {
        let context = self.context;
        self.binds.extend(keys.iter().map(|&keys| Bind { keys, context, layer: Layer::Vim }));
        self
    }

    /// Keys Vim mode adds in a context of their own (a `vim_mode == normal`
    /// predicate, say).
    pub fn vim_in(mut self, context: &'static str, keys: &[&'static str]) -> Self {
        self.binds.extend(keys.iter().map(|&keys| Bind { keys, context: Some(context), layer: Layer::Vim }));
        self
    }

    /// Left out of the Commands palette.
    pub fn quiet(mut self) -> Self {
        self.palette = false;
        self
    }

    /// A key its view reads itself, listed and never bound
    /// ([`Layer::Display`]).
    pub fn display_only(&self) -> bool {
        self.action.is_empty()
    }
}

/// A new entry: no keys yet.
pub fn action(id: &'static str, action: &'static str, title: &'static str, group: Group, context: Option<&'static str>) -> Action {
    Action { id, action, title, group, context, binds: Vec::new(), palette: true }
}

/// A key given back to a view that reads it in its own key handler: a
/// `NoAction` binding in its context, so bindings of shallower contexts
/// (the workspace's) don't take it first.
#[derive(Clone, Debug)]
pub struct Release {
    pub context: &'static str,
    pub keys: &'static [&'static str],
    pub why: &'static str,
}

/// The defaults.
pub struct Registry {
    pub actions: Vec<Action>,
    pub releases: Vec<Release>,
}

impl Registry {
    pub fn defaults() -> Registry {
        let mut actions = defaults::actions();
        actions.extend(display::entries());
        Registry { actions, releases: defaults::releases() }
    }

    pub fn get(&self, id: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.id == id)
    }

    /// Every id, for error messages and the docs.
    pub fn ids(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.actions.iter().map(|a| a.id)
    }
}

/// One binding to make: what [`plan`] returns.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub keys: String,
    /// The gpui action's name; `None` unbinds (`NoAction`).
    pub action: Option<String>,
    pub context: Option<String>,
    /// The registry id, for the defaults and the user's bindings of them.
    pub id: Option<&'static str>,
    pub from_user: bool,
    /// Bound by the app's Vim layer (`crate::vim_layer`) rather than gpui:
    /// the defaults' Vim keys, and `"mode": "vim"` sections' keys without ⌘.
    /// The layer gives them only to normal-mode focus.
    pub vim_layer: bool,
}

/// The bindings for `mode`, in the order they're bound: the defaults'
/// context-less ones, then the rest in the registry's order, then the
/// releases, then the user's `keymap.json` sections.
pub fn plan(registry: &Registry, mode: Mode, user: &user::UserKeymap) -> Vec<Planned> {
    let mut out = Vec::new();
    for global in [true, false] {
        for action in &registry.actions {
            for bind in action.binds.iter().filter(|b| b.layer.bound_in(mode) && b.context.is_none() == global) {
                out.push(Planned {
                    keys: bind.keys.to_owned(),
                    action: Some(action.action.to_owned()),
                    context: bind.context.map(str::to_owned),
                    id: Some(action.id),
                    from_user: false,
                    vim_layer: bind.layer == Layer::Vim,
                });
            }
        }
    }
    for release in &registry.releases {
        for keys in release.keys {
            out.push(Planned {
                keys: (*keys).to_owned(),
                action: None,
                context: Some(release.context.to_owned()),
                id: None,
                from_user: false,
                vim_layer: false,
            });
        }
    }
    for section in user.sections.iter().filter(|s| s.mode.is_none_or(|m| m == mode)) {
        for (keys, target) in &section.bindings {
            let (action, id) = match target {
                Some(id) => match registry.get(id) {
                    Some(a) => (Some(a.action.to_owned()), Some(a.id)),
                    None => continue,
                },
                None => (None, None),
            };
            // A Vim-mode section's plain keys are the Vim layer's, scoped as
            // the defaults' are; its ⌘ keys are gpui's, as in both modes.
            let vim_layer = section.mode == Some(Mode::Vim)
                && !keys::normalize(keys).split(' ').any(|s| s.split('-').rev().skip(1).any(|m| m == "cmd"));
            out.push(Planned { keys: keys.clone(), action, context: section.context.clone(), id, from_user: true, vim_layer });
        }
    }
    out
}

/// Each id's keys as bound in a plan, in order (user bindings first), less
/// those a later binding in the same context takes over or a `null` unbinds.
pub fn shown(plan: &[Planned]) -> HashMap<&'static str, Vec<String>> {
    // The last binding of each (keys, context) wins; a context-less `null`
    // unbinds the keys everywhere.
    let mut winner: HashMap<(String, Option<String>), usize> = HashMap::new();
    let mut unbound_everywhere: HashSet<String> = HashSet::new();
    for (index, p) in plan.iter().enumerate() {
        let keys = keys::normalize(&p.keys);
        if p.action.is_none() && p.context.is_none() && p.from_user {
            unbound_everywhere.insert(keys.clone());
        }
        winner.insert((keys, p.context.clone()), index);
    }
    let mut out: HashMap<&'static str, Vec<String>> = HashMap::new();
    let mut user_first: Vec<(&'static str, String)> = Vec::new();
    for (index, p) in plan.iter().enumerate() {
        let Some(id) = p.id else { continue };
        let keys = keys::normalize(&p.keys);
        if winner.get(&(keys.clone(), p.context.clone())) != Some(&index) || (!p.from_user && unbound_everywhere.contains(&keys)) {
            continue;
        }
        if p.from_user {
            user_first.push((id, p.keys.clone()));
        } else {
            out.entry(id).or_default().push(p.keys.clone());
        }
    }
    for (id, keys) in user_first.into_iter().rev() {
        let list = out.entry(id).or_default();
        list.retain(|k| keys::normalize(k) != keys::normalize(&keys));
        list.insert(0, keys);
    }
    out
}

/// The registry, the mode and the user's keymap, as installed.
pub struct Keymap {
    pub registry: Rc<Registry>,
    pub mode: Mode,
    pub user: user::UserKeymap,
    /// Each id's keys in the active mode ([`shown`]).
    pub shown: HashMap<&'static str, Vec<String>>,
    /// Each id's Vim-layer keys in Vim mode, user's first (the palette's
    /// second hint).
    pub vim_keys: HashMap<&'static str, Vec<String>>,
    /// Vim mode's keys for the app's Vim layer; empty in regular mode.
    pub vim: Rc<crate::vim_layer::Table>,
}

impl Global for Keymap {}

/// The support folder's files: `keyboard.json` (the mode) and `keymap.json`.
fn support_file(name: &str) -> Option<PathBuf> {
    crate::vaults::support_dir().map(|dir| dir.join(name))
}

/// Where the user's keymap lives.
pub fn keymap_path() -> Option<PathBuf> {
    support_file("keymap.json")
}

fn read_mode() -> Mode {
    let Some(text) = support_file("keyboard.json").and_then(|p| std::fs::read_to_string(p).ok()) else { return Mode::Regular };
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if value.get("vimMode").and_then(serde_json::Value::as_bool) == Some(true) { Mode::Vim } else { Mode::Regular }
}

fn write_mode(mode: Mode) {
    let Some(path) = support_file("keyboard.json") else { return };
    let text = serde_json::to_string_pretty(&serde_json::json!({ "vimMode": mode == Mode::Vim })).unwrap_or_default();
    if let Err(error) = std::fs::write(&path, text + "\n") {
        log::warn!("keymap: could not save the mode to {}: {error}", path.display());
    }
}

fn read_user(registry: &Registry) -> user::UserKeymap {
    match keymap_path() {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(text) => user::parse(&text, registry),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => user::UserKeymap::default(),
            Err(error) => user::UserKeymap { sections: Vec::new(), errors: vec![format!("{} could not be read: {error}", path.display())] },
        },
        None => user::UserKeymap::default(),
    }
}

/// Binds the registry (once every module's actions exist: after their
/// `init`s), with the saved mode and the user's keymap; handles Reload
/// keymap, Toggle Vim mode and Open keymap file.
pub fn init(cx: &mut App) {
    let registry = Rc::new(Registry::defaults());
    let user = read_user(&registry);
    for error in &user.errors {
        log::warn!("keymap.json: {error}");
    }
    cx.set_global(Keymap { registry, mode: read_mode(), user, shown: HashMap::new(), vim_keys: HashMap::new(), vim: Rc::default() });
    install(cx);
    cx.on_action(|_: &ReloadKeymap, cx| reload(cx));
    cx.on_action(|_: &ToggleVimMode, cx| {
        let next = if mode(cx) == Mode::Vim { Mode::Regular } else { Mode::Vim };
        set_mode(next, cx);
    });
    cx.on_action(|_: &OpenKeymapFile, cx| open_keymap_file(cx));
    // ⌘? and `?` (`KeysHere`) open Settings → Hotkeys: `crate::app_menus` in the app.
}

/// Binds the active mode's keys, keeping bindings made outside the
/// registry, and the menus' shortcuts with them.
pub fn install(cx: &mut App) {
    let (planned, shown_keys, table) = {
        let state = cx.global::<Keymap>();
        let planned = plan(&state.registry, state.mode, &state.user);
        let shown_keys = shown(&planned);
        let table = crate::vim_layer::Table::new(&planned, &state.registry);
        (planned, shown_keys, table)
    };
    let mut vim_keys: HashMap<&'static str, Vec<String>> = HashMap::new();
    for p in planned
        .iter()
        .filter(|p| p.vim_layer && p.action.is_some())
        .rev()
        .filter(|p| p.from_user)
        .chain(planned.iter().filter(|p| p.vim_layer && p.action.is_some() && !p.from_user))
    {
        if let Some(id) = p.id {
            vim_keys.entry(id).or_default().push(p.keys.clone());
        }
    }
    let mut bindings = Vec::with_capacity(planned.len());
    // The Vim layer's keys are matched by `crate::vim_layer`, not gpui.
    for p in planned.iter().filter(|p| !p.vim_layer) {
        let action: Box<dyn gpui_kit::Action> = match &p.action {
            Some(name) => match cx.build_action(name, None) {
                Ok(action) => action,
                Err(error) => {
                    log::error!("keymap: {} ({name}): {error}", p.id.unwrap_or("?"));
                    continue;
                }
            },
            None => Box::new(NoAction),
        };
        let predicate = match p.context.as_deref().map(KeyBindingContextPredicate::parse) {
            None => None,
            Some(Ok(predicate)) => Some(Rc::new(predicate)),
            Some(Err(error)) => {
                log::error!("keymap: context of {}: {error}", p.keys);
                continue;
            }
        };
        match KeyBinding::load(&p.keys, action, predicate, false, None, &DummyKeyboardMapper) {
            Ok(binding) => bindings.push(binding.with_meta(KeyBindingMetaIndex(if p.from_user { USER_META } else { DEFAULT_META }))),
            Err(error) => log::error!("keymap: {}: {error}", p.keys),
        }
    }
    let kept: Vec<KeyBinding> = cx
        .key_bindings()
        .borrow()
        .bindings()
        .filter(|b| !matches!(b.meta(), Some(KeyBindingMetaIndex(USER_META | DEFAULT_META))))
        .cloned()
        .collect();
    cx.clear_key_bindings();
    cx.bind_keys(kept.into_iter().chain(bindings));
    let state = cx.global_mut::<Keymap>();
    state.shown = shown_keys;
    state.vim_keys = vim_keys;
    state.vim = Rc::new(table);
    crate::vim_layer::keymap_changed(cx);
    crate::host::install_menus(cx);
    cx.refresh_windows();
}

/// The meta of the user's bindings: stronger than the defaults', so a
/// default release never hides them.
const USER_META: u32 = 1;
const DEFAULT_META: u32 = 2;

pub fn mode(cx: &App) -> Mode {
    cx.try_global::<Keymap>().map(|k| k.mode).unwrap_or_default()
}

/// Switches the mode, saves it and binds its keys.
pub fn set_mode(mode: Mode, cx: &mut App) {
    if self::mode(cx) == mode {
        return;
    }
    cx.global_mut::<Keymap>().mode = mode;
    write_mode(mode);
    log::info!("keymap: {} mode", mode.id());
    install(cx);
}

/// Reads `keymap.json` again and binds it.
pub fn reload(cx: &mut App) {
    let registry = cx.global::<Keymap>().registry.clone();
    let user = read_user(&registry);
    for error in &user.errors {
        log::warn!("keymap.json: {error}");
    }
    log::info!("keymap: reloaded ({} sections, {} errors)", user.sections.len(), user.errors.len());
    cx.global_mut::<Keymap>().user = user;
    install(cx);
}

/// Opens `keymap.json` in the default editor, writing a starting file
/// first if there is none.
pub fn open_keymap_file(cx: &mut App) {
    let Some(path) = keymap_path() else { return };
    if !path.exists() {
        let _ = std::fs::write(&path, user::STARTER);
    }
    cx.open_with_system(&path);
}

/// What `keymap.json` got wrong, as of its last reading.
pub fn errors(cx: &App) -> Vec<String> {
    cx.try_global::<Keymap>().map(|k| k.user.errors.clone()).unwrap_or_default()
}

/// The registry.
pub fn registry(cx: &App) -> Option<Rc<Registry>> {
    cx.try_global::<Keymap>().map(|k| k.registry.clone())
}

/// `id`'s keys as bound in the active mode (gpui's spelling).
pub fn keys_of(id: &str, cx: &App) -> Vec<String> {
    cx.try_global::<Keymap>().and_then(|k| k.shown.get(id).cloned()).unwrap_or_default()
}

/// `id`'s first key as macOS writes it (`⇧⌘K`), for a tooltip or a row's
/// hint; `None` when it has none in this mode.
pub fn hint(id: &str, cx: &App) -> Option<String> {
    keys_of(id, cx).first().map(|k| label_of(id, k, cx))
}

/// `id`'s first Vim-layer key as Vim writes it (`⌃W v`, `Space w v`), in
/// Vim mode; the palette shows it beside the ⌘ key.
pub fn vim_hint(id: &str, cx: &App) -> Option<String> {
    let keys = cx.try_global::<Keymap>()?.vim_keys.get(id)?.first()?.clone();
    Some(crate::vim_layer::keys_label(&keys))
}

/// The Vim layer's table as installed.
pub fn vim_table(cx: &App) -> Rc<crate::vim_layer::Table> {
    cx.try_global::<Keymap>().map(|k| k.vim.clone()).unwrap_or_default()
}

/// `keys` (one of `id`'s) as shown: Vim's way (`⌃W h`, `g T`, `Space w v`)
/// when it is one of the action's Vim keys, otherwise macOS's (`⇧⌘K`).
pub fn label_of(id: &str, keys: &str, cx: &App) -> String {
    let vim = registry(cx)
        .and_then(|r| {
            r.get(id).map(|a| a.binds.iter().any(|b| b.layer == Layer::Vim && self::keys::normalize(b.keys) == self::keys::normalize(keys)))
        })
        .unwrap_or(false)
        || cx.try_global::<Keymap>().is_some_and(|k| k.vim_keys.get(id).is_some_and(|v| v.iter().any(|v| v == keys)));
    if vim { crate::vim_layer::keys_label(keys) } else { self::keys::label(keys) }
}

/// Whether one of `action`'s keys listed in `mode` works with focus whose
/// context stack is `contexts` (⌘? and `?`: the keys for this pane).
pub fn works_in(action: &Action, mode: Mode, contexts: &[KeyContext]) -> bool {
    action.binds.iter().filter(|b| b.layer.listed_in(mode)).any(|b| match b.context {
        None => true,
        Some(context) => KeyBindingContextPredicate::parse(context).ok().and_then(|p| p.depth_of(contexts)).is_some(),
    })
}

/// `tip` with `id`'s key as its shortcut, if it has one in this mode.
pub fn tip(tip: ::ui::Tip, id: &str, cx: &App) -> ::ui::Tip {
    match hint(id, cx) {
        Some(keys) => tip.shortcut(keys),
        None => tip,
    }
}

/// The keys `mode` lists for `action` (Hotkeys): what it binds in the
/// active mode, or for the other mode its defaults.
pub fn listed(action: &Action, mode: Mode, cx: &App) -> Vec<String> {
    if mode == self::mode(cx) {
        let bound = keys_of(action.id, cx);
        // Vim's recorded keys show before they bind, and a view's own keys always.
        let recorded = action
            .binds
            .iter()
            .filter(|b| (b.layer == Layer::Vim && mode == Mode::Vim && !VIM_LAYER_BOUND) || b.layer == Layer::Display)
            .map(|b| b.keys.to_owned());
        return bound.into_iter().chain(recorded).collect();
    }
    let mut seen = HashSet::new();
    action.binds.iter().filter(|b| b.layer.listed_in(mode)).map(|b| b.keys.to_owned()).filter(|k| seen.insert(keys::normalize(k))).collect()
}
