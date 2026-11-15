//! MIDI input through CoreMIDI, as the Electron applet's Web MIDI session
//! listens (`connect` and `listen` in `src/piano/session.ts`): every source
//! is heard, sources plugged in later are picked up and unplugged ones let
//! go (CoreMIDI's setup notifications), System Exclusive is never asked for
//! and nothing is ever sent.
//!
//! - **Latency:** CoreMIDI calls the input port's block on its own
//!   high-priority thread with each packet list; messages are parsed there
//!   (running status included) and handed to the sink at once, stamped with
//!   the packet's host time in milliseconds ([`host_ms`]), the clock the
//!   recording and the trail use.
//! - **Notifications** arrive on the run loop that was current when
//!   [`MidiInput::start`] ran, so the app starts it on the main thread.
//! - **Tests** use [`VirtualKeyboard`], a CoreMIDI virtual source the test
//!   creates and plays into, so no keyboard is needed.

use crate::model::{MidiEvent, parse_midi, split_messages};
use coremidi::{Client, InputPort, Notification, PacketBuffer, PacketList, Source, Sources, VirtualSource};
use std::sync::{Arc, Mutex, OnceLock};

/// Called with each key or pedal event and its time.
pub type EventSink = Arc<dyn Fn(MidiEvent, f64) + Send + Sync>;
/// Called with the connected devices' names whenever they change.
pub type DevicesSink = Arc<dyn Fn(Vec<String>) + Send + Sync>;

#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn mach_timebase_info(info: *mut Timebase) -> i32;
    fn mach_absolute_time() -> u64;
}

fn timebase() -> (u64, u64) {
    static BASE: OnceLock<(u64, u64)> = OnceLock::new();
    *BASE.get_or_init(|| {
        let mut info = Timebase { numer: 0, denom: 0 };
        unsafe { mach_timebase_info(&mut info) };
        if info.denom == 0 { (1, 1) } else { (info.numer as u64, info.denom as u64) }
    })
}

/// Host time as milliseconds.
pub fn host_to_ms(host: u64) -> f64 {
    let (numer, denom) = timebase();
    (host as f64) * numer as f64 / denom as f64 / 1_000_000.
}

/// Now, on the clock MIDI packets are stamped with, in milliseconds.
pub fn host_ms() -> f64 {
    host_to_ms(unsafe { mach_absolute_time() })
}

fn device_name(source: &Source) -> String {
    source
        .display_name()
        .or_else(|| source.name())
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "MIDI device".into())
}

struct Connections {
    port: InputPort,
    /// Connected sources by unique id.
    connected: Vec<(u32, Source)>,
    devices: Vec<String>,
}

fn reconnect(connections: &Mutex<Connections>, devices: &DevicesSink) {
    let mut c = connections.lock().unwrap();
    let present: Vec<(u32, Source)> = Sources.into_iter().map(|s| (s.unique_id().unwrap_or(0), s)).collect();
    let gone: Vec<(u32, Source)> = c.connected.iter().filter(|(id, _)| !present.iter().any(|(p, _)| p == id)).cloned().collect();
    for (_, source) in &gone {
        let _ = c.port.disconnect_source(source);
    }
    c.connected.retain(|(id, _)| present.iter().any(|(p, _)| p == id));
    for (id, source) in &present {
        if !c.connected.iter().any(|(known, _)| known == id) {
            match c.port.connect_source(source) {
                Ok(()) => c.connected.push((*id, source.clone())),
                Err(status) => log::warn!("piano: couldn't listen to {}: {status}", device_name(source)),
            }
        }
    }
    let names: Vec<String> = c.connected.iter().map(|(_, s)| device_name(s)).collect();
    if names != c.devices {
        c.devices = names.clone();
        drop(c);
        devices(names);
    }
}

/// Listening to every MIDI source.
pub struct MidiInput {
    _client: Client,
    connections: Arc<Mutex<Connections>>,
    devices: DevicesSink,
}

