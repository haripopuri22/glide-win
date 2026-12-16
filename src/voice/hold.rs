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

    /// The keys came up. None when they were not held.
    pub fn release(&mut self, now: Instant) -> Option<Released> {
        let since = self.since.take()?;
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
