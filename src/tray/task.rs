//! A task from the popover, typed or spoken, and the output it prints.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// How far glide may go. Drive (the user's own mouse and keyboard, across
/// apps) runs only after the user has said yes to it once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TaskMode {
    DryRun,
    Guide,
    Background,
    Drive,
}

impl TaskMode {
    pub const ALL: [TaskMode; 4] = [
        TaskMode::DryRun,
        TaskMode::Guide,
        TaskMode::Background,
        TaskMode::Drive,
    ];

    pub fn name(self) -> &'static str {
        match self {
            TaskMode::DryRun => "Dry run",
            TaskMode::Guide => "Guide",
            TaskMode::Background => "Background",
            TaskMode::Drive => "Drive",
        }
    }

    /// What the mode does, in one line under the controls.
    pub fn note(self) -> &'static str {
        match self {
            TaskMode::DryRun => {
                "Dry run: glide shows what it would do. Nothing is clicked or typed."
            }
            TaskMode::Guide => "Guide: glide explains and points. It never clicks or types.",
            TaskMode::Background => {
                "Background: glide clicks and types in the app named. Esc twice stops it."
            }
            TaskMode::Drive => {
                "Drive: glide uses your mouse and keyboard, across apps. Hands off; Esc twice stops it."
            }
        }
    }

    /// The mode of a Freefall `--mode` value.
    pub fn from_flag(flag: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.flag() == flag)
    }

    /// The Freefall client's `--mode` value.
    pub fn flag(self) -> &'static str {
        match self {
            TaskMode::DryRun => "dry-run",
            TaskMode::Guide => "guide",
            TaskMode::Background => "background",
            TaskMode::Drive => "drive",
        }
    }
}

/// A task to run against the brain.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskRequest {
    brain_url: String,
    input: TaskInput,
    mode: TaskMode,
    /// The program name of the only app glide sees (and, in Background,
    /// acts in), e.g. `notepad`; None shares the full screen.
    app: Option<String>,
}

/// What the user asked: typed text, a recording for the brain to hear, or
/// a Live conversation, which runs until it is stopped.
#[derive(Debug, Clone, PartialEq)]
enum TaskInput {
    Text(String),
    Speech(PathBuf),
    Live,
}

/// How long a task may run. The client's own default, 30 s, cut Drive
/// tasks of several steps short (up to 10 model turns, each waiting on the
/// model, plus a confirmation's minute); Stop and Esc twice end one sooner.
const TASK_SECONDS: u64 = 300;

pub const EMPTY_TASK: &str = "Type a task first.";
pub const LIVE_ECHO: &str =
    "> Live (preview): talk with glide; it sees what is shared. Esc twice (or Stop) ends it.";
pub const NEEDS_APP: &str = "Background works inside one app: name it first, e.g. notepad.";

