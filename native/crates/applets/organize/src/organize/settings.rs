//! Settings → Notifications, Tasks and Pomodoro: the controls that aren't
//! a plain toggle or range (`SettingsDialog.tsx`'s `NotificationTest`, the
//! Play button, the all-day time, `SyncSettings.tsx` and
//! `ProfileSettings.tsx`). Their fields live in a global so they last
//! across the dialog's renders, as `crate::code::settings` keeps its own.

use super::service::{Organize, SyncState};
use super::sink::Posted;
use ::ui::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::settings::{PomodoroProfile, SettingValue};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Length {
    Focus,
    Short,
    Long,
}

const LENGTHS: [(Length, &str); 3] = [(Length::Focus, "Focus"), (Length::Short, "Break"), (Length::Long, "Long break")];

fn limits(length: Length) -> (u32, u32) {
    match length {
        Length::Focus => organize::pomodoro::FOCUS_LIMITS,
        Length::Short => organize::pomodoro::SHORT_LIMITS,
        Length::Long => organize::pomodoro::LONG_LIMITS,
    }
}

fn length_of(profile: &PomodoroProfile, length: Length) -> u32 {
    match length {
        Length::Focus => profile.focus,
        Length::Short => profile.short,
        Length::Long => profile.long,
    }
}

/// One profile's fields: the name and the three lengths.
struct ProfileFields {
    id: String,
    name: Entity<InputState>,
    minutes: [Entity<InputState>; 3],
}

#[derive(Default)]
struct Forms {
    all_day: Option<(String, Entity<InputState>)>,
    url: Option<(String, Entity<InputState>)>,
    token: Option<Entity<InputState>>,
    profiles: Option<(Vec<PomodoroProfile>, Vec<ProfileFields>)>,
    test: TestState,
    error: Option<String>,
    subscriptions: Vec<Subscription>,
}

#[derive(Default, Clone, PartialEq)]
enum TestState {
    #[default]
    Idle,
    Sent,
    Failed(String),
}

impl Global for Forms {}

fn forms(cx: &mut App) -> &mut Forms {
    if !cx.has_global::<Forms>() {
        cx.set_global(Forms::default());
    }
    cx.global_mut::<Forms>()
}

fn save(key: &str, value: SettingValue, cx: &mut App) {
    let result = crate::appearance::save(key, value, cx);
    forms(cx).error = result.err();
    cx.refresh_windows();
}

/// After the dialog saves a key: letting go of the volume slider plays the
/// chime at the new volume.
pub fn saved(key: &str, value: &SettingValue, cx: &mut App) {
    if key == "notificationVolume"
        && let SettingValue::Number(level) = value
    {
        chime(*level, cx);
    }
}

fn chime(level: f64, cx: &mut App) {
    if let Some(organize) = Organize::current(cx) {
        organize.read(cx).sink.chime(level);
    }
}

/// The rows' custom controls, by row id.
pub fn control(id: &str, window: &mut Window, cx: &mut App) -> AnyElement {
    match id {
        "notificationSound" => sound_control(cx),
        "notificationTest" => test_control(cx),
        "allDayReminderTime" => all_day_control(window, cx),
        "tasksSyncServer" => sync_control(window, cx),
        "pomodoroProfiles" => profiles_control(window, cx),
        _ => div().into_any_element(),
    }
}

fn colors(cx: &App) -> ::ui::Colors {
    *::ui::colors(cx)
}

/// The dialog's `button`: 13 px on `--hover`, 6 px by 12 px, dimmed when disabled.
struct SmallButton {
    pal: ::ui::Colors,
    id: ElementId,
    label: &'static str,
    icon: Option<&'static str>,
    disabled: bool,
}

fn small_button(pal: ::ui::Colors, id: impl Into<ElementId>, label: &'static str) -> SmallButton {
    SmallButton { pal, id: id.into(), label, icon: None, disabled: false }
}

impl SmallButton {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    fn on_click(self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
        let pal = self.pal;
        let disabled = self.disabled;
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .py(px(6.))
            .rounded(px(6.))
            .bg(pal.hover)
            .text_size(px(13.))
            .text_color(if disabled { pal.muted_foreground } else { pal.foreground })
            .when(disabled, |d| d.opacity(0.6))
            .when(!disabled, |d| d.cursor_pointer().hover(move |s| s.bg(pal.tool_hover)))
            .children(self.icon.map(|icon| ::ui::Icon::new(icon).size(::ui::IconSize::Sm).color(pal.foreground)))
            .child(self.label)
            .when(!disabled, |d| d.on_click(handler))
    }
}

