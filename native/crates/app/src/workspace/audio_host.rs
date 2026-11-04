//! The workspace's side of the audio control system (`crate::audio`,
//! docs/audio.md): which pane shows a sound source, each pane's volume and
//! mute in its saved state (`PaneDescriptor::state["audio"]`), the volume
//! keys, and the ⋯ menu's Volume ▸.

use super::PaneWorkspace;
use crate::audio::{self, Level, PaneKey, Target};
use ::ui::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

actions!(pane_workspace, [PaneVolumeUp, PaneVolumeDown, TogglePaneMute, MasterVolumeUp, MasterVolumeDown, ToggleMasterMute]);

/// Where a pane keeps its level in its saved state.
pub const STATE_KEY: &str = "audio";

impl audio::Host for PaneWorkspace {
    fn pane_of(&self, owner: EntityId, cx: &App) -> Option<String> {
        self.pane_of_entity(owner, cx).map(|(_, pane)| pane)
    }

    fn level(&self, pane: &str) -> Option<Level> {
        self.panel_anywhere(pane).map(|(_, descriptor, _)| Level::from_value(descriptor.state.get(STATE_KEY)))
    }

    fn set_level(&mut self, pane: &str, level: Level, save: bool) -> bool {
        let Some(space) = self.panel_anywhere(pane).map(|(space, ..)| space.map(str::to_owned)) else { return false };
        let pane = pane.to_owned();
        let write = move |this: &mut PaneWorkspace| {
            if let Some(descriptor) = this.layout.panels.get_mut(&pane) {
                if level.is_default() {
                    descriptor.state.remove(STATE_KEY);
                } else {
                    descriptor.state.insert(STATE_KEY.into(), level.to_value());
                }
                if save {
                    this.persist();
                }
            }
        };
        match space {
            None => write(self),
            Some(space) => {
                self.in_workspace(&space, write);
            }
        }
        true
    }

    fn title(&self, pane: &str) -> Option<String> {
        self.panel_anywhere(pane).map(|(_, _, title)| title)
    }
}

/// The workspace root's listeners for the volume keys.
pub(super) fn listeners(root: Stateful<Div>, cx: &mut Context<PaneWorkspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &PaneVolumeUp, window, cx| this.pane_volume_key(Key::Step(true), window, cx)))
        .on_action(cx.listener(|this, _: &PaneVolumeDown, window, cx| this.pane_volume_key(Key::Step(false), window, cx)))
        .on_action(cx.listener(|this, _: &TogglePaneMute, window, cx| this.pane_volume_key(Key::Mute, window, cx)))
        .on_action(cx.listener(|_, _: &MasterVolumeUp, window, cx| volume_key(Target::Master, Key::Step(true), window, cx)))
        .on_action(cx.listener(|_, _: &MasterVolumeDown, window, cx| volume_key(Target::Master, Key::Step(false), window, cx)))
        .on_action(cx.listener(|_, _: &ToggleMasterMute, window, cx| volume_key(Target::Master, Key::Mute, window, cx)))
}

#[derive(Clone, Copy)]
pub enum Key {
    Step(bool),
    Mute,
}

/// Runs a volume key on `target` once the update in progress ends (the
/// model reads the workspace and applies to the views), and says the result.
pub fn volume_key(target: Target, key: Key, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| {
        let level = match key {
            Key::Step(up) => audio::step(&target, up, cx),
            Key::Mute => audio::toggle_mute(&target, cx),
        };
        crate::vim_layer::say(&said(&target, key, level), window, cx);
    });
}

/// What a volume key says: "Volume 70%", "Muted", "Master volume 40%",
/// "All audio muted".
pub fn said(target: &Target, key: Key, level: Level) -> String {
    let master = *target == Target::Master;
    match key {
        Key::Step(_) => format!("{} {}%", if master { "Master volume" } else { "Volume" }, level.volume),
        Key::Mute => match (master, level.muted) {
            (true, true) => "All audio muted".to_owned(),
            (true, false) => "All audio unmuted".to_owned(),
            (false, true) => "Muted".to_owned(),
            (false, false) => "Unmuted".to_owned(),
        },
    }
}

impl PaneWorkspace {
    /// The tab keyboard focus is in, else the active one: the pane the
    /// volume keys change.
    fn keyboard_pane(&self, window: &Window) -> Option<String> {
        let group = self.keyboard_group(window)?;
        self.layout.group(&group)?.active_view.clone()
    }

    fn pane_volume_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.keyboard_pane(window) {
            volume_key(Target::Pane(PaneKey::Pane(pane)), key, window, cx);
        }
    }
}

/// The ⋯ menu's Volume ▸ row, for a pane with sound (a registered source
/// plays in it) or a level of its own; `None` otherwise.
pub fn volume_row(pane: &str, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let key = PaneKey::Pane(pane.to_owned());
    let level = audio::pane_level(&key, cx);
    if level.is_default() && !audio::pane_has_sources(pane, cx) {
        return menu;
    }
    let icon = if level.muted || level.volume == 0 { "volume-x" } else { "volume-2" };
    menu.submenu_with_icon(Some(::ui::menu::icon(icon)), format!("Volume · {}", level.label()), window, cx, move |menu, _, cx| volume_menu(key.clone(), menu, cx))
}

/// Volume ▸: mute, louder and quieter, and set volumes.
fn volume_menu(pane: PaneKey, menu: PopupMenu, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let level = audio::pane_level(&pane, cx);
    let target = Target::Pane(pane);
    let run = |target: &Target, key: Key| {
        let target = target.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| volume_key(target.clone(), key, window, cx)
    };
    let mut menu = menu
        .min_w(px(180.))
        .item(PopupMenuItem::new(if level.muted { "Unmute" } else { "Mute" }).icon(::ui::menu::icon(if level.muted { "volume-2" } else { "volume-x" })).action(Box::new(TogglePaneMute)).on_click(run(&target, Key::Mute)))
        .separator()
        .item(PopupMenuItem::new("Louder").icon(::ui::menu::icon("volume-2")).action(Box::new(PaneVolumeUp)).disabled(level.volume >= 100 && !level.muted).on_click(run(&target, Key::Step(true))))
        .item(PopupMenuItem::new("Quieter").icon(::ui::menu::icon("volume-1")).action(Box::new(PaneVolumeDown)).disabled(level.volume == 0).on_click(run(&target, Key::Step(false))))
        .separator();
    for volume in [100, 75, 50, 25] {
        let target = target.clone();
        menu = menu.item(PopupMenuItem::new(format!("{volume}%")).checked(level.volume == volume).on_click(move |_, window, cx| {
            let target = target.clone();
            window.defer(cx, move |window, cx| {
                let level = audio::set_volume(&target, i32::from(volume), true, cx);
                crate::vim_layer::say(&said(&target, Key::Step(true), level), window, cx);
            });
        }));
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::{Key, Level, PaneKey, Target, said};

    #[test]
    fn volume_keys_say_what_they_did() {
        let pane = Target::Pane(PaneKey::Pane("p".into()));
        assert_eq!(said(&pane, Key::Step(true), Level::new(70, false)), "Volume 70%");
        assert_eq!(said(&pane, Key::Mute, Level::new(70, true)), "Muted");
        assert_eq!(said(&pane, Key::Mute, Level::new(70, false)), "Unmuted");
        assert_eq!(said(&Target::Master, Key::Step(false), Level::new(40, false)), "Master volume 40%");
        assert_eq!(said(&Target::Master, Key::Mute, Level::new(40, true)), "All audio muted");
    }
}