impl TaskRequest {
    pub fn new(
        brain_url: &str,
        text: &str,
        mode: TaskMode,
        app: &str,
    ) -> Result<Self, &'static str> {
        let text = text.trim();
        if text.is_empty() {
            return Err(EMPTY_TASK);
        }
        Self::with_input(brain_url, TaskInput::Text(text.to_string()), mode, app)
    }

    /// A push to talk saved as a WAV file in the brain's format.
    pub fn spoken(
        brain_url: &str,
        wav: &Path,
        mode: TaskMode,
        app: &str,
    ) -> Result<Self, &'static str> {
        Self::with_input(brain_url, TaskInput::Speech(wav.to_path_buf()), mode, app)
    }

    /// A Live conversation (preview), in the chosen mode and app.
    pub fn live(brain_url: &str, mode: TaskMode, app: &str) -> Result<Self, &'static str> {
        Self::with_input(brain_url, TaskInput::Live, mode, app)
    }

    fn with_input(
        brain_url: &str,
        input: TaskInput,
        mode: TaskMode,
        app: &str,
    ) -> Result<Self, &'static str> {
        let app = app.trim();
        if app.is_empty() && mode == TaskMode::Background {
            return Err(NEEDS_APP);
        }
        Ok(Self {
            brain_url: brain_url.to_string(),
            input,
            mode,
            app: (!app.is_empty()).then(|| app.to_string()),
        })
    }

    /// How the task reads in the output: what was typed, or that it was spoken.
    /// What watches its output for the request and how it ended.
    pub fn watching(&self) -> super::recent::Watching {
        let watching = match &self.input {
            TaskInput::Text(text) => super::recent::Watching::typed(text),
            // A conversation is not one request with one outcome.
            TaskInput::Speech(_) | TaskInput::Live => super::recent::Watching::spoken(),
        };
        if self.mode == TaskMode::DryRun {
            watching.rehearsed()
        } else {
            watching
        }
    }

    pub fn echo(&self) -> String {
        match &self.input {
            TaskInput::Text(text) => format!("> {text}"),
            TaskInput::Speech(_) => "> (spoken)".into(),
            TaskInput::Live => LIVE_ECHO.into(),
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
            TaskInput::Live => vec!["live".into()],
        };
        arguments
            .extend(["--brain", &self.brain_url, "--mode", self.mode.flag()].map(String::from));
        // A conversation lasts until it is stopped.
        if self.input != TaskInput::Live {
            arguments.extend(["--seconds".to_string(), TASK_SECONDS.to_string()]);
        }
        if self.mode == TaskMode::Drive {
            // The popover starts Drive only after the user's yes.
            arguments.push("--drive-consent".into());
        }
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
    #[test]
    fn every_mode_reads_back_from_its_flag() {
        for mode in TaskMode::ALL {
            assert_eq!(TaskMode::from_flag(mode.flag()), Some(mode));
        }
        assert_eq!(TaskMode::from_flag("anything"), None);
    }

    use super::*;

    #[test]
    fn live_runs_until_stopped_in_the_chosen_mode_and_app() {
        let live = TaskRequest::live("ws://b", TaskMode::Drive, "notepad").unwrap();
        let arguments = live.arguments();
        assert_eq!(arguments[0], "live");
        assert!(arguments.windows(2).any(|w| w == ["--mode", "drive"]));
        assert!(arguments.contains(&"--drive-consent".to_string()));
        assert!(arguments.windows(2).any(|w| w == ["--private", "notepad"]));
        assert!(!arguments.contains(&"--seconds".to_string()));
        assert_eq!(live.echo(), LIVE_ECHO);
        assert_eq!(
            TaskRequest::live("ws://b", TaskMode::Background, ""),
            Err(NEEDS_APP)
        );
    }

    #[test]
    fn a_task_runs_in_its_mode_against_the_brain() {
        let task = TaskRequest::new(
            "ws://127.0.0.1:5000/v1/session",
            "  open notepad ",
            TaskMode::DryRun,
            " ",
        )
        .unwrap();
        assert_eq!(
            task.arguments(),
            [
                "--text",
                "open notepad",
                "--brain",
                "ws://127.0.0.1:5000/v1/session",
                "--mode",
                "dry-run",
                "--seconds",
                "300"
            ]
        );
        assert_eq!(task.echo(), "> open notepad");
    }

    #[test]
    fn drive_carries_the_users_consent_and_needs_no_app() {
        let task = TaskRequest::new("ws://x", "close notepad", TaskMode::Drive, "").unwrap();
        let arguments = task.arguments();
        assert!(arguments.windows(2).any(|w| w == ["--mode", "drive"]));
        assert!(arguments.contains(&"--drive-consent".to_string()));
        assert!(!arguments.contains(&"--private".to_string()));
    }

    #[test]
    fn a_spoken_task_runs_glide_talk_with_the_recording() {
        let wav = Path::new(r"C:\glide\voice\talk.wav");
        let task = TaskRequest::spoken("ws://x", wav, TaskMode::Guide, "notepad").unwrap();
        assert_eq!(
            task.arguments(),
            [
                "talk",
                "--wav",
                r"C:\glide\voice\talk.wav",
                "--brain",
                "ws://x",
                "--mode",
                "guide",
                "--seconds",
                "300",
                "--private",
                "notepad"
            ]
        );
        assert_eq!(task.echo(), "> (spoken)");
        assert_eq!(
            TaskRequest::spoken("ws://x", wav, TaskMode::Background, ""),
            Err(NEEDS_APP)
        );
    }

    #[test]
    fn a_blank_task_is_refused() {
        assert_eq!(
            TaskRequest::new("ws://x", "   \r\n", TaskMode::DryRun, ""),
            Err(EMPTY_TASK)
        );
    }

    #[test]
    fn background_needs_an_app_and_shares_only_it() {
        assert_eq!(
            TaskRequest::new("ws://x", "type hi", TaskMode::Background, ""),
            Err(NEEDS_APP)
        );
        let task =
            TaskRequest::new("ws://x", "type hi", TaskMode::Background, " notepad ").unwrap();
        assert_eq!(
            task.arguments()[4..],
            [
                "--mode",
                "background",
                "--seconds",
                "300",
                "--private",
                "notepad"
            ]
        );
    }

    #[test]
    fn guide_may_be_limited_to_one_app() {
        let task =
            TaskRequest::new("ws://x", "where is save?", TaskMode::Guide, "notepad").unwrap();
        assert_eq!(
            task.arguments()[4..],
            [
                "--mode",
                "guide",
                "--seconds",
                "300",
                "--private",
                "notepad"
            ]
        );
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
