//! What the user chose, kept between runs in a small text file of
//! `name=value` lines. Keys are never stored here: they stay in the
//! environment.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Settings {
    /// The planner's Freefall spec, e.g. `openai:gpt-6-luna`.
    pub model: Option<String>,
    /// Whether other agents (Claude Code through `glide mcp`) may work
    /// through glide: the tray then keeps an app session connected.
    pub agents: bool,
    /// The user said yes, once, to Drive: glide may use their mouse and
    /// keyboard when they pick Drive.
    pub drive_allowed: bool,
    /// The tray listens for "Hey glide", on this computer, to take a
    /// request with no key held.
    pub hands_free: bool,
    /// The popover's mode last picked, by its Freefall name (`drive`).
    pub mode: Option<String>,
    /// The app named in the popover for the last task (`notepad`).
    pub app: Option<String>,
}

impl Settings {
    /// Unknown lines are ignored, so older glides read newer files.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("model", value)) => {
                    let value = value.trim();
                    settings.model = (!value.is_empty()).then(|| value.to_string());
                }
                Some(("agents", value)) => settings.agents = value.trim() == "on",
                Some(("drive", value)) => settings.drive_allowed = value.trim() == "allowed",
                Some(("hands_free", value)) => settings.hands_free = value.trim() == "on",
                Some(("mode", value)) => settings.mode = non_empty(value),
                Some(("app", value)) => settings.app = non_empty(value),
                _ => {}
            }
        }
        settings
    }

    pub fn to_text(&self) -> String {
        let mut text = self
            .model
            .as_ref()
            .map(|model| format!("model={model}\n"))
            .unwrap_or_default();
        if self.agents {
            text.push_str("agents=on\n");
        }
        if self.drive_allowed {
            text.push_str("drive=allowed\n");
        }
        if self.hands_free {
            text.push_str("hands_free=on\n");
        }
        if let Some(mode) = &self.mode {
            text.push_str(&format!("mode={mode}\n"));
        }
        if let Some(app) = &self.app {
            text.push_str(&format!("app={app}\n"));
        }
        text
    }

    /// A missing or unreadable file means nothing was chosen yet.
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(path, self.to_text())
    }
}

fn non_empty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

/// `%LOCALAPPDATA%\glide\settings.txt`.
pub fn settings_file() -> PathBuf {
    crate::data_folder().join("settings.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_survives_a_round_trip() {
        let settings = Settings {
            model: Some("openai:gpt-6-luna".into()),
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&settings.to_text()), settings);
    }

    #[test]
    fn agents_are_off_unless_turned_on() {
        assert!(!Settings::parse("model=fake:demo").agents);
        assert!(Settings::parse("agents=on").agents);
        assert!(!Settings::parse("agents=yes").agents);
        let on = Settings {
            agents: true,
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&on.to_text()), on);
    }

    #[test]
    fn hands_free_is_off_unless_turned_on() {
        assert!(!Settings::parse("agents=on").hands_free);
        assert!(Settings::parse("hands_free=on").hands_free);
        assert!(!Settings::parse("hands_free=yes").hands_free);
        let on = Settings {
            hands_free: true,
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&on.to_text()), on);
    }

    #[test]
    fn unknown_and_empty_lines_are_ignored() {
        let settings = Settings::parse("theme=dark\nmodel=\n\nother");
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn a_saved_file_loads_back_and_a_missing_one_is_empty() {
        let folder = std::env::temp_dir().join(format!("glide-settings-{}", std::process::id()));
        let path = folder.join("settings.txt");
        assert_eq!(Settings::load(&path), Settings::default());
        let settings = Settings {
            model: Some("fake:demo".into()),
            agents: true,
            drive_allowed: true,
            hands_free: true,
            mode: Some("drive".into()),
            app: Some("notepad".into()),
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        let _ = fs::remove_dir_all(folder);
    }
}
