//! The client's input backend, with the marker shown before each batch it
//! posts. Showing never delays the input.

use freefall_client_core::backend::Input;
use freefall_client_core::plan::PlannedEvent;
use freefall_client_core::privacy::TargetBinding;
use freefall_client_core::protocol::Mode;

use super::caret::typing_point;
use super::marks::{last_point, mark_for, types};
use super::window::Overlay;

pub struct ShowingInput {
    inner: Box<dyn Input>,
    overlay: Overlay,
    last_point: Option<(f64, f64)>,
}

impl ShowingInput {
    pub fn new(inner: Box<dyn Input>, overlay: Overlay) -> Self {
        Self {
            inner,
            overlay,
            last_point: None,
        }
    }
}

impl Input for ShowingInput {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn post(
        &mut self,
        events: &[PlannedEvent],
        mode: Mode,
        target: Option<TargetBinding>,
    ) -> Result<&'static str, String> {
        // Typing with no pointer position yet: mark where the text goes.
        let from = self.last_point.or_else(|| {
            types(events)
                .then(|| typing_point(target.map(|t| t.pid)))
                .flatten()
        });
        if let Some(mark) = mark_for(events, from) {
            self.overlay.show(mark);
        }
        self.last_point = last_point(events, self.last_point);
        self.inner.post(events, mode, target)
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
