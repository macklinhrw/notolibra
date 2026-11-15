//! The prompt stash (T3 Code `67eebaca2`, `docs/user/composer.md` "Prompt
//! stash", `ComposerStashMenu.tsx`, `useComposerStash.ts`): ⌘S keeps the
//! prompt being written, with its chips, pictures and files, for later and
//! empties the composer; in an empty composer ⌘S brings back the one
//! stashed prompt, or opens the stash's menu when there are several (↑↓,
//! Enter, Escape; × removes one).
//!
//! The stash is the app's, not a chat's: `<chat store>/chat-stash.json`,
//! with pictures in `chat-stash/<id>/`; files stay where they were staged.

use super::attach::FileDraft;
use super::*;

/// A stashed prompt.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Stashed {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    records: Vec<ContextRecord>,
    /// Pictures: their names and files in the stash's folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    images: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<FileDraft>,
    pub at: Millis,
}

/// The stash's menu: its current row.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct StashMenu {
    pub highlight: usize,
}

fn file() -> PathBuf {
    super::super::store_root().join("chat-stash.json")
}

fn folder(id: &str) -> PathBuf {
    super::super::store_root().join("chat-stash").join(id)
}

/// The stash, newest first.
pub fn read_stash() -> Vec<Stashed> {
    std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_stash(all: &[Stashed]) {
    let file = file();
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
    let _ = std::fs::write(file, serde_json::to_vec_pretty(all).unwrap_or_default());
}

/// A stashed prompt's line in the menu: its first words, or what it holds.
pub fn stash_label(stashed: &Stashed) -> String {
    let plain = chat_model::context::plain_prompt(&stashed.text);
    let line = plain.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    let mut label: String = line.chars().take(80).collect();
    if label.is_empty() {
        let count = stashed.images.len() + stashed.files.len();
        label = format!("{count} {}", if count == 1 { "attachment" } else { "attachments" });
    }
    label
}

impl ChatPane {
    /// ⌘S: stash the prompt, or bring one back into an empty composer.
    pub fn stash_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.answering() || self.queue_editing() || self.subagent_of(cx) {
            return;
        }
        let empty = self.composer.read(cx).text().trim().is_empty() && !self.has_images();
        if !empty {
            return self.stash_prompt(cx);
        }
        let stash = read_stash();
        match stash.len() {
            0 => {}
            1 => self.restore_stashed(&stash[0].id, cx),
            _ => {
                self.stash_menu = Some(StashMenu::default());
                cx.notify();
            }
        }
        window.focus(&self.composer.focus_handle(cx), cx);
    }

    /// The prompt goes into the stash and the composer empties (its files
    /// are kept where they were staged).
    pub fn stash_prompt(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text().to_owned();
        let id = uuid::Uuid::new_v4().to_string();
        let mut images = Vec::new();
        if !self.composing.images.is_empty() {
            let dir = folder(&id);
            let _ = std::fs::create_dir_all(&dir);
            for (n, image) in self.composing.images.iter().enumerate() {
                let ext = super::context::image_type(&image.bytes).map_or("png", |(_, ext, _)| ext);
                let name = format!("{n}.{ext}");
                if std::fs::write(dir.join(&name), &*image.bytes).is_ok() {
                    images.push((image.name.clone(), name));
                }
            }
        }
        let stashed =
            Stashed { id, records: self.records_for(&text), text, images, files: std::mem::take(&mut self.composing.files), at: now_ms() };
        let mut all = read_stash();
        all.insert(0, stashed);
        write_stash(&all);
        self.clear_context();
        self.composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
        self.draft_changed(cx);
        cx.notify();
    }

    /// Stashed prompt `id` comes back into the composer and leaves the stash.
    pub fn restore_stashed(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut all = read_stash();
        let Some(at) = all.iter().position(|s| s.id == id) else { return };
        let stashed = all.remove(at);
        write_stash(&all);
        self.stash_menu = None;
        self.add_records(stashed.records.clone());
        let dir = folder(&stashed.id);
        let pictures: Vec<(String, Vec<u8>)> =
            stashed.images.iter().filter_map(|(name, file)| Some((name.clone(), std::fs::read(dir.join(file)).ok()?))).collect();
        if !pictures.is_empty() {
            self.add_images(pictures, cx);
        }
        let _ = std::fs::remove_dir_all(&dir);
        self.composing.files.extend(stashed.files.into_iter().filter(|f| f.path.exists()));
        let current = self.composer.read(cx).text().to_owned();
        let text = if current.trim().is_empty() { stashed.text } else { format!("{}\n\n{}", current.trim_end(), stashed.text) };
        self.composer.update(cx, |editor, cx| {
            editor.set_text(String::new(), cx);
            editor.replace_range(0, 0, &text, cx);
        });
        self.draft_changed(cx);
        cx.notify();
    }

    /// × in the stash's menu: the prompt is dropped, its pictures and files with it.
    pub fn drop_stashed(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut all = read_stash();
        if let Some(at) = all.iter().position(|s| s.id == id) {
            let gone = all.remove(at);
            let _ = std::fs::remove_dir_all(folder(&gone.id));
            for file in gone.files.iter().filter(|f| !f.folder) {
                let _ = std::fs::remove_file(&file.path);
            }
            write_stash(&all);
        }
        if all.is_empty() {
            self.stash_menu = None;
        }
        cx.notify();
    }

    /// ↑↓ Enter Escape while the stash's menu is open.
    pub(super) fn stash_menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.stash_menu else { return false };
        let stash = read_stash();
        let count = stash.len().max(1);
        match key {
            "up" => self.stash_menu = Some(StashMenu { highlight: (menu.highlight + count - 1) % count }),
            "down" => self.stash_menu = Some(StashMenu { highlight: (menu.highlight + 1) % count }),
            "enter" => {
                if let Some(stashed) = stash.get(menu.highlight) {
                    self.restore_stashed(&stashed.id.clone(), cx);
                }
            }
            "escape" => self.stash_menu = None,
            _ => return false,
        }
        cx.notify();
        true
    }

    /// How many prompts the stash holds (for the checks).
    pub fn stash_len_for_test(&self) -> usize {
        read_stash().len()
    }

    /// The stash's menu (for the checks): its rows and current row.
    pub fn stash_menu_for_test(&self) -> Option<(Vec<String>, usize)> {
        self.stash_menu.map(|m| (read_stash().iter().map(stash_label).collect(), m.highlight))
    }

    /// The stash's menu, above the composer.
    pub(super) fn render_stash_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.stash_menu?;
        let mut panel = ::ui::Panel::popover().w(px(320.)).p(px(4.)).child(::ui::menu_label("Stashed prompts", cx));
        for (index, stashed) in read_stash().into_iter().enumerate() {
            let (id, drop) = (stashed.id.clone(), stashed.id.clone());
            panel = panel.child(
                ::ui::MenuRow::new(SharedString::from(format!("chat-stash-{index}")), stash_label(&stashed))
                    .icon("archive")
                    .active(index == menu.highlight)
                    .hint(
                        ::ui::Button::new(SharedString::from(format!("chat-stash-drop-{index}")))
                            .icon("x")
                            .ghost()
                            .xsmall()
                            .tooltip("Remove from the stash")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.drop_stashed(&drop, cx);
                            })),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.restore_stashed(&id, cx))),
            );
        }
        let at = self.composer_bounds.get().origin;
        let pane = cx.entity().downgrade();
        Some(
            // press-outside: ⌘S opens it; there is no trigger to press again.
            ::ui::popover_anchored("chat-stash", at, Anchor::BottomLeft, panel, move |_, cx| {
                let _ = pane.update(cx, |this, cx| {
                    this.stash_menu = None;
                    cx.notify();
                });
            })
            .into_any_element(),
        )
    }
}
