//! The user's recent tasks, kept by the tray so a follow-up ("reply to
//! that", "the one under it") knows what came before.
//!
//! Every task runs in a session of its own, so the brain forgets the last
//! one. Freefall's app sends the brain its user's memory at the start of a
//! session (`memory.set`): recent tasks and how they ended. glide does the
//! same with these, held in the tray's memory only, never written to disk,
//! as many and as old as Freefall's own follow-up history keeps.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Earlier tasks a new one sees, as Freefall's TASK_HISTORY.
const KEPT: usize = 6;
/// An earlier task is context for this long, as Freefall's HISTORY_TTL_S.
const CONTEXT_FOR: Duration = Duration::from_secs(30 * 60);
/// Freefall's MAX_MEMORY_CHARS: the brain refuses a longer memory.
pub const MEMORY_CHARS: usize = 2000;
/// A request or its outcome is cut to this many characters.
const PART_CHARS: usize = 280;

#[derive(Debug, Default)]
pub struct RecentTasks {
    tasks: VecDeque<(Instant, String, String)>,
}

impl RecentTasks {
    pub fn remember(&mut self, task: Finished, now: Instant) {
        self.forget_old(now);
        self.tasks
            .push_back((now, cut(&task.request), cut(&task.outcome)));
        while self.tasks.len() > KEPT {
            self.tasks.pop_front();
        }
    }

    /// The memory for a new session, oldest first; empty when nothing
    /// recent is left.
    pub fn as_memory(&mut self, now: Instant) -> String {
        self.forget_old(now);
        const HEADING: &str = "Recent tasks:\n";
        // Newest first, so those are kept when not all fit; listed oldest first.
        let mut lines = Vec::new();
        let mut room = MEMORY_CHARS - HEADING.len();
        for (_, request, outcome) in self.tasks.iter().rev() {
            let line = format!("- The user asked: {request}. It ended: {outcome}\n");
            let length = line.chars().count();
            if length <= room {
                room -= length;
                lines.push(line);
            }
        }
        if lines.is_empty() {
            return String::new();
        }
        lines.reverse();
        HEADING.to_string() + &lines.concat()
    }

    fn forget_old(&mut self, now: Instant) {
        self.tasks
            .retain(|(at, _, _)| now.saturating_duration_since(*at) < CONTEXT_FOR);
    }
}

fn cut(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.char_indices().nth(PART_CHARS) {
        Some((end, _)) => format!("{}...", &words[..end]),
        None => words,
    }
}

/// A finished task: what was asked, and how it ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    pub request: String,
    pub outcome: String,
}

/// Reads a running task's output for what was asked and how it ended.
#[derive(Debug, Default)]
pub struct Watching {
    /// A dry run: nothing it "did" happened.
    rehearsed: bool,
    request: Option<String>,
    done: Option<String>,
    answer: Option<String>,
    last: Option<String>,
}

impl Watching {
    /// A typed task: its text is the request.
    pub fn typed(text: &str) -> Self {
        Self {
            request: Some(text.to_string()),
            ..Self::default()
        }
    }

    /// A spoken task: the request is what the brain heard.
    pub fn spoken() -> Self {
        Self::default()
    }

    /// The task is a dry run: what it ends with is only planned.
    pub fn rehearsed(self) -> Self {
        Self {
            rehearsed: true,
            ..self
        }
    }

    pub fn line(&mut self, line: &str) {
        let line = without_time(line);
        if let Some(heard) = line.strip_prefix("heard: ") {
            self.request.get_or_insert_with(|| heard.to_string());
        } else if let Some(done) = line.strip_prefix("done: ") {
            self.done = Some(done.to_string());
        } else if let Some(answer) = line.strip_prefix("say: ") {
            // Guide's answer, or what the brain told the user.
            self.answer = Some(answer.to_string());
        } else if !line.trim().is_empty() {
            self.last = Some(line.to_string());
        }
    }

    /// The task as it ended; None when nothing was asked (speech that was
    /// not heard).
    pub fn finished(self, succeeded: bool) -> Option<Finished> {
        let outcome = match (succeeded, self.done, self.answer, self.last) {
            (true, Some(done), _, _) => format!("done: {done}"),
            (true, None, Some(answer), _) => format!("answered: {answer}"),
            (true, None, None, _) => "done".into(),
            // Whatever it said before, a task that failed did not finish.
            (false, _, _, Some(last)) => format!("stopped: {last}"),
            (false, _, _, None) => "stopped".into(),
        };
        let outcome = if self.rehearsed {
            format!("(dry run: nothing was really done) {outcome}")
        } else {
            outcome
        };
        Some(Finished {
            request: self.request?,
            outcome,
        })
    }
}

