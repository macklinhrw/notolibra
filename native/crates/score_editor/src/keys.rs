//! Dorico 5.1's default key commands (its Quick Reference Poster, August
//! 2024; docs/sheet-music.md), macOS keys, as editor actions.

use gpui_kit::Keystroke;
use score::edit::{Command, Direction, Popover, Transpose};

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Command(Command),
    Popover(Popover),
    /// Space outside note input: play or stop.
    Play,
    /// ⇧Space: from the start.
    PlayFromStart,
}

/// What a keystroke does; `input` while note input is on.
pub fn action(keystroke: &Keystroke, input: bool) -> Option<Action> {
    let m = &keystroke.modifiers;
    let key = keystroke.key.as_str();
    let typed = keystroke.key_char.as_deref().unwrap_or("");
    let command = |c: Command| Some(Action::Command(c));
    if m.platform {
        return match (key, m.shift) {
            ("up", false) if m.alt => command(Command::Transpose { how: Transpose::Octave, by: 1 }),
            ("down", false) if m.alt => command(Command::Transpose { how: Transpose::Octave, by: -1 }),
            ("z", false) => command(Command::Undo),
            ("z", true) => command(Command::Redo),
            ("a", false) => command(Command::SelectAll),
            _ => None,
        };
    }
    // Letters: pitches (⌥⇧ above, ⌃ below); popovers on ⇧.
    if key.len() == 1 && key.chars().all(|c| c.is_ascii_lowercase()) {
        let letter = key.chars().next().unwrap();
        if let Some(step) = "cdefgab".find(letter)
            && input
            && !(m.shift && !m.alt)
        {
            let direction = if m.alt && m.shift {
                Direction::Above
            } else if m.control {
                Direction::Below
            } else {
                Direction::Nearest
            };
            return command(Command::Pitch { step: step as i32, direction });
        }
        if m.shift && !m.alt && !m.control {
            return match letter {
                'n' => command(Command::StartInput),
                's' => command(Command::SlurEnd),
                'k' => Some(Action::Popover(Popover::Key)),
                'm' => Some(Action::Popover(Popover::Time)),
                'c' => Some(Action::Popover(Popover::Clef)),
                'd' => Some(Action::Popover(Popover::Dynamic)),
                't' => Some(Action::Popover(Popover::Tempo)),
                _ => None,
            };
        }
        if m.alt || m.control {
            return None;
        }
        return match letter {
            'q' => command(Command::ToggleChord),
            't' => command(Command::Tie),
            's' => command(Command::SlurStart),
            'r' => command(Command::Repeat),
            'p' => Some(Action::Play),
            _ => None,
        };
    }
    match key {
        "escape" => return command(Command::Escape),
        "enter" if input => return command(Command::Escape),
        "space" if m.shift => return Some(Action::PlayFromStart),
        "space" => return if input { command(Command::Advance) } else { Some(Action::Play) },
        "backspace" | "delete" => return command(Command::Delete),
        "left" | "right" => {
            let by = if key == "left" { -1 } else { 1 };
            return if m.alt { command(Command::Shift(by)) } else { command(Command::Move { by, extend: m.shift }) };
        }
        "up" | "down" => {
            let by = if key == "up" { 1 } else { -1 };
            return if m.alt && m.shift {
                command(Command::Transpose { how: Transpose::Chromatic, by })
            } else if m.alt {
                command(Command::Transpose { how: Transpose::Step, by })
            } else if input {
                command(Command::Staff(-by))
            } else {
                None
            };
        }
        _ => {}
    }
    // ⌥- ⌥=: respell.
    if m.alt && (key == "-" || key == "=") {
        return command(Command::Respell(if key == "-" { -1 } else { 1 }));
    }
    if m.alt || m.control {
        return None;
    }
    if let Some(digit) = key.chars().next().and_then(|c| c.to_digit(10))
        && key.len() == 1
        && !m.shift
    {
        return command(match digit {
            0 => Command::Accidental(0),
            n => Command::Duration(n as u8),
        });
    }
    // Punctuation by what it types (layouts differ).
    match typed {
        "." => command(Command::ToggleDot),
        "-" => command(Command::Accidental(-1)),
        "=" => command(Command::Accidental(1)),
        "," => command(Command::ToggleRests),
        ";" => command(Command::TupletStart),
        ":" => command(Command::TupletStop),
        "<" => command(Command::Crescendo),
        ">" => command(Command::Diminuendo),
        "[" => command(Command::Articulation("acc")),
        "]" => command(Command::Articulation("stacc")),
        "\\" => command(Command::Articulation("ten")),
        "{" => command(Command::Articulation("marc")),
        "}" => command(Command::Articulation("stacciss")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str, input: bool) -> Option<Action> {
        action(&Keystroke::parse(text).unwrap(), input)
    }

    #[test]
    fn dorico_keys() {
        assert_eq!(key("shift-n", false), Some(Action::Command(Command::StartInput)));
        assert_eq!(key("g", true), Some(Action::Command(Command::Pitch { step: 4, direction: Direction::Nearest })));
        assert_eq!(key("alt-shift-g", true), Some(Action::Command(Command::Pitch { step: 4, direction: Direction::Above })));
        assert_eq!(key("ctrl-g", true), Some(Action::Command(Command::Pitch { step: 4, direction: Direction::Below })));
        assert_eq!(key("g", false), None);
        assert_eq!(key("6", true), Some(Action::Command(Command::Duration(6))));
        assert_eq!(key("0", true), Some(Action::Command(Command::Accidental(0))));
        assert_eq!(key("space", true), Some(Action::Command(Command::Advance)));
        assert_eq!(key("space", false), Some(Action::Play));
        assert_eq!(key("alt-up", false), Some(Action::Command(Command::Transpose { how: Transpose::Step, by: 1 })));
        assert_eq!(key("alt-shift-down", false), Some(Action::Command(Command::Transpose { how: Transpose::Chromatic, by: -1 })));
        assert_eq!(key("alt-cmd-up", false), Some(Action::Command(Command::Transpose { how: Transpose::Octave, by: 1 })));
        assert_eq!(key("shift-d", false), Some(Action::Popover(Popover::Dynamic)));
        assert_eq!(key("cmd-z", false), Some(Action::Command(Command::Undo)));
        assert_eq!(key("cmd-shift-z", false), Some(Action::Command(Command::Redo)));
    }
}
