//! Every task the tray runs, written down: what was asked, each line its
//! `glide` process printed, and how it ended. When a task fails, the
//! brain's own log lines from while it ran are copied in too, as the
//! brain's reasons ("REFUSED ...", the gate's verdicts) are only there:
//! the popover shows just the last lines, and only of the latest task.
//!
//! Best effort: if the log cannot be written, the task runs all the same.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Past this size the log starts over, the old one kept beside it.
const MOST_BYTES: u64 = 1024 * 1024;
/// At most this much of the brain's log is copied for a failed task.
const MOST_BRAIN_BYTES: u64 = 64 * 1024;

pub struct TaskLog {
    file: Option<File>,
    started: Instant,
    brain_log: PathBuf,
    /// Where the brain's log ended when the task started.
    brain_log_from: u64,
    /// That log's first line, which says when its brain started: another
    /// one means the brain restarted (a model switch) and its log began
    /// again.
    brain_log_first: Option<String>,
}

impl TaskLog {
    /// `%LOCALAPPDATA%\glide\logs\tasks.log`.
    pub fn file() -> PathBuf {
        crate::data_folder().join("logs").join("tasks.log")
    }

    /// Start a task's entry in `log`, under `heading` (when, and what was
    /// asked).
    pub fn start(log: &Path, heading: &str, brain_log: &Path) -> Self {
        let mut file = open_fresh(log);
        if let Some(file) = file.as_mut() {
            let _ = writeln!(file, "\r\n=== {heading}\r");
        }
        Self {
            file,
            started: Instant::now(),
            brain_log: brain_log.to_path_buf(),
            brain_log_from: fs::metadata(brain_log).map_or(0, |m| m.len()),
            brain_log_first: first_line(brain_log),
        }
    }

    /// A line the task printed, with the time since it started.
    pub fn line(&mut self, line: &str) {
        let at = self.started.elapsed().as_secs_f64();
        if let Some(file) = self.file.as_mut() {
            let _ = writeln!(file, "{at:>7.1}s {}\r", line.trim_end());
        }
    }

    /// How the task ended; for one that failed, the brain's log meanwhile.
    pub fn finish(mut self, outcome: &str, failed: bool) {
        self.line(outcome);
        if !failed {
            return;
        }
        let brain = self.brain_lines();
        if let Some(file) = self.file.as_mut() {
            let _ = writeln!(file, "--- the brain's log meanwhile:\r");
            for line in brain.lines() {
                let _ = writeln!(file, "  {}\r", line.trim_end());
            }
        }
    }

    fn brain_lines(&self) -> String {
        let Ok(mut log) = File::open(&self.brain_log) else {
            return "(the brain's log could not be read)".into();
        };
        let end = log.metadata().map_or(0, |m| m.len());
        // Begun again, or shorter than at the start: the brain restarted.
        let begun_again = first_line(&self.brain_log) != self.brain_log_first;
        let start = if end < self.brain_log_from || begun_again {
            0
        } else {
            self.brain_log_from
        };
        let from = start.max(end.saturating_sub(MOST_BRAIN_BYTES));
        if end <= from || log.seek(SeekFrom::Start(from)).is_err() {
            return "(nothing)".into();
        }
        let mut bytes = Vec::new();
        let _ = log.take(end - from).read_to_end(&mut bytes);
        let lines = String::from_utf8_lossy(&bytes).into_owned();
        if begun_again {
            format!("(the brain restarted meanwhile: its lines before that are gone)\n{lines}")
        } else {
            lines
        }
    }
}

fn first_line(file: &Path) -> Option<String> {
    let mut start = [0u8; 256];
    let read = File::open(file).and_then(|mut f| f.read(&mut start)).ok()?;
    let start = String::from_utf8_lossy(&start[..read]).into_owned();
    start.lines().next().map(str::to_string)
}

/// The log for appending, started over (the old one kept as
/// `tasks.old.log`) once it is too big.
fn open_fresh(log: &Path) -> Option<File> {
    if fs::metadata(log).is_ok_and(|m| m.len() > MOST_BYTES) {
        let _ = fs::rename(log, log.with_extension("old.log"));
    }
    if let Some(folder) = log.parent() {
        let _ = fs::create_dir_all(folder);
    }
    OpenOptions::new().create(true).append(true).open(log).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("glide-task-log-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_task_is_written_with_its_lines_and_end() {
        let folder = folder("done");
        let (log, brain) = (
            folder.join("logs").join("tasks.log"),
            folder.join("brain.log"),
        );
        fs::write(&brain, "earlier brain line\n").unwrap();
        let mut task = TaskLog::start(&log, "2026-12-19 10:00:00 > open notepad", &brain);
        task.line("heard: open notepad");
        task.finish("(done)", false);
        let text = fs::read_to_string(&log).unwrap();
        assert!(
            text.contains("=== 2026-12-19 10:00:00 > open notepad"),
            "{text}"
        );
        assert!(text.contains("s heard: open notepad"), "{text}");
        assert!(text.contains("s (done)"), "{text}");
        assert!(!text.contains("brain"), "{text}");
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_failed_task_gets_the_brain_lines_from_while_it_ran() {
        let folder = folder("failed");
        let (log, brain) = (folder.join("tasks.log"), folder.join("brain.log"));
        fs::write(&brain, "before the task\n").unwrap();
        let task = TaskLog::start(&log, "> search mail", &brain);
        let mut brain_file = OpenOptions::new().append(true).open(&brain).unwrap();
        writeln!(brain_file, "  REFUSED type of 900 characters").unwrap();
        task.finish("(stopped, exit code 1)", true);
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.contains("REFUSED type of 900 characters"), "{text}");
        assert!(!text.contains("before the task"), "{text}");
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_brain_log_begun_again_is_read_from_its_start() {
        let folder = folder("restarted");
        let (log, brain) = (folder.join("tasks.log"), folder.join("brain.log"));
        fs::write(&brain, "brain started at 1\n".to_string() + &"x".repeat(50)).unwrap();
        let task = TaskLog::start(&log, "> open mail", &brain);
        // Longer than before, but begun again.
        let again = "brain started at 2\nnew brain: REFUSED click\n";
        fs::write(&brain, again.to_string() + &"y".repeat(100)).unwrap();
        task.finish("(stopped, exit code 1)", true);
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.contains("new brain: REFUSED click"), "{text}");
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_big_log_starts_over_and_keeps_the_old_one() {
        let folder = folder("big");
        let log = folder.join("tasks.log");
        fs::write(&log, vec![b'x'; MOST_BYTES as usize + 1]).unwrap();
        TaskLog::start(&log, "> next", &folder.join("brain.log")).finish("(done)", false);
        assert!(fs::metadata(&log).unwrap().len() < 1000);
        assert!(folder.join("tasks.old.log").exists());
        let _ = fs::remove_dir_all(folder);
    }
}