/// The line without the `[t=ms] ` that GLIDE_TIMES puts in front.
fn without_time(line: &str) -> &str {
    line.strip_prefix("[t=")
        .and_then(|rest| rest.split_once("] "))
        .map_or(line, |(_, line)| line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finished(request: &str, outcome: &str) -> Finished {
        Finished {
            request: request.into(),
            outcome: outcome.into(),
        }
    }

    #[test]
    fn a_new_task_sees_the_recent_ones_oldest_first() {
        let now = Instant::now();
        let mut recent = RecentTasks::default();
        assert_eq!(recent.as_memory(now), "");
        recent.remember(finished("open mail", "done: Mail is open"), now);
        recent.remember(
            finished("check Kylie's last message", "done: it says hi"),
            now,
        );
        assert_eq!(
            recent.as_memory(now),
            "Recent tasks:\n\
             - The user asked: open mail. It ended: done: Mail is open\n\
             - The user asked: check Kylie's last message. It ended: done: it says hi\n"
        );
    }

    #[test]
    fn only_the_last_six_from_the_last_half_hour_are_kept() {
        let start = Instant::now();
        let mut recent = RecentTasks::default();
        for n in 0..8 {
            recent.remember(finished(&format!("task {n}"), "done"), start);
        }
        let memory = recent.as_memory(start);
        assert!(!memory.contains("task 1."), "{memory}");
        assert!(
            memory.contains("task 2.") && memory.contains("task 7."),
            "{memory}"
        );
        assert_eq!(recent.as_memory(start + CONTEXT_FOR), "");
    }

    #[test]
    fn the_memory_fits_what_the_brain_accepts() {
        let now = Instant::now();
        let mut recent = RecentTasks::default();
        let long = "word ".repeat(400);
        for _ in 0..KEPT {
            recent.remember(finished(&long, &long), now);
        }
        let memory = recent.as_memory(now);
        assert!(memory.chars().count() <= MEMORY_CHARS);
        assert!(memory.contains("..."));
    }

    #[test]
    fn a_spoken_task_is_what_was_heard_and_how_it_ended() {
        let mut watching = Watching::spoken();
        for line in [
            "> (spoken)",
            "heard: Open Notepad.",
            "c_1 ok=true",
            "done: Opened Notepad",
        ] {
            watching.line(line);
        }
        assert_eq!(
            watching.finished(true),
            Some(finished("Open Notepad.", "done: Opened Notepad"))
        );
    }

    #[test]
    fn an_answer_is_how_a_question_ended() {
        let mut watching = Watching::typed("who wrote last?");
        watching.line("say: Kailee Himes.");
        assert_eq!(
            watching.finished(true),
            Some(finished("who wrote last?", "answered: Kailee Himes."))
        );
    }

    #[test]
    fn done_wins_over_an_answer_and_a_failure_is_a_stop() {
        let mut watching = Watching::typed("open mail");
        watching.line("done: Mail is open");
        watching.line("say: Which account?");
        assert_eq!(
            watching.finished(true),
            Some(finished("open mail", "done: Mail is open"))
        );
        let mut watching = Watching::typed("open mail");
        watching.line("say: Which account?");
        watching.line("task stopped");
        assert_eq!(
            watching.finished(false),
            Some(finished("open mail", "stopped: task stopped"))
        );
    }

    #[test]
    fn a_long_newest_task_does_not_hide_the_ones_that_fit() {
        let now = Instant::now();
        let mut recent = RecentTasks::default();
        recent.remember(finished("open mail", "done"), now);
        // 280 four-byte characters a part: about 2,200 bytes, 560 characters.
        let wide = "\u{1F600}".repeat(400);
        recent.remember(finished(&wide, &wide), now);
        let memory = recent.as_memory(now);
        assert!(memory.contains("open mail"), "{memory}");
        assert!(memory.chars().count() <= MEMORY_CHARS);
    }

    #[test]
    fn timed_lines_are_read_too() {
        let mut watching = Watching::spoken();
        watching.line("[t=812] heard: Open Notepad.");
        watching.line("[t=2400] done: Opened Notepad");
        assert_eq!(
            watching.finished(true),
            Some(finished("Open Notepad.", "done: Opened Notepad"))
        );
    }

    #[test]
    fn a_dry_run_is_remembered_as_one() {
        let mut watching = Watching::typed("open notepad").rehearsed();
        watching.line("done: Opened Notepad");
        assert_eq!(
            watching.finished(true),
            Some(finished(
                "open notepad",
                "(dry run: nothing was really done) done: Opened Notepad"
            ))
        );
    }

    #[test]
    fn a_task_that_stopped_says_its_last_line() {
        let mut watching = Watching::typed("search mail");
        watching.line("task stopped");
        assert_eq!(
            watching.finished(false),
            Some(finished("search mail", "stopped: task stopped"))
        );
        assert_eq!(Watching::spoken().finished(false), None);
    }
}
