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
        let mut memory = String::new();
        for (_, request, outcome) in self.tasks.iter().rev() {
            let line = format!("- The user asked: {request}. It ended: {outcome}\n");
            if memory.len() + line.len() > MEMORY_CHARS - "Recent tasks:\n".len() {
                break;
            }
            memory.insert_str(0, &line);
        }
        if memory.is_empty() {
            return memory;
        }
        memory.insert_str(0, "Recent tasks:\n");
        memory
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
    request: Option<String>,
    outcome: Option<String>,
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

    pub fn line(&mut self, line: &str) {
        if let Some(heard) = line.strip_prefix("heard: ") {
            self.request.get_or_insert_with(|| heard.to_string());
        } else if let Some(done) = line.strip_prefix("done: ") {
            self.outcome = Some(format!("done: {done}"));
        } else if let Some(answer) = line.strip_prefix("say: ") {
            // Guide's answer, or what the brain told the user.
            self.outcome = Some(format!("answered: {answer}"));
        } else if !line.trim().is_empty() {
            self.last = Some(line.to_string());
        }
    }

    /// The task as it ended; None when nothing was asked (speech that was
    /// not heard).
    pub fn finished(self, succeeded: bool) -> Option<Finished> {
        let outcome = self
            .outcome
            .unwrap_or_else(|| match (succeeded, self.last) {
                (true, _) => "done".into(),
                (false, Some(last)) => format!("stopped: {last}"),
                (false, None) => "stopped".into(),
            });
        Some(Finished {
            request: self.request?,
            outcome,
        })
    }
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
