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
}

impl Settings {
    /// Unknown lines are ignored, so older glides read newer files.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            if let Some(("model", value)) = line.split_once('=') {
                let value = value.trim();
                settings.model = (!value.is_empty()).then(|| value.to_string());
            }
        }
        settings
    }

    pub fn to_text(&self) -> String {
        self.model
            .as_ref()
            .map(|model| format!("model={model}\n"))
            .unwrap_or_default()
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
        };
        assert_eq!(Settings::parse(&settings.to_text()), settings);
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
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        let _ = fs::remove_dir_all(folder);
    }
}
