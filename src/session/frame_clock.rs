//! When a session sends the brain a frame: every `every`, and soon after
//! glide acts, so the brain sees what an action did without waiting out the
//! rest of the interval. The brain waits for the first frame that shows a
//! change after it sent a command; with a frame only once a second that
//! wait was about half a second on average (benchmarks/client-speed.md).
//! An app can take a moment to repaint, so a few frames follow an action.

use std::collections::VecDeque;
use std::time::Duration;

/// How long after an action the extra frames go out.
const AFTER_ACTION: [Duration; 3] = [
    Duration::from_millis(100),
    Duration::from_millis(250),
    Duration::from_millis(500),
];

pub struct FrameClock {
    every: Duration,
    last: Option<Duration>,
    soon: VecDeque<Duration>,
}

impl FrameClock {
    /// A clock that sends its first frame at once. Times are any monotonic
    /// clock's, such as the time since the session started.
    pub fn new(every: Duration) -> Self {
        Self {
            every,
            last: None,
            soon: VecDeque::new(),
        }
    }

    /// glide acted at `now`: frames follow shortly.
    pub fn acted(&mut self, now: Duration) {
        self.soon = AFTER_ACTION.iter().map(|after| now + *after).collect();
    }

    /// Whether a frame is due at `now`.
    pub fn due(&self, now: Duration) -> bool {
        let interval_over = self
            .last
            .is_none_or(|last| now.saturating_sub(last) >= self.every);
        interval_over || self.soon.front().is_some_and(|at| *at <= now)
    }

    /// A frame was tried at `now`.
    pub fn tried(&mut self, now: Duration) {
        self.last = Some(now);
        while self.soon.front().is_some_and(|at| *at <= now) {
            self.soon.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_frame_at_once_then_one_an_interval() {
        let mut clock = FrameClock::new(ms(1000));
        assert!(clock.due(ms(0)));
        clock.tried(ms(0));
        assert!(!clock.due(ms(999)));
        assert!(clock.due(ms(1000)));
    }

    #[test]
    fn frames_follow_an_action_soon() {
        let mut clock = FrameClock::new(ms(1000));
        clock.tried(ms(0));
        clock.acted(ms(300));
        assert!(!clock.due(ms(399)));
        for at in [400, 550, 800] {
            assert!(clock.due(ms(at)), "{at}");
            clock.tried(ms(at));
            assert!(!clock.due(ms(at + 1)), "{at}");
        }
        assert!(!clock.due(ms(1799)));
        assert!(clock.due(ms(1800)));
    }

    #[test]
    fn a_late_try_takes_every_frame_it_passed_at_once() {
        let mut clock = FrameClock::new(ms(1000));
        clock.tried(ms(0));
        clock.acted(ms(100));
        clock.tried(ms(700));
        assert!(!clock.due(ms(701)));
    }

    #[test]
    fn a_new_action_starts_its_own_frames() {
        let mut clock = FrameClock::new(ms(1000));
        clock.tried(ms(0));
        clock.acted(ms(100));
        clock.tried(ms(200));
        clock.acted(ms(220));
        assert!(clock.due(ms(320)));
    }
}
