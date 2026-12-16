/// What the tray says about the brain.
#[derive(Debug, Clone, PartialEq)]
pub enum BrainStatus {
    Starting,
    Ready { url: String },
    Failed { reason: String },
}

/// Windows shows at most 127 UTF-16 units of a tray tooltip.
const TOOLTIP_UNITS: usize = 127;

impl BrainStatus {
    /// One line for the tray icon's tooltip.
    pub fn tooltip(&self) -> String {
        let text = match self {
            BrainStatus::Starting => "glide: starting the brain...".to_string(),
            BrainStatus::Ready { .. } => "glide: ready".to_string(),
            BrainStatus::Failed { reason } => {
                format!("glide: the brain failed: {}", first_line(reason))
            }
        };
        fit_units(&text, TOOLTIP_UNITS)
    }

    /// The status line at the top of the tray menu.
    pub fn menu_line(&self) -> String {
        match self {
            BrainStatus::Starting => "Starting the brain...".to_string(),
            BrainStatus::Ready { url } => format!("Brain ready at {url}"),
            BrainStatus::Failed { reason } => format!("Brain failed: {}", first_line(reason)),
        }
    }
}

/// What a message box says when the brain fails: the whole reason, which
/// the tooltip and menu cut to one line, and where the log is.
pub fn failure_message(reason: &str, log_file: &std::path::Path) -> String {
    format!("{reason}\n\nThe brain's log: {}", log_file.display())
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("")
}

/// `text` cut to `units` UTF-16 units, never inside a character.
fn fit_units(text: &str, units: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= units
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_status_reads_plainly() {
        assert_eq!(
            BrainStatus::Starting.tooltip(),
            "glide: starting the brain..."
        );
        let ready = BrainStatus::Ready {
            url: "ws://127.0.0.1:5000/v1/session".into(),
        };
        assert_eq!(ready.tooltip(), "glide: ready");
        assert_eq!(
            ready.menu_line(),
            "Brain ready at ws://127.0.0.1:5000/v1/session"
        );
    }

    #[test]
    fn a_failure_shows_its_first_line() {
        let failed = BrainStatus::Failed {
            reason: "no brain found. Looked for:\n  C:\\x".into(),
        };
        assert_eq!(
            failed.tooltip(),
            "glide: the brain failed: no brain found. Looked for:"
        );
        assert_eq!(
            failed.menu_line(),
            "Brain failed: no brain found. Looked for:"
        );
    }

    #[test]
    fn the_failure_message_keeps_every_line_and_names_the_log() {
        let message = failure_message(
            "the brain stopped while starting (exit code: 1):\nModuleNotFoundError: freefall",
            std::path::Path::new(r"C:\logs\brain.log"),
        );
        assert!(message.contains("ModuleNotFoundError: freefall"));
        assert!(message.ends_with(r"The brain's log: C:\logs\brain.log"));
    }

    #[test]
    fn a_long_tooltip_fits_windows_limit() {
        let failed = BrainStatus::Failed {
            reason: "é".repeat(300),
        };
        let tooltip = failed.tooltip();
        assert_eq!(tooltip.encode_utf16().count(), 127);
        let emoji = fit_units(&"😀".repeat(100), 127); // 2 units each
        assert_eq!(emoji.encode_utf16().count(), 126);
    }
}
