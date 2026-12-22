//! Ctrl+A selects all in a plain one-line Win32 Edit.
//!
//! An Edit window without the common controls 6 manifest ignores Ctrl+A,
//! so "click the box, Ctrl+A, type" added to what the box held
//! ("breadapple"). Live clicks a box and types keys rather than use an
//! element command, so this is how it replaces a box's text. After posting
//! a Ctrl+A chord, glide selects all the text of the focused plain Edit
//! (EM_SETSEL); an Edit that took the keys already has it selected. Drive
//! only: there the keys go to the focused window, which glide can name.

use freefall_client_core::backend::Input;
use freefall_client_core::plan::PlannedEvent;
use freefall_client_core::privacy::TargetBinding;
use freefall_client_core::protocol::Mode;

/// Selects all the text of the plain one-line Edit with keyboard focus, if
/// one has it and it belongs to the target (any app when none is set).
pub type SelectFocused = Box<dyn FnMut(Option<TargetBinding>)>;

pub struct SelectAllKey {
    inner: Box<dyn Input>,
    select_focused: SelectFocused,
}

impl SelectAllKey {
    pub fn new(inner: Box<dyn Input>, select_focused: SelectFocused) -> Self {
        Self {
            inner,
            select_focused,
        }
    }
}

/// Whether `events` press Ctrl+A and no other key.
fn presses_select_all(events: &[PlannedEvent]) -> bool {
    let pressed: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            PlannedEvent::KeyDown { key } => Some(key.as_str()),
            _ => None,
        })
        .collect();
    pressed.len() == 2
        && pressed.contains(&"control")
        && pressed.iter().any(|k| k.eq_ignore_ascii_case("a"))
}

impl Input for SelectAllKey {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn post(
        &mut self,
        events: &[PlannedEvent],
        mode: Mode,
        target: Option<TargetBinding>,
    ) -> Result<&'static str, String> {
        let via = self.inner.post(events, mode, target)?;
        if mode == Mode::Drive && presses_select_all(events) {
            (self.select_focused)(target);
        }
        Ok(via)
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
    use std::cell::Cell;
    use std::rc::Rc;

    fn down(key: &str) -> PlannedEvent {
        PlannedEvent::KeyDown { key: key.into() }
    }

    fn up(key: &str) -> PlannedEvent {
        PlannedEvent::KeyUp { key: key.into() }
    }

    fn chord(keys: &[&str]) -> Vec<PlannedEvent> {
        let mut events: Vec<PlannedEvent> = keys.iter().map(|k| down(k)).collect();
        events.extend(keys.iter().rev().map(|k| up(k)));
        events
    }

    struct Posted;

    impl Input for Posted {
        fn name(&self) -> &'static str {
            "inner"
        }

        fn post(
            &mut self,
            _: &[PlannedEvent],
            _: Mode,
            _: Option<TargetBinding>,
        ) -> Result<&'static str, String> {
            Ok("posted")
        }
    }

    fn selections_after(events: &[PlannedEvent]) -> u32 {
        let selected = Rc::new(Cell::new(0));
        let count = Rc::clone(&selected);
        let mut input = SelectAllKey::new(
            Box::new(Posted),
            Box::new(move |_| count.set(count.get() + 1)),
        );
        assert_eq!(input.post(events, Mode::Drive, None), Ok("posted"));
        selected.get()
    }

    #[test]
    fn ctrl_a_selects_the_focused_box() {
        assert_eq!(selections_after(&chord(&["control", "a"])), 1);
        assert_eq!(selections_after(&chord(&["control", "A"])), 1);
    }

    #[test]
    fn any_other_keys_select_nothing() {
        assert_eq!(selections_after(&chord(&["a"])), 0);
        assert_eq!(selections_after(&chord(&["control", "shift", "a"])), 0);
        assert_eq!(selections_after(&chord(&["control", "c"])), 0);
        assert_eq!(
            selections_after(&[PlannedEvent::Unicode { text: "a".into() }]),
            0
        );
    }

    #[test]
    fn background_selects_nothing() {
        let selected = Rc::new(Cell::new(0));
        let count = Rc::clone(&selected);
        let mut input = SelectAllKey::new(
            Box::new(Posted),
            Box::new(move |_| count.set(count.get() + 1)),
        );
        input
            .post(&chord(&["control", "a"]), Mode::Background, None)
            .unwrap();
        assert_eq!(selected.get(), 0);
    }
}
