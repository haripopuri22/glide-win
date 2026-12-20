//! glide-win: an unofficial Windows desktop app for Freefall.
//!
//! The brain is Freefall's own (Python), started and stopped by the app.
//! Capture, accessibility, input and the session come from Freefall's
//! `freefall-windows` crate. This crate adds what the desktop app needs on
//! top of them.

pub mod brain;
pub mod cli;
pub mod doctor;
pub mod keys;
pub mod mic_test;
pub mod model;
pub mod overlay;
pub mod run_app;
pub mod run_brain;
pub mod run_key;
pub mod run_live;
pub mod run_mcp;
pub mod run_talk;
pub mod run_typed;
pub mod session;
pub mod settings;
pub mod tray;
pub mod voice;

use std::path::PathBuf;

pub const APP_NAME: &str = "glide";

/// `%LOCALAPPDATA%\glide`, or the temp folder without one: glide's logs and settings.
pub fn data_folder() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(APP_NAME)
}

pub fn version_line() -> String {
    format!(
        "{APP_NAME} {} (unofficial Windows app for Freefall; client {})",
        env!("CARGO_PKG_VERSION"),
        freefall_windows::CLIENT_NAME
    )
}

/// A task's output line, stamped with the wall clock in milliseconds when
/// `GLIDE_TIMES=1` is set (the desktop suite times tasks with it).
pub fn timed(line: &str) -> String {
    if std::env::var_os("GLIDE_TIMES").is_none() {
        return line.to_string();
    }
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!("[t={ms}] {line}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_line_says_the_app_is_unofficial() {
        let line = version_line();
        assert!(line.starts_with(&format!("glide {}", env!("CARGO_PKG_VERSION"))));
        assert!(line.contains("unofficial"));
        assert!(line.contains(freefall_windows::CLIENT_NAME));
    }
}
