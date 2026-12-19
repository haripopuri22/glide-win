//! What the running tray started with, for `glide doctor`: whether it got
//! Ctrl+Space (or the user turned it off), and which model key names it
//! saw (names only, never values).
//! A tray keeps the environment it started with, so a key set later is
//! not the tray's until it starts again.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TalkKeyHold {
    /// The tray holds Ctrl+Space.
    Held,
    /// Another app has it.
    Taken,
    /// The user turned hold-to-talk off in the tray menu.
    Off,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrayState {
    pub talk_key: TalkKeyHold,
    pub keys: Vec<String>,
}

impl TrayState {
    pub fn parse(text: &str) -> Option<Self> {
        let mut talk_key = None;
        let mut keys = Vec::new();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("talk_key", value)) => {
                    talk_key = Some(match value.trim() {
                        "held" => TalkKeyHold::Held,
                        "off" => TalkKeyHold::Off,
                        _ => TalkKeyHold::Taken,
                    });
                }
                Some(("keys", value)) => {
                    keys = value
                        .split(',')
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .map(str::to_string)
                        .collect();
                }
                _ => {}
            }
        }
        Some(Self {
            talk_key: talk_key?,
            keys,
        })
    }

    pub fn to_text(&self) -> String {
        let talk_key = match self.talk_key {
            TalkKeyHold::Held => "held",
            TalkKeyHold::Taken => "taken",
            TalkKeyHold::Off => "off",
        };
        format!("talk_key={talk_key}\nkeys={}\n", self.keys.join(","))
    }

    /// Doctor only, so a failure to write is not worth stopping for.
    pub fn write(&self) {
        let _ = std::fs::create_dir_all(crate::data_folder());
        let _ = std::fs::write(file(), self.to_text());
    }

    /// What the tray wrote, if it wrote anything. Only meaningful while
    /// that tray runs.
    pub fn read() -> Option<Self> {
        Self::parse(&std::fs::read_to_string(file()).ok()?)
    }
}

/// Remove an earlier run's record.
pub fn forget() {
    let _ = std::fs::remove_file(file());
}

/// `%LOCALAPPDATA%\glide\tray-state.txt`.
pub fn file() -> PathBuf {
    crate::data_folder().join("tray-state.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_survives_a_round_trip() {
        let state = TrayState {
            talk_key: TalkKeyHold::Held,
            keys: vec!["OPENAI_API_KEY".into(), "GEMINI_API_KEY".into()],
        };
        assert_eq!(TrayState::parse(&state.to_text()), Some(state));
        for talk_key in [TalkKeyHold::Taken, TalkKeyHold::Off] {
            let none = TrayState {
                talk_key,
                keys: vec![],
            };
            assert_eq!(TrayState::parse(&none.to_text()), Some(none));
        }
    }

    #[test]
    fn a_file_without_the_talk_key_line_says_nothing() {
        assert_eq!(TrayState::parse("keys=OPENAI_API_KEY\n"), None);
    }
}
