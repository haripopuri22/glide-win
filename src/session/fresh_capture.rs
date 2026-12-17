//! Frames that show the screen as it is now.
//!
//! Upstream's Windows capture keeps two buffers of Windows.Graphics.Capture
//! frames and reads them only when a frame is taken, about once a second.
//! Windows fills both buffers with the first frames after each read and
//! drops the rest, so the "newest" frame could be close to a second old:
//! the brain judged a step on a screen from before it (Notepad without the
//! text just typed), said it was not done, and typed it again.
//!
//! Each frame is taken twice: the first read frees the buffers, and the
//! second, once Windows has drawn into them, is current.

use std::time::Duration;

use freefall_client_core::backend::{Capture, Frame};
use freefall_client_core::privacy::{CapturePlan, WindowInfo};
use freefall_client_core::protocol::DisplayInfo;

/// Long enough for a few screen refreshes into the freed buffers.
const REDRAW_WAIT: Duration = Duration::from_millis(60);

pub struct FreshCapture {
    inner: Box<dyn Capture>,
}

impl FreshCapture {
    pub fn new(inner: Box<dyn Capture>) -> Self {
        Self { inner }
    }
}

impl Capture for FreshCapture {
    fn refresh(&mut self) {
        self.inner.refresh();
    }

    fn displays(&self) -> Vec<DisplayInfo> {
        self.inner.displays()
    }

    fn display_bounds(&self, display: u32) -> Option<[f64; 4]> {
        self.inner.display_bounds(display)
    }

    fn windows(&self) -> Vec<WindowInfo> {
        self.inner.windows()
    }

    fn grab(&mut self, display: u32, plan: &CapturePlan) -> Result<Frame, String> {
        self.inner.grab(display, plan)?;
        std::thread::sleep(REDRAW_WAIT);
        self.inner.grab(display, plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands out frames numbered by grab: 1, 2, ...
    struct Counting(u32);

    impl Capture for Counting {
        fn displays(&self) -> Vec<DisplayInfo> {
            Vec::new()
        }
        fn display_bounds(&self, _: u32) -> Option<[f64; 4]> {
            None
        }
        fn windows(&self) -> Vec<WindowInfo> {
            Vec::new()
        }
        fn grab(&mut self, _: u32, _: &CapturePlan) -> Result<Frame, String> {
            self.0 += 1;
            Ok(Frame {
                jpeg: vec![self.0 as u8],
                width: 1,
                height: 1,
                owner: None,
            })
        }
    }

    #[test]
    fn the_frame_sent_is_the_one_after_the_buffers_were_freed() {
        let mut capture = FreshCapture::new(Box::new(Counting(0)));
        let plan = CapturePlan {
            region: [0.0, 0.0, 1.0, 1.0],
            keep: None,
            windows: None,
        };
        assert_eq!(capture.grab(1, &plan).unwrap().jpeg, vec![2]);
    }
}
