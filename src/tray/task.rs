//! A task from the popover, typed or spoken, and the output it prints.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// What every task does, in one line under the controls: the tray runs
/// tasks in Drive only, after the user has said yes to it once.
pub const DRIVE_NOTE: &str =
    "Drive: glide uses your mouse and keyboard, across apps. Hands off; Esc twice stops it.";

/// A task to run against the brain.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskRequest {
    brain_url: String,
    input: TaskInput,
    /// The program name of the only app glide sees and acts in, e.g.
    /// `notepad`; None shares the full screen.
    app: Option<String>,
}

/// What the user asked: typed text, or a recording for the brain to hear.
#[derive(Debug, Clone, PartialEq)]
enum TaskInput {
    Text(String),
    Speech(PathBuf),
}

pub const EMPTY_TASK: &str = "Type a task first.";

impl TaskRequest {
    pub fn new(brain_url: &str, text: &str, app: &str) -> Result<Self, &'static str> {
        let text = text.trim();
        if text.is_empty() {
            return Err(EMPTY_TASK);
        }
        Ok(Self::with_input(
            brain_url,
            TaskInput::Text(text.to_string()),
            app,
        ))
    }

    /// A push to talk saved as a WAV file in the brain's format.
    pub fn spoken(brain_url: &str, wav: &Path, app: &str) -> Self {
        Self::with_input(brain_url, TaskInput::Speech(wav.to_path_buf()), app)
    }

    fn with_input(brain_url: &str, input: TaskInput, app: &str) -> Self {
        let app = app.trim();
        Self {
            brain_url: brain_url.to_string(),
            input,
            app: (!app.is_empty()).then(|| app.to_string()),
        }
    }

    /// How the task reads in the output: what was typed, or that it was spoken.
    /// What watches its output for the request and how it ended.
    pub fn watching(&self) -> super::recent::Watching {
        match &self.input {
            TaskInput::Text(text) => super::recent::Watching::typed(text),
            TaskInput::Speech(_) => super::recent::Watching::spoken(),
        }
    }

    pub fn echo(&self) -> String {
        match &self.input {
            TaskInput::Text(text) => format!("> {text}"),
            TaskInput::Speech(_) => "> (spoken)".into(),
        }
    }

    /// The `glide` command line that runs it.
    pub fn arguments(&self) -> Vec<String> {
        let mut arguments: Vec<String> = match &self.input {
            TaskInput::Text(text) => vec!["--text".into(), text.clone()],
            TaskInput::Speech(wav) => vec![
                "talk".into(),
                "--wav".into(),
                wav.to_string_lossy().into_owned(),
            ],
        };
        // The popover starts a task only after the user's yes to Drive.
        arguments.extend(
            [
                "--brain",
                &self.brain_url,
                "--mode",
                "drive",
                "--drive-consent",
            ]
            .map(String::from),
        );
        if let Some(app) = &self.app {
            arguments.extend(["--private".to_string(), app.clone()]);
        }
        arguments
    }
}

/// The line without the `[t=ms] ` that GLIDE_TIMES puts in front.
pub fn without_time(line: &str) -> &str {
    line.strip_prefix("[t=")
        .and_then(|rest| rest.split_once("] "))
        .map_or(line, |(_, line)| line)
}

/// What the brain said to the user, in a task's output line: Guide's
/// answer, or a word along the way.
pub fn reply_in(line: &str) -> Option<&str> {
    without_time(line).strip_prefix("say: ")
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
    fn a_task_drives_with_the_users_consent_against_the_brain() {
        let task =
            TaskRequest::new("ws://127.0.0.1:5000/v1/session", "  open notepad ", " ").unwrap();
        assert_eq!(
            task.arguments(),
            [
                "--text",
                "open notepad",
                "--brain",
                "ws://127.0.0.1:5000/v1/session",
                "--mode",
                "drive",
                "--drive-consent"
            ]
        );
        assert_eq!(task.echo(), "> open notepad");
    }

    #[test]
    fn a_spoken_task_runs_glide_talk_with_the_recording_in_one_app() {
        let wav = Path::new(r"C:\glide\voice\talk.wav");
        let task = TaskRequest::spoken("ws://x", wav, " notepad ");
        assert_eq!(
            task.arguments(),
            [
                "talk",
                "--wav",
                r"C:\glide\voice\talk.wav",
                "--brain",
                "ws://x",
                "--mode",
                "drive",
                "--drive-consent",
                "--private",
                "notepad"
            ]
        );
        assert_eq!(task.echo(), "> (spoken)");
    }

    #[test]
    fn a_blank_task_is_refused() {
        assert_eq!(TaskRequest::new("ws://x", "   \r\n", ""), Err(EMPTY_TASK));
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