/// `.settings-toggle`, as the dialog draws its own.
fn toggle(key: &'static str, value: bool, cx: &App) -> impl IntoElement {
    let c = colors(cx);
    div()
        .id(SharedString::from(format!("organize-toggle-{key}")))
        .w(px(36.))
        .h(px(21.))
        .p(px(2.))
        .border_1()
        .rounded(px(12.))
        .border_color(if value { c.accent } else { c.input })
        .bg(if value { c.accent } else { c.hover })
        .cursor_pointer()
        .child(
            div()
                .size(px(15.))
                .rounded_full()
                .bg(if value { c.accent_foreground } else { c.foreground })
                .when(value, |knob| knob.ml(px(13.))),
        )
        .on_click(move |_, _, cx| save(key, SettingValue::Bool(!value), cx))
}

/// Notification sound: Play, then the toggle.
fn sound_control(cx: &mut App) -> AnyElement {
    let settings = crate::appearance::settings(cx).clone();
    let c = colors(cx);
    let level = settings.notification_volume as f64;
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(small_button(c, "organize-play-chime", "Play").on_click(move |_, _, cx| chime(level, cx)))
        .child(toggle("notificationSound", settings.notification_sound, cx))
        .into_any_element()
}

/// `NotificationTest`: Send test notification, a status line and Open System Settings.
fn test_control(cx: &mut App) -> AnyElement {
    let c = colors(cx);
    let state = forms(cx).test.clone();
    let status = match &state {
        TestState::Failed(error) => Some((error.clone(), c.danger)),
        TestState::Sent => Some(("Sent. No banner? macOS is delivering Notolibra’s notifications quietly to Notification Center. In System Settings, allow them and choose Banners or Alerts, and check that no Focus is on.".to_owned(), c.muted_foreground)),
        TestState::Idle => None,
    };
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(8.))
        .child(small_button(c, "organize-test-notification", "Send test notification").on_click(|_, _, cx| {
            let Some(organize) = Organize::current(cx) else { return };
            let settings = crate::appearance::settings(cx).clone();
            let sink = organize.read(cx).sink.clone();
            if settings.notification_sound {
                sink.chime(settings.notification_volume as f64);
            }
            let at = super::clock::now_ms();
            let result =
                sink.notify(&Posted { id: format!("test-{at}"), title: "Notolibra".into(), body: "Notifications are working.".into() });
            forms(cx).test = match result {
                Ok(()) => TestState::Sent,
                Err(error) => TestState::Failed(error),
            };
            cx.refresh_windows();
        }))
        .children(status.map(|(text, color)| div().text_size(px(12.)).line_height(relative(1.5)).text_color(color).child(text)))
        .child(small_button(c, "organize-open-notification-settings", "Open System Settings").on_click(|_, _, cx| {
            if let Some(organize) = Organize::current(cx) {
                organize.read(cx).sink.open_settings();
            }
        }))
        .into_any_element()
}

fn field(cx: &mut App, window: &mut Window, value: &str, placeholder: &'static str, masked: bool) -> Entity<InputState> {
    cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder);
        if masked {
            state = state.masked(true);
        }
        state.set_value(value.to_owned(), window, cx);
        state
    })
}

fn boxed(input: &Entity<InputState>, width: f32, _: &App) -> ::ui::TextField {
    ::ui::TextField::new(input).w(px(width))
}

/// All-day time: `HH:MM`, saved when it reads as a time.
fn all_day_control(window: &mut Window, cx: &mut App) -> AnyElement {
    let saved = crate::appearance::settings(cx).all_day_reminder_time.clone();
    if forms(cx).all_day.as_ref().is_none_or(|(value, _)| *value != saved) {
        let input = field(cx, window, &saved, "09:00", false);
        let subscription = cx.subscribe(&input, |input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur | InputEvent::Change) {
                let text = input.read(cx).value().trim().to_owned();
                if valid_time(&text) && text != crate::appearance::settings(cx).all_day_reminder_time {
                    save("allDayReminderTime", SettingValue::Text(text), cx);
                }
            }
        });
        let forms = forms(cx);
        forms.all_day = Some((saved, input));
        forms.subscriptions.push(subscription);
    }
    let input = forms(cx).all_day.as_ref().map(|(_, i)| i.clone()).expect("made above");
    boxed(&input, 90., cx).into_any_element()
}

