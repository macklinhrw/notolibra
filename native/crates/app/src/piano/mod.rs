//! The Piano applet (`src/piano/`, docs/piano.md): a keyboard that lights
//! up with what's played on a MIDI keyboard, the chord held, a rising trail,
//! and Record, which keeps what's played as a plain-text note list in the
//! Piano folder. The model and CoreMIDI input are the `piano` crate.
//!
//! - [`Piano`]: one MIDI session per app, started when the applet first
//!   opens: every source is heard, keyboards plugged in later are picked up.
//!   CoreMIDI's thread updates the session and wakes the UI thread, which
//!   redraws the applet in the next frame; a recording keeps going while
//!   the applet is closed or in another tab.
//! - [`pane`]: the `piano` pane kind.
//! - [`check`]: the hidden end-to-end check (`NOTOLIBRA_PIANO_TEST=1`), with
//!   a CoreMIDI virtual keyboard standing in for a real one. Nothing ever
//!   makes a sound: the applet sends no MIDI and plays nothing.

pub mod check;
pub mod pane;

pub use pane::PianoPane;

use futures::StreamExt as _;
use gpui_kit::*;
use piano::session::{Access, Session};
use std::sync::{Arc, Mutex};

pub struct Piano {
    pub session: Arc<Mutex<Session>>,
    #[cfg(target_os = "macos")]
    _input: Option<piano::midi::MidiInput>,
    _wake: Task<()>,
}

struct Global_(Option<Entity<Piano>>);

impl Global for Global_ {}

/// Now, on the clock the session's events are stamped with (ms).
pub fn now_ms() -> f64 {
    #[cfg(target_os = "macos")]
    {
        piano::midi::host_ms()
    }
    #[cfg(not(target_os = "macos"))]
    {
        use std::sync::OnceLock;
        static START: OnceLock<std::time::Instant> = OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.
    }
}

impl Piano {
    /// The app's session, connecting to MIDI the first time (`connect`).
    pub fn get(cx: &mut App) -> Entity<Piano> {
        if let Some(Some(piano)) = cx.try_global::<Global_>().map(|g| g.0.clone()) {
            return piano;
        }
        let piano = cx.new(Piano::new);
        cx.set_global(Global_(Some(piano.clone())));
        piano
    }

    fn new(cx: &mut Context<Self>) -> Piano {
        let session = Arc::new(Mutex::new(Session::default()));
        // CoreMIDI's thread wakes this task; it redraws once for everything
        // that arrived meanwhile.
        let (wake, mut wakes) = futures::channel::mpsc::unbounded::<()>();
        let task = cx.spawn(async move |this: WeakEntity<Piano>, cx: &mut AsyncApp| {
            while wakes.next().await.is_some() {
                while wakes.try_recv().is_ok() {}
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let notify = Arc::new(move || {
            let _ = wake.unbounded_send(());
        });
        session.lock().unwrap().set_access(Access::Requesting);
        #[cfg(target_os = "macos")]
        let input = {
            let events_session = session.clone();
            let devices_session = session.clone();
            let (on_event, on_devices) = (notify.clone(), notify.clone());
            match piano::midi::MidiInput::start(
                "Notolibra",
                Arc::new(move |event, at| {
                    events_session.lock().unwrap().handle(event, at);
                    on_event();
                }),
                Arc::new(move |devices| {
                    let mut session = devices_session.lock().unwrap();
                    session.set_devices(devices);
                    if session.access != Access::Ready {
                        session.set_access(Access::Ready);
                    }
                    drop(session);
                    on_devices();
                }),
            ) {
                Ok(input) => {
                    session.lock().unwrap().set_access(Access::Ready);
                    Some(input)
                }
                Err(error) => {
                    log::warn!("piano: {error}");
                    session.lock().unwrap().set_access(if error.contains("refused") { Access::Denied } else { Access::Unsupported });
                    None
                }
            }
        };
        #[cfg(not(target_os = "macos"))]
        session.lock().unwrap().set_access(Access::Unsupported);
        #[cfg(not(target_os = "macos"))]
        let _ = notify;
        Piano {
            session,
            #[cfg(target_os = "macos")]
            _input: input,
            _wake: task,
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut Session) -> R) -> R {
        f(&mut self.session.lock().unwrap())
    }
}
