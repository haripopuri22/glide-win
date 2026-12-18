//! Long scrolls in steps. A plan scrolls in wheel lines, three to a notch
//! of 120, and Windows carries a wheel turn as a signed 16-bit count, so
//! Freefall's Windows client refuses any scroll past 819 lines ("scroll
//! distance exceeds the Windows wheel range"), where the Mac client scrolls. glide posts such a scroll as several turns
//! that each fit.

use freefall_client_core::backend::Input;
use freefall_client_core::plan::{LINES_PER_NOTCH, PlannedEvent};
use freefall_client_core::privacy::TargetBinding;
use freefall_client_core::protocol::Mode;

/// Wheel units for one line: a notch of 120 is `LINES_PER_NOTCH` lines.
pub const UNITS_PER_LINE: i64 = 120 / LINES_PER_NOTCH;
/// The most lines one wheel record can carry: 819 × 40 ≤ 32767.
const MOST_LINES: i64 = (i16::MAX as i64) / UNITS_PER_LINE;
/// A scroll is split into at most this many turns; past it, it is refused
/// as upstream refuses it.
const MOST_TURNS: i64 = 40;

pub struct LongScroll {
    inner: Box<dyn Input>,
}

impl LongScroll {
    pub fn new(inner: Box<dyn Input>) -> Self {
        Self { inner }
    }
}

/// `events` with every long scroll split into turns that fit the wheel.
pub fn in_steps(events: &[PlannedEvent]) -> Vec<PlannedEvent> {
    events.iter().flat_map(steps).collect()
}

fn steps(event: &PlannedEvent) -> Vec<PlannedEvent> {
    let PlannedEvent::Scroll { dx, dy } = *event else {
        return vec![event.clone()];
    };
    let reach = dx.unsigned_abs().max(dy.unsigned_abs());
    let turns = reach.div_ceil(MOST_LINES as u64);
    if turns <= 1 || turns > MOST_TURNS as u64 {
        return vec![event.clone()];
    }
    let (mut dx, mut dy) = (dx, dy);
    let mut out = Vec::new();
    while dx != 0 || dy != 0 {
        let (sx, sy) = (
            dx.clamp(-MOST_LINES, MOST_LINES),
            dy.clamp(-MOST_LINES, MOST_LINES),
        );
        out.push(PlannedEvent::Scroll { dx: sx, dy: sy });
        dx -= sx;
        dy -= sy;
    }
    out
}

impl Input for LongScroll {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn post(
        &mut self,
        events: &[PlannedEvent],
        mode: Mode,
        target: Option<TargetBinding>,
    ) -> Result<&'static str, String> {
        self.inner.post(&in_steps(events), mode, target)
    }

    fn held(&self) -> Vec<String> {
        self.inner.held()
    }

    fn release_all(&mut self) -> Result<Vec<String>, String> {
        self.inner.release_all()
    }

    fn let_go(&mut self) -> Result<Vec<String>, String> {
        self.inner.let_go()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scroll(dx: i64, dy: i64) -> PlannedEvent {
        PlannedEvent::Scroll { dx, dy }
    }

    #[test]
    fn a_scroll_that_fits_is_left_alone() {
        assert_eq!(in_steps(&[scroll(0, -819)]), vec![scroll(0, -819)]);
    }

    #[test]
    fn a_long_scroll_becomes_turns_that_fit_and_add_up() {
        let turns = in_steps(&[scroll(10, -1800)]);
        assert_eq!(
            turns,
            vec![scroll(10, -819), scroll(0, -819), scroll(0, -162)]
        );
    }

    #[test]
    fn an_absurd_scroll_is_left_for_upstream_to_refuse() {
        assert_eq!(in_steps(&[scroll(0, i64::MIN)]), vec![scroll(0, i64::MIN)]);
        assert_eq!(in_steps(&[scroll(0, 819 * 41)]), vec![scroll(0, 819 * 41)]);
    }
}
