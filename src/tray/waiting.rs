//! Spoken requests waiting for the task now running: said one after
//! another ("open Chrome", then "open Mail"), they run in turn rather than
//! being lost. A request that follows one that failed or was stopped
//! likely depended on it, so the rest are dropped then.

use std::collections::VecDeque;

/// More waiting than this is likely talk not meant for glide.
const MOST_WAITING: usize = 3;

#[derive(Debug, PartialEq)]
pub enum Queued<T> {
    /// It waits its turn, with this many before it (the running task not
    /// counted).
    Waiting(usize),
    /// Too many wait already: it is handed back, not kept.
    Full(T),
}

#[derive(Debug)]
pub struct Waiting<T> {
    requests: VecDeque<T>,
}

impl<T> Default for Waiting<T> {
    fn default() -> Self {
        Self {
            requests: VecDeque::new(),
        }
    }
}

impl<T> Waiting<T> {
    pub fn add(&mut self, request: T) -> Queued<T> {
        if self.is_full() {
            return Queued::Full(request);
        }
        self.requests.push_back(request);
        Queued::Waiting(self.requests.len() - 1)
    }

    /// No other request can wait.
    pub fn is_full(&self) -> bool {
        self.requests.len() >= MOST_WAITING
    }

    pub fn is_empty(&self) -> bool {
        self.requests.is_empty()
    }

    /// The task before ended: the next request if it succeeded.
    pub fn take_next(&mut self) -> Option<T> {
        self.requests.pop_front()
    }

    /// Every request still waiting, taken out: the task before failed or
    /// was stopped.
    pub fn drop_all(&mut self) -> Vec<T> {
        self.requests.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_wait_in_turn_up_to_three() {
        let mut waiting = Waiting::default();
        assert_eq!(waiting.add("a"), Queued::Waiting(0));
        assert_eq!(waiting.add("b"), Queued::Waiting(1));
        assert_eq!(waiting.add("c"), Queued::Waiting(2));
        assert_eq!(waiting.add("d"), Queued::Full("d"));
        assert_eq!(waiting.take_next(), Some("a"));
        assert_eq!(waiting.take_next(), Some("b"));
    }

    #[test]
    fn after_a_failure_every_waiting_request_is_dropped() {
        let mut waiting = Waiting::default();
        waiting.add("a");
        waiting.add("b");
        assert_eq!(waiting.drop_all(), vec!["a", "b"]);
        assert_eq!(waiting.take_next(), None);
    }
}
