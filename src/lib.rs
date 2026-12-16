//! glide-win: an unofficial Windows desktop app for Freefall.
//!
//! Capture, accessibility, input and the session come from Freefall's
//! `freefall-windows` crate. This crate adds what the desktop app needs on
//! top of it.

pub mod audio;
pub mod bench;

pub const APP_NAME: &str = "glide";

/// True when the command line asks only for the version.
pub fn is_version_request<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut args = args.into_iter();
    let first = args.next();
    let is_only_argument = args.next().is_none();
    is_only_argument && matches!(first.as_ref().map(AsRef::as_ref), Some("--version" | "-V"))
}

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
    fn version_flag_alone_is_a_version_request() {
        assert!(is_version_request(["--version"]));
        assert!(is_version_request(["-V"]));
    }

    #[test]
    fn task_arguments_are_not_a_version_request() {
        assert!(!is_version_request(Vec::<String>::new()));
        assert!(!is_version_request(["--text", "open notepad"]));
        assert!(!is_version_request(["--version", "--fake"]));
    }

    #[test]
    fn version_line_says_the_app_is_unofficial() {
        let line = version_line();
        assert!(line.starts_with("glide 0.0.1"));
        assert!(line.contains("unofficial"));
        assert!(line.contains(freefall_windows::CLIENT_NAME));
    }
}
