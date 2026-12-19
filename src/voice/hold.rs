//! Holding the talk keys: a push to talk starts on the press and ends on
//! the release. A tap is not speech.

use std::time::{Duration, Instant};

/// Shorter holds are taps or slips, not something said.
pub const SHORTEST_TALK: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Released {
    /// Held long enough: send what was recorded.
    Send,
    /// A tap: drop the recording.
    TooShort,
}

#[derive(Debug, Default)]
pub struct Hold {
    since: Option<Instant>,
    released_at: Option<Instant>,
}

impl Hold {
    /// The keys went down. False when they already were (key repeat).
    pub fn press(&mut self, now: Instant) -> bool {
        if self.since.is_some() {
            return false;
        }
        self.since = Some(now);
        true
    }

    pub fn is_held(&self) -> bool {
        self.since.is_some()
    }

    /// Held now, or released less than `lately` before `now`.
    pub fn was_held_within(&self, lately: Duration, now: Instant) -> bool {
        self.is_held()
            || self
                .released_at
                .is_some_and(|released| now.duration_since(released) < lately)
    }

    /// The keys came up. None when they were not held.
    pub fn release(&mut self, now: Instant) -> Option<Released> {
        let since = self.since.take()?;
        self.released_at = Some(now);
        Some(if now.duration_since(since) >= SHORTEST_TALK {
            Released::Send
        } else {
            Released::TooShort
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hold_counts_as_lately_for_a_while_after_its_release() {
        let start = Instant::now();
        let lately = Duration::from_secs(2);
        let mut hold = Hold::default();
        assert!(!hold.was_held_within(lately, start));
        hold.press(start);
        assert!(hold.was_held_within(lately, start));
        hold.release(start + SHORTEST_TALK);
        assert!(hold.was_held_within(lately, start + SHORTEST_TALK + lately / 2));
        assert!(!hold.was_held_within(lately, start + SHORTEST_TALK + lately));
    }

    #[test]
    fn a_long_enough_hold_is_sent() {
        let start = Instant::now();
        let mut hold = Hold::default();
        assert!(hold.press(start));
        assert!(hold.is_held());
        assert_eq!(hold.release(start + SHORTEST_TALK), Some(Released::Send));
        assert!(!hold.is_held());
    }

    #[test]
    fn a_tap_is_dropped() {
        let start = Instant::now();
        let mut hold = Hold::default();
        hold.press(start);
        assert_eq!(
            hold.release(start + Duration::from_millis(100)),
            Some(Released::TooShort)
        );
    }

    #[test]
    fn repeats_and_stray_releases_change_nothing() {
        let start = Instant::now();
        let mut hold = Hold::default();
        assert_eq!(hold.release(start), None);
        assert!(hold.press(start));
        assert!(!hold.press(start + Duration::from_millis(50)));
        assert_eq!(hold.release(start + SHORTEST_TALK), Some(Released::Send));
    }
}
