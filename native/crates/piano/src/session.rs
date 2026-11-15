//! What the keyboard is doing (`src/piano/session.ts`): the keys held and
//! their velocities, keys the sustain pedal holds after release, the pedal,
//! the recording, and the strokes the rising trail draws. One per app;
//! MIDI input ([`crate::midi`]) feeds it from CoreMIDI's thread, the applet
//! reads it on the UI thread. A recording keeps going while the applet is
//! closed or in another tab.

use crate::model::{MidiEvent, Played, Recorder};
use std::collections::{BTreeMap, BTreeSet};

/// `Access`: how far MIDI access got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Idle,
    Requesting,
    Unsupported,
    Denied,
    Ready,
}

/// A key's bar in the trail: from its press to its release (open while held).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub note: u8,
    pub velocity: u8,
    /// Milliseconds on the session's clock.
    pub start: f64,
    pub end: Option<f64>,
}

/// Armed at `armed_at`; it starts at the first key or pedal press.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recording {
    pub armed_at: f64,
    pub started_at: Option<f64>,
    pub notes: usize,
}

/// A finished take.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub played: Vec<Played>,
    /// Session-clock milliseconds of its first key or pedal press.
    pub started_at: f64,
    /// The one device heard, if only one is connected.
    pub device: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub access: Access,
    pub devices: Vec<String>,
    /// Keys down now, with their velocity.
    pub held: BTreeMap<u8, u8>,
    /// Keys released while the pedal holds them.
    pub sustained: BTreeSet<u8>,
    pub pedal: bool,
    pub recording: Option<Recording>,
    recorder: Option<Recorder>,
    pub strokes: Vec<Stroke>,
    /// Bumped with every change, so views redraw only when it moves.
    pub version: u64,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            access: Access::Idle,
            devices: Vec::new(),
            held: BTreeMap::new(),
            sustained: BTreeSet::new(),
            pedal: false,
            recording: None,
            recorder: None,
            strokes: Vec::new(),
            version: 0,
        }
    }
}

impl Session {
    /// `handle`: a key or pedal event at `at` (session-clock milliseconds).
    pub fn handle(&mut self, event: MidiEvent, at: f64) {
        match event {
            MidiEvent::On { note, velocity } => {
                self.held.insert(note, velocity);
                self.sustained.remove(&note);
                for stroke in self.strokes.iter_mut().filter(|s| s.note == note && s.end.is_none()) {
                    stroke.end = Some(at);
                }
                self.strokes.push(Stroke { note, velocity, start: at, end: None });
            }
            MidiEvent::Off { note } => {
                if self.held.remove(&note).is_none() {
                    return;
                }
                if self.pedal {
                    self.sustained.insert(note);
                }
                for stroke in self.strokes.iter_mut().filter(|s| s.note == note && s.end.is_none()) {
                    stroke.end = Some(at);
                }
            }
            MidiEvent::Pedal { down } => {
                if down == self.pedal {
                    return;
                }
                self.pedal = down;
                if !down {
                    self.sustained.clear();
                }
            }
        }
        if let Some(recorder) = &mut self.recorder {
            recorder.add(event, at);
            if let Some(recording) = &mut self.recording {
                recording.started_at = recorder.started_at();
                recording.notes = recorder.count();
            }
        }
        self.version += 1;
    }

    /// The devices heard now; with none, keys still down are let go.
    pub fn set_devices(&mut self, devices: Vec<String>) {
        if devices.is_empty() {
            self.held.clear();
            self.sustained.clear();
            self.pedal = false;
        }
        self.devices = devices;
        self.version += 1;
    }

    pub fn set_access(&mut self, access: Access) {
        self.access = access;
        self.version += 1;
    }

    /// `startRecording`.
    pub fn start_recording(&mut self, now: f64) {
        self.recorder = Some(Recorder::new());
        self.recording = Some(Recording { armed_at: now, started_at: None, notes: 0 });
        self.version += 1;
    }

    /// `stopRecording`: the take, or nothing if no key was played.
    pub fn stop_recording(&mut self, now: f64) -> Option<Take> {
        let recorder = self.recorder.take();
        self.recording = None;
        self.version += 1;
        let mut recorder = recorder?;
        let zero = recorder.started_at()?;
        let played = recorder.finish(now);
        if !played.iter().any(Played::is_note) {
            return None;
        }
        Some(Take { played, started_at: zero, device: (self.devices.len() == 1).then(|| self.devices[0].clone()) })
    }

    /// `discardRecording`.
    pub fn discard_recording(&mut self) {
        self.recorder = None;
        self.recording = None;
        self.version += 1;
    }

    /// `pruneStrokes`: drops strokes that ended before `before`.
    pub fn prune_strokes(&mut self, before: f64) {
        self.strokes.retain(|s| s.end.is_none_or(|end| end >= before));
    }

    /// What's sounding: keys down, and keys the pedal holds, low to high.
    pub fn sounding(&self) -> Vec<u8> {
        let mut notes: Vec<u8> = self.held.keys().copied().chain(self.sustained.iter().copied()).collect();
        notes.sort_unstable();
        notes.dedup();
        notes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_from_the_first_key_ends_held_keys_at_stop_and_returns_nothing_when_nothing_was_played() {
        let mut session = Session::default();
        session.start_recording(0.);
        assert_eq!(session.stop_recording(10.), None);
        session.start_recording(0.);
        session.handle(MidiEvent::On { note: 60, velocity: 70 }, 2000.);
        session.handle(MidiEvent::On { note: 67, velocity: 70 }, 2500.);
        session.handle(MidiEvent::Off { note: 60 }, 3000.);
        assert_eq!(session.recording.map(|r| (r.started_at, r.notes)), Some((Some(2000.), 2)));
        let take = session.stop_recording(4000.).unwrap();
        assert_eq!(
            take.played,
            [
                Played::Note { start: 0., length: 1., note: 60, velocity: 70 },
                Played::Note { start: 0.5, length: 1.5, note: 67, velocity: 70 }
            ]
        );
        assert!(session.strokes.iter().any(|s| s.note == 67 && s.end.is_none()));
        session.handle(MidiEvent::Off { note: 67 }, 4100.);
        session.start_recording(5000.);
        session.handle(MidiEvent::On { note: 62, velocity: 1 }, 5100.);
        session.discard_recording();
        assert_eq!(session.stop_recording(6000.), None);
    }

    #[test]
    fn the_pedal_holds_released_keys_until_it_comes_up() {
        let mut session = Session::default();
        session.set_devices(vec!["Test Piano".into()]);
        for note in [60, 64, 67] {
            session.handle(MidiEvent::On { note, velocity: 80 }, 0.);
        }
        session.handle(MidiEvent::Pedal { down: true }, 10.);
        session.handle(MidiEvent::Off { note: 64 }, 20.);
        assert!(session.sustained.contains(&64) && !session.held.contains_key(&64));
        session.handle(MidiEvent::On { note: 69, velocity: 60 }, 30.);
        assert_eq!(session.sounding(), [60, 64, 67, 69]);
        assert_eq!(crate::model::chord_name(session.sounding()).as_deref(), Some("C6"));
        session.handle(MidiEvent::Pedal { down: false }, 40.);
        assert!(session.sustained.is_empty());
        // Unplugging lets go of everything.
        session.set_devices(Vec::new());
        assert!(session.held.is_empty() && !session.pedal);
        session.prune_strokes(1000.);
        assert!(session.strokes.iter().all(|s| s.end.is_none()));
    }
}