fn valid_time(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 5 && bytes[2] == b':' && text[..2].parse::<u32>().is_ok_and(|h| h < 24) && text[3..].parse::<u32>().is_ok_and(|m| m < 60)
}

fn ago(at: i64) -> String {
    let minutes = ((super::clock::now_ms() - at) as f64 / 60_000.).round() as i64;
    if minutes < 1 {
        "just now".into()
    } else if minutes < 60 {
        format!("{minutes} min ago")
    } else {
        let day = organize::time::local_day(at, super::clock::zone());
        let hm = organize::time::local_hm(at, super::clock::zone());
        format!("{}, {}", organize::format::long_day(&day), organize::format::time_label(&hm))
    }
}

/// `TaskSyncSettings`: the address, the token, the status and Sync now.
fn sync_control(window: &mut Window, cx: &mut App) -> AnyElement {
    let settings = crate::appearance::settings(cx).clone();
    let saved = settings.tasks_sync_url.clone();
    if forms(cx).url.as_ref().is_none_or(|(value, _)| *value != saved) {
        let input = field(cx, window, &saved, "https://…up.railway.app", false);
        let subscription = cx.subscribe(&input, |input, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { .. } => save_url(input.read(cx).value().trim().to_owned(), cx),
            InputEvent::Change => cx.refresh_windows(),
            _ => {}
        });
        let forms = forms(cx);
        forms.url = Some((saved.clone(), input));
        forms.subscriptions.push(subscription);
    }
    if forms(cx).token.is_none() {
        let input = field(cx, window, "", "Sync token (SYNC_API_TOKEN)", true);
        let subscription = cx.subscribe(&input, |input, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { .. } => save_token(input.read(cx).value().trim().to_owned(), cx),
            InputEvent::Change => cx.refresh_windows(),
            _ => {}
        });
        let forms = forms(cx);
        forms.token = Some(input);
        forms.subscriptions.push(subscription);
    }
    let c = colors(cx);
    let url = forms(cx).url.as_ref().map(|(_, i)| i.clone()).expect("made above");
    let token = forms(cx).token.clone().expect("made above");
    let organize = Organize::current(cx);
    let has_token = organize.as_ref().is_some_and(|o| o.read(cx).has_token());
    token.update(cx, |input, cx| {
        input.set_placeholder(
            if has_token { "Token saved · enter a new one to replace it" } else { "Sync token (SYNC_API_TOKEN)" },
            window,
            cx,
        )
    });
    let status = organize.as_ref().map(|o| o.read(cx).sync.clone());
    let ready = !saved.trim().is_empty() && has_token;
    let line = match &status {
        None => String::new(),
        Some(s) => match s.state {
            SyncState::Off if ready => "Off. Tasks stay on this computer.".into(),
            SyncState::Off => "Add the server address and token to turn sync on.".into(),
            SyncState::Syncing => "Syncing…".into(),
            SyncState::Error => format!("Couldn’t sync: {}", s.error.clone().unwrap_or_default()),
            SyncState::Idle => s.last_sync.map_or_else(|| "Waiting for the first sync.".into(), |at| format!("Synced {}.", ago(at))),
        },
    };
    let syncing = status.as_ref().is_some_and(|s| s.state == SyncState::Syncing);
    let url_unchanged = url.read(cx).value().trim() == saved;
    let token_empty = token.read(cx).value().trim().is_empty();
    let error = forms(cx).error.clone();
    div()
        .w(px(300.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(div().flex().items_center().gap(px(6.)).child(boxed(&url, 200., cx).flex_1()).child(
            small_button(c, "organize-sync-url", "Save address").disabled(url_unchanged).on_click({
                let url = url.clone();
                move |_, _, cx| save_url(url.read(cx).value().trim().to_owned(), cx)
            }),
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(boxed(&token, 200., cx).flex_1())
                .child(small_button(c, "organize-sync-token", "Save token").disabled(token_empty).on_click({
                    let token = token.clone();
                    move |_, _, cx| save_token(token.read(cx).value().trim().to_owned(), cx)
                }))
                .when(has_token, |d| {
                    d.child(small_button(c, "organize-sync-forget", "Forget").on_click(|_, _, cx| {
                        let Some(organize) = Organize::current(cx) else { return };
                        let result = organize.update(cx, |o, cx| o.set_token(None, cx));
                        forms(cx).error = result.err();
                        if crate::appearance::settings(cx).tasks_sync {
                            save("tasksSync", SettingValue::Bool(false), cx);
                        }
                        cx.refresh_windows();
                    }))
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .text_color(c.muted_foreground)
                .child(div().flex_1().child(line))
                .when(settings.tasks_sync, |d| {
                    d.child(small_button(c, "organize-sync-now", "Sync now").disabled(syncing).on_click(|_, _, cx| {
                        if let Some(organize) = Organize::current(cx) {
                            organize.update(cx, |o, cx| o.sync_now(cx));
                        }
                    }))
                }),
        )
        .children(error.map(|e| div().text_size(px(12.)).text_color(c.danger).child(e)))
        .into_any_element()
}

fn save_url(url: String, cx: &mut App) {
    if let Err(error) = note_model::settings::check_sync_url(&url) {
        forms(cx).error = Some(error);
        cx.refresh_windows();
        return;
    }
    save("tasksSyncUrl", SettingValue::Text(url), cx);
}

fn save_token(token: String, cx: &mut App) {
    let Some(organize) = Organize::current(cx) else { return };
    if token.is_empty() {
        return;
    }
    let result = organize.update(cx, |o, cx| o.set_token(Some(&token), cx));
    let ok = result.is_ok();
    forms(cx).error = result.err();
    if ok && let Some(input) = forms(cx).token.clone() {
        let window = cx.active_window();
        if let Some(window) = window {
            let _ = window.update(cx, |_, window, cx| input.update(cx, |input, cx| input.set_value("", window, cx)));
        }
    }
    cx.refresh_windows();
}

/// Saves the profiles and the one in use (`commit` in `ProfileSettings`).
fn save_profiles(profiles: Vec<PomodoroProfile>, active: Option<String>, cx: &mut App) {
    if let Err(error) = note_model::settings::validate_pomodoro_profiles(&profiles) {
        forms(cx).error = Some(error);
        cx.refresh_windows();
        return;
    }
    let result = crate::appearance::save_with(|text| note_model::settings::set_pomodoro_profiles(text, &profiles), cx);
    let result = result.and_then(|_| match active {
        Some(id) => crate::appearance::save("pomodoroProfile", SettingValue::Text(id), cx),
        None => Ok(()),
    });
    forms(cx).error = result.err();
    cx.refresh_windows();
}

fn current_profiles(cx: &App) -> (Vec<PomodoroProfile>, String) {
    let settings = crate::appearance::settings(cx);
    let profiles = settings.pomodoro_profiles.clone();
    let active = profiles.iter().find(|p| p.id == settings.pomodoro_profile).or(profiles.first()).map(|p| p.id.clone()).unwrap_or_default();
    (profiles, active)
}

/// A field left (or Enter): the name, else a length brought into range.
fn commit_field(id: &str, which: Option<Length>, input: &Entity<InputState>, cx: &mut App) {
    let text = input.read(cx).value().trim().to_owned();
    let (mut profiles, _) = current_profiles(cx);
    let Some(profile) = profiles.iter_mut().find(|p| p.id == id) else { return };
    match which {
        None => {
            if text.is_empty() || text == profile.name {
                forms(cx).profiles = None;
                cx.refresh_windows();
                return;
            }
            profile.name = text.chars().take(organize::pomodoro::NAME_LIMIT).collect();
        }
        Some(length) => {
            let Ok(value) = text.parse::<f64>() else {
                forms(cx).profiles = None;
                cx.refresh_windows();
                return;
            };
            let (min, max) = limits(length);
            let minutes = (value.round() as i64).clamp(min as i64, max as i64) as u32;
            if minutes == length_of(profile, length) {
                forms(cx).profiles = None;
                cx.refresh_windows();
                return;
            }
            match length {
                Length::Focus => profile.focus = minutes,
                Length::Short => profile.short = minutes,
                Length::Long => profile.long = minutes,
            }
        }
    }
    save_profiles(profiles, None, cx);
}

/// `ProfileSettings`: a grid of profiles (in use, name, three lengths,
/// delete) and Add profile.
fn profiles_control(window: &mut Window, cx: &mut App) -> AnyElement {
    let (profiles, active) = current_profiles(cx);
    if forms(cx).profiles.as_ref().is_none_or(|(saved, _)| *saved != profiles) {
        let mut fields = Vec::new();
        let mut subscriptions = Vec::new();
        for profile in &profiles {
            let name = field(cx, window, &profile.name, "Name", false);
            let minutes = LENGTHS.map(|(length, _)| field(cx, window, &length_of(profile, length).to_string(), "", false));
            let id = profile.id.clone();
            subscriptions.push(cx.subscribe(&name, move |input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    commit_field(&id, None, &input, cx);
                }
            }));
            for (index, input) in minutes.iter().enumerate() {
                let id = profile.id.clone();
                let length = LENGTHS[index].0;
                subscriptions.push(cx.subscribe(input, move |input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        commit_field(&id, Some(length), &input, cx);
                    }
                }));
            }
            fields.push(ProfileFields { id: profile.id.clone(), name, minutes });
        }
        let forms = forms(cx);
        forms.profiles = Some((profiles.clone(), fields));
        forms.subscriptions.extend(subscriptions);
    }
    let c = colors(cx);
    let fields: Vec<(String, Entity<InputState>, [Entity<InputState>; 3])> = forms(cx)
        .profiles
        .as_ref()
        .map(|(_, f)| f.iter().map(|f| (f.id.clone(), f.name.clone(), f.minutes.clone())).collect())
        .unwrap_or_default();
    let only = profiles.len() == 1;
    let head = |text: &'static str| div().text_size(px(11.5)).text_color(c.muted_foreground).child(text);
    let mut grid = div().w_full().flex().flex_col().gap(px(6.)).child(
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().w(px(18.)))
            .child(div().flex_1().min_w(px(120.)).child(head("Name")))
            .children(LENGTHS.map(|(_, label)| div().w(px(88.)).child(head(label))))
            .child(div().w(px(28.))),
    );
    for (id, name, minutes) in fields {
        let Some(profile) = profiles.iter().find(|p| p.id == id).cloned() else { continue };
        let in_use = id == active;
        let use_id = id.clone();
        let remove_id = id.clone();
        let radio = div()
            .id(SharedString::from(format!("profile-use-{id}")))
            .size(px(16.))
            .rounded_full()
            .border_1()
            .border_color(if in_use { c.accent } else { c.input })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(in_use, |d| d.child(div().size(px(8.)).rounded_full().bg(c.accent)))
            .on_click(move |_, _, cx| {
                if crate::appearance::settings(cx).pomodoro_profile != use_id {
                    save("pomodoroProfile", SettingValue::Text(use_id.clone()), cx);
                }
            });
        let delete = div()
            .id(SharedString::from(format!("profile-delete-{id}")))
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .when(only, |d| d.opacity(0.4))
            .when(!only, |d| d.cursor_pointer().hover(|s| s.bg(c.hover)))
            .tooltip(::ui::tip(if only { "Keep at least one profile" } else { "Delete profile" }))
            .child(::ui::Icon::new("trash").color(c.muted_foreground))
            .when(!only, |d| {
                d.on_click(move |_, _, cx| {
                    let (profiles, active) = current_profiles(cx);
                    let rest: Vec<PomodoroProfile> = profiles.into_iter().filter(|p| p.id != remove_id).collect();
                    let next = (active == remove_id).then(|| rest[0].id.clone());
                    save_profiles(rest, next, cx);
                })
            });
        grid = grid.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().w(px(18.)).child(radio))
                .child(boxed(&name, 120., cx).flex_1().min_w(px(120.)))
                .children(minutes.iter().map(|input| {
                    div()
                        .w(px(88.))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(boxed(input, 64., cx))
                        .child(div().text_size(px(12.)).text_color(c.muted_foreground).child("min"))
                }))
                .child(delete),
        );
        let _ = profile;
    }
    let full = profiles.len() >= organize::pomodoro::MAX_PROFILES;
    let error = forms(cx).error.clone();
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(10.))
        .text_color(c.foreground)
        .child(grid)
        .child(small_button(c, "organize-profile-add", "Add profile").icon("plus").disabled(full).on_click(|_, _, cx| {
            let (mut profiles, active) = current_profiles(cx);
            let taken: std::collections::HashSet<String> = profiles.iter().map(|p| p.id.clone()).collect();
            let mut number = profiles.len() + 1;
            while taken.contains(&format!("profile-{number}")) {
                number += 1;
            }
            let base = profiles.iter().find(|p| p.id == active).cloned().unwrap_or_else(|| profiles[0].clone());
            profiles.push(PomodoroProfile {
                id: format!("profile-{number}"),
                name: format!("Profile {number}"),
                focus: base.focus,
                short: base.short,
                long: base.long,
            });
            save_profiles(profiles, None, cx);
        }))
        .children(error.map(|e| div().text_size(px(12.)).text_color(c.danger).child(e)))
        .into_any_element()
}
