//! glide-win: an unofficial Windows desktop app for Freefall.
//!
//! The brain is Freefall's own (Python), started and stopped by the app.
//! Capture, accessibility, input and the session come from Freefall's
//! `freefall-windows` crate. This crate adds what the desktop app needs on
//! top of them.

pub mod brain;
pub mod cli;
pub mod run_brain;
pub mod tray;

pub const APP_NAME: &str = "glide";

pub fn version_line() -> String {
    format!(
        "{APP_NAME} {} (unofficial Windows app for Freefall; client {})",
        env!("CARGO_PKG_VERSION"),
        freefall_windows::CLIENT_NAME
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_line_says_the_app_is_unofficial() {
        let line = version_line();
        assert!(line.starts_with("glide 0.0.1"));
        assert!(line.contains("unofficial"));
        assert!(line.contains(freefall_windows::CLIENT_NAME));
    }
}