impl MidiInput {
    /// Starts listening; call on a thread whose run loop runs (the main
    /// thread), where CoreMIDI's notifications arrive.
    pub fn start(name: &str, events: EventSink, devices: DevicesSink) -> Result<MidiInput, String> {
        let slot: Arc<OnceLock<Arc<Mutex<Connections>>>> = Arc::default();
        let (notified, notify_devices) = (slot.clone(), devices.clone());
        let client = Client::new_with_notifications(name, move |notification: &Notification| {
            if matches!(
                notification,
                Notification::SetupChanged
                    | Notification::ObjectAdded(_)
                    | Notification::ObjectRemoved(_)
                    | Notification::PropertyChanged(_)
            ) && let Some(connections) = notified.get()
            {
                reconnect(connections, &notify_devices);
            }
        })
        .map_err(|status| format!("MIDI isn’t available here ({status})."))?;
        let port = client
            .input_port(&format!("{name} input"), move |packets: &PacketList| {
                for packet in packets.iter() {
                    let stamp = packet.timestamp();
                    let at = if stamp == 0 { host_ms() } else { host_to_ms(stamp) };
                    for message in split_messages(packet.data()) {
                        if let Some(event) = parse_midi(&message) {
                            events(event, at);
                        }
                    }
                }
            })
            .map_err(|status| format!("MIDI access was refused ({status})."))?;
        let connections = Arc::new(Mutex::new(Connections { port, connected: Vec::new(), devices: Vec::new() }));
        let _ = slot.set(connections.clone());
        let input = MidiInput { _client: client, connections, devices };
        input.refresh();
        // The first list, even when empty, so the view leaves "Looking for MIDI devices…".
        if input.devices().is_empty() {
            (input.devices)(Vec::new());
        }
        Ok(input)
    }

    /// Connects to sources that appeared and lets go of those that left.
    pub fn refresh(&self) {
        reconnect(&self.connections, &self.devices);
    }

    pub fn devices(&self) -> Vec<String> {
        self.connections.lock().unwrap().devices.clone()
    }
}

/// A stand-in keyboard for tests: a CoreMIDI virtual source.
pub struct VirtualKeyboard {
    _client: Client,
    source: VirtualSource,
}

impl VirtualKeyboard {
    pub fn new(name: &str) -> Result<VirtualKeyboard, String> {
        let client = Client::new(&format!("{name} client")).map_err(|s| format!("no MIDI client ({s})"))?;
        let source = client.virtual_source(name).map_err(|s| format!("no virtual source ({s})"))?;
        Ok(VirtualKeyboard { _client: client, source })
    }

    /// Plays MIDI bytes as the keyboard would, stamped now.
    pub fn send(&self, bytes: &[u8]) -> Result<(), String> {
        self.source.received(&PacketBuffer::new(0, bytes)).map_err(|s| format!("not sent ({s})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn hears_a_virtual_keyboard() {
        let (tx, rx) = mpsc::channel::<(MidiEvent, f64)>();
        let tx = Mutex::new(tx);
        let devices: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = devices.clone();
        let input = MidiInput::start(
            "Notolibra piano test",
            Arc::new(move |event, at| {
                let _ = tx.lock().unwrap().send((event, at));
            }),
            Arc::new(move |names| *seen.lock().unwrap() = names),
        )
        .expect("CoreMIDI");
        let keyboard = VirtualKeyboard::new("Notolibra Test Piano").unwrap();
        // No run loop runs here, so look again by hand (the app hears the notification).
        let mut found = false;
        for _ in 0..50 {
            input.refresh();
            if devices.lock().unwrap().iter().any(|d| d == "Notolibra Test Piano") {
                found = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(found, "the virtual keyboard is connected: {:?}", devices.lock().unwrap());
        let before = host_ms();
        keyboard.send(&[0x90, 60, 90, 64, 80]).unwrap();
        keyboard.send(&[0xb0, 64, 127]).unwrap();
        let mut got = Vec::new();
        while got.len() < 3 {
            let (event, at) = rx.recv_timeout(Duration::from_secs(2)).expect("the events arrive");
            assert!(at >= before - 1. && at <= host_ms() + 1., "stamped on the host clock");
            got.push(event);
        }
        assert_eq!(
            got,
            [MidiEvent::On { note: 60, velocity: 90 }, MidiEvent::On { note: 64, velocity: 80 }, MidiEvent::Pedal { down: true }]
        );
        drop(keyboard);
        let mut gone = false;
        for _ in 0..50 {
            input.refresh();
            if !devices.lock().unwrap().iter().any(|d| d == "Notolibra Test Piano") {
                gone = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(gone, "an unplugged keyboard is let go");
    }
}
