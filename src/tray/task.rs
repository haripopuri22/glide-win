//! A task typed in the popover, and the output it prints.

use std::collections::VecDeque;

/// A task to run against the brain. Dry-run only for now: glide says what
/// it would do and clicks or types nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskRequest {
    brain_url: String,
    text: String,
}

pub const EMPTY_TASK: &str = "Type a task first.";

impl TaskRequest {
    pub fn new(brain_url: &str, text: &str) -> Result<Self, &'static str> {
        let text = text.trim();
        if text.is_empty() {
            return Err(EMPTY_TASK);
        }
        Ok(Self {
            brain_url: brain_url.to_string(),
            text: text.to_string(),
        })
    }

    /// The `glide` command line that runs it.
    pub fn arguments(&self) -> Vec<String> {
        [
            "--brain",
            &self.brain_url,
            "--text",
            &self.text,
            "--mode",
            "dry-run",
        ]
        .map(String::from)
        .to_vec()
    }
}

/// The last lines a task printed, as the output box shows them.
pub struct OutputLog {
    lines: VecDeque<String>,
    capacity: usize,
}

impl OutputLog {
    pub fn new(capacity: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            capacity,
        }
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }

    pub fn push(&mut self, line: &str) {
        if self.lines.len() == self.capacity {
            self.lines.pop_front();
        }
        self.lines.push_back(line.trim_end().to_string());
    }

    /// The lines joined with CRLF, which a Windows edit box needs.
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\r\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_runs_as_a_dry_run_against_the_brain() {
        let task = TaskRequest::new("ws://127.0.0.1:5000/v1/session", "  open notepad ").unwrap();
        assert_eq!(
            task.arguments(),
            [
                "--brain",
                "ws://127.0.0.1:5000/v1/session",
                "--text",
                "open notepad",
                "--mode",
                "dry-run"
            ]
        );
    }

    #[test]
    fn a_blank_task_is_refused() {
        assert_eq!(TaskRequest::new("ws://x", "   \r\n"), Err(EMPTY_TASK));
    }

    #[test]
    fn the_log_keeps_the_last_lines_with_windows_line_ends() {
        let mut log = OutputLog::new(2);
        log.push("one");
        log.push("two\r");
        log.push("three");
        assert_eq!(log.text(), "two\r\nthree");
        log.clear();
        assert_eq!(log.text(), "");
    }
}
