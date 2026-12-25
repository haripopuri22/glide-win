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
    /// glide's replies are not said aloud (`replies=silent`).
    pub silent_replies: bool,
    /// Hold-to-talk (Ctrl+Space) is turned off (`talk_key=off`).
    pub talk_key_off: bool,
    /// A plain Enter in a text box asks first (`enter_asks=on`). Off by
    /// default: a search box's Enter is most tasks' next step, and a box for
    /// each one stopped hands-free work. Send, Delete or Pay buttons,
    /// Ctrl+Enter and an Enter where focus is unknown ask either way.
    pub enter_asks: bool,
    /// Never ask before a step (`confirm=never`): sending, deleting, paying
    /// and closing apps run as any other step. Off unless set by hand: then
    /// only Esc twice stops a wrong step.
    pub never_ask: bool,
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
                Some(("replies", value)) => settings.silent_replies = value.trim() == "silent",
                Some(("talk_key", value)) => settings.talk_key_off = value.trim() == "off",
                Some(("confirm", value)) => {
                    settings.never_ask = value.trim().eq_ignore_ascii_case("never")
                }
                Some(("enter_asks", value)) => {
                    // Any value but "off" asks: a typo keeps the safety box.
                    settings.enter_asks = !value.trim().eq_ignore_ascii_case("off")
                }
                _ => {}
            }
        }
        settings
    }

    pub fn to_text(&self) -> String {
        let mut text = self
            .model
            .as_ref()
            .map(|model| format!("model={}\n", one_line(model)))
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
            text.push_str(&format!("mode={}\n", one_line(mode)));
        }
        if let Some(app) = &self.app {
            text.push_str(&format!("app={}\n", one_line(app)));
        }
        if self.silent_replies {
            text.push_str("replies=silent\n");
        }
        if self.talk_key_off {
            text.push_str("talk_key=off\n");
        }
        if self.never_ask {
            text.push_str("confirm=never\n");
        }
        if self.enter_asks {
            text.push_str("enter_asks=on\n");
        }
        text
    }

    /// A missing or unreadable file means nothing was chosen yet.
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .map(|bytes| Self::parse(&String::from_utf8_lossy(&bytes)))
            .unwrap_or_default()
    }

    /// Written whole to a file beside it, then put in its place: a crash
    /// mid-write leaves the old file, not half of a new one.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let new = path.with_extension("txt.new");
        fs::write(&new, self.to_text())?;
        if fs::rename(&new, path).is_err() {
            // Held open by another program (an indexer, an editor): write
            // it in place instead.
            let _ = fs::remove_file(&new);
            fs::write(path, self.to_text())?;
        }
        Ok(())
    }

    /// Change what is saved, and save it. A file that is there but cannot
    /// be read now is left as it is: saving over it would lose every other
    /// choice in it.
    pub fn update(path: &Path, change: impl FnOnce(&mut Self)) -> io::Result<()> {
        // Not UTF-8 (saved by an editor in another encoding) still reads.
        let mut settings = match fs::read(path) {
            Ok(bytes) => Self::parse(&String::from_utf8_lossy(&bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e),
        };
        change(&mut settings);
        settings.save(path)
    }
}

/// A value's first line: a line break in it would write other settings.
fn one_line(value: &str) -> &str {
    value.lines().next().unwrap_or_default()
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
    fn steps_are_asked_about_unless_confirm_is_never() {
        assert!(!Settings::parse("").never_ask);
        assert!(!Settings::parse("confirm=sometimes").never_ask);
        assert!(Settings::parse("confirm=Never").never_ask);
    }

    #[test]
    fn enter_asks_only_when_turned_on() {
        assert!(!Settings::parse("").enter_asks);
        assert!(!Settings::parse("enter_asks=off").enter_asks);
        assert!(!Settings::parse("enter_asks=OFF").enter_asks);
        assert!(Settings::parse("enter_asks=on").enter_asks);
        assert!(Settings::parse("enter_asks=yes").enter_asks);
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
    fn an_update_keeps_the_other_choices_and_skips_a_file_it_cannot_read() {
        let folder = std::env::temp_dir().join(format!("glide-update-{}", std::process::id()));
        let path = folder.join("settings.txt");
        Settings::update(&path, |s| s.agents = true).unwrap();
        Settings::update(&path, |s| s.mode = Some("guide".into())).unwrap();
        let saved = Settings::load(&path);
        assert!(saved.agents);
        assert_eq!(saved.mode.as_deref(), Some("guide"));
        assert!(!folder.join("settings.txt.new").exists());
        // Another encoding's bytes keep the rest of the file readable.
        fs::write(&path, b"agents=on\napp=Bloc-notes \xe9\n").unwrap();
        Settings::update(&path, |s| s.hands_free = true).unwrap();
        assert!(Settings::load(&path).agents);
        // A folder where the file should be: there, but not readable.
        let unreadable = folder.join("unreadable.txt");
        fs::create_dir_all(&unreadable).unwrap();
        assert!(Settings::update(&unreadable, |s| s.agents = true).is_err());
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_value_with_a_line_break_writes_no_other_setting() {
        let settings = Settings {
            app: Some("notepad\r\ndrive=allowed".into()),
            ..Settings::default()
        };
        let read = Settings::parse(&settings.to_text());
        assert_eq!(read.app.as_deref(), Some("notepad"));
        assert!(!read.drive_allowed);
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
            silent_replies: true,
            talk_key_off: true,
            enter_asks: true,
            never_ask: true,
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        let _ = fs::remove_dir_all(folder);
    }
}
