//! Where glide is about to act, from the input events Freefall's client is
//! about to post. Coordinates are screen pixels (the session is per-monitor
//! DPI aware).

use freefall_client_core::plan::PlannedEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    /// A button goes down here.
    Click,
    /// Keys or text go to where the pointer last was.
    Type,
    /// The pointer moves here and nothing more.
    Point,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub x: f64,
    pub y: f64,
    pub kind: MarkKind,
}

/// The mark that says most about a batch: a click over typing over a bare
/// move. None when nothing in it has a place (keys with no pointer yet).
pub fn mark_for(events: &[PlannedEvent], last_point: Option<(f64, f64)>) -> Option<Mark> {
    let mut at = last_point;
    let mut best: Option<Mark> = None;
    for event in events {
        let kind = match event {
            PlannedEvent::MouseMove { x, y } => {
                at = Some((*x, *y));
                MarkKind::Point
            }
            PlannedEvent::MouseDown { .. } => MarkKind::Click,
            PlannedEvent::KeyDown { .. } | PlannedEvent::Unicode { .. } => MarkKind::Type,
            _ => continue,
        };
        let Some((x, y)) = at else { continue };
        if best.is_none_or(|b| rank(kind) >= rank(b.kind)) {
            best = Some(Mark { x, y, kind });
        }
    }
    best
}

fn rank(kind: MarkKind) -> u8 {
    match kind {
        MarkKind::Point => 0,
        MarkKind::Type => 1,
        MarkKind::Click => 2,
    }
}

/// Whether a batch types anything (keys or text).
pub fn types(events: &[PlannedEvent]) -> bool {
    events.iter().any(|e| {
        matches!(
            e,
            PlannedEvent::KeyDown { .. } | PlannedEvent::Unicode { .. }
        )
    })
}

/// Where the pointer is after a batch, for the next batch's keys.
pub fn last_point(events: &[PlannedEvent], before: Option<(f64, f64)>) -> Option<(f64, f64)> {
    events.iter().fold(before, |at, event| match event {
        PlannedEvent::MouseMove { x, y } => Some((*x, *y)),
        _ => at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::lines::Button;

    fn moved(x: f64, y: f64) -> PlannedEvent {
        PlannedEvent::MouseMove { x, y }
    }

    #[test]
    fn a_click_is_marked_where_the_pointer_went() {
        let events = [
            moved(10.0, 20.0),
            PlannedEvent::MouseDown {
                button: Button::Left,
            },
        ];
        assert_eq!(
            mark_for(&events, None),
            Some(Mark {
                x: 10.0,
                y: 20.0,
                kind: MarkKind::Click
            })
        );
    }

    #[test]
    fn typing_is_marked_where_the_pointer_last_was() {
        let events = [PlannedEvent::Unicode { text: "hi".into() }];
        assert_eq!(
            mark_for(&events, Some((5.0, 6.0))),
            Some(Mark {
                x: 5.0,
                y: 6.0,
                kind: MarkKind::Type
            })
        );
        assert_eq!(mark_for(&events, None), None);
    }

    #[test]
    fn a_batch_types_when_it_has_keys_or_text() {
        assert!(types(&[PlannedEvent::Unicode { text: "a".into() }]));
        assert!(types(&[PlannedEvent::KeyDown {
            key: "enter".into()
        }]));
        assert!(!types(&[moved(1.0, 1.0)]));
    }

    #[test]
    fn a_bare_move_is_a_point_and_the_last_point_carries_on() {
        let events = [moved(1.0, 2.0), PlannedEvent::Sleep { ms: 5 }];
        assert_eq!(
            mark_for(&events, None).map(|m| m.kind),
            Some(MarkKind::Point)
        );
        assert_eq!(last_point(&events, Some((9.0, 9.0))), Some((1.0, 2.0)));
        assert_eq!(last_point(&[], Some((9.0, 9.0))), Some((9.0, 9.0)));
    }
}
