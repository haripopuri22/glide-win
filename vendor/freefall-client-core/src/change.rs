//! glide-win: where a frame changed since the last one (`changed_rect`).
//! The brain asks its model whether a plan went stale only when a change
//! is large; without the area it takes every change for a large one, and a
//! ticking clock or a busy terminal elsewhere on screen stops each plan.
//! The frame is decoded at an eighth of its size, which is enough to place
//! a change and cheap enough for one frame a second.

/// How much a pixel's brightness must move to count as a change (0..255):
/// above JPEG noise, below any real redraw.
const THRESHOLD: u8 = 24;

#[derive(Default)]
pub struct ChangeTracker {
    last: Option<Thumb>,
}

struct Thumb {
    width: usize,
    height: usize,
    luma: Vec<u8>,
}

impl ChangeTracker {
    /// `[x, y, w, h]` in frame pixels of what changed since the last frame
    /// (`[]` for nothing), or None when there is no earlier frame of the
    /// same size or the JPEG does not decode.
    pub fn observe(&mut self, jpeg: &[u8], width: u32, height: u32) -> Option<Vec<i64>> {
        let thumb = decode(jpeg, width, height)?;
        let rect = self
            .last
            .as_ref()
            .filter(|last| (last.width, last.height) == (thumb.width, thumb.height))
            .map(|last| changed(last, &thumb, width, height));
        self.last = Some(thumb);
        rect
    }
}

fn decode(jpeg: &[u8], width: u32, height: u32) -> Option<Thumb> {
    let mut decoder = jpeg_decoder::Decoder::new(jpeg);
    decoder
        .scale((width / 8).max(1) as u16, (height / 8).max(1) as u16)
        .ok()?;
    let pixels = decoder.decode().ok()?;
    let info = decoder.info()?;
    let luma = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => pixels,
        jpeg_decoder::PixelFormat::RGB24 => pixels
            .chunks_exact(3)
            .map(|p| ((u16::from(p[0]) * 3 + u16::from(p[1]) * 4 + u16::from(p[2])) / 8) as u8)
            .collect(),
        _ => return None,
    };
    Some(Thumb {
        width: usize::from(info.width),
        height: usize::from(info.height),
        luma,
    })
}

/// Changed pixels this close together (in thumbnail pixels, 8 screen
/// pixels each) are one patch: a redrawn line of text, a dialog.
const JOIN: usize = 2;

/// The box of the largest patch of change. Small changes far apart (a
/// clock in the taskbar, a timer in a terminal) are not one large change:
/// a box around all of them would cover most of the screen.
fn changed(a: &Thumb, b: &Thumb, width: u32, height: u32) -> Vec<i64> {
    let (w, h) = (a.width, a.height);
    let moved: Vec<bool> = (0..w * h)
        .map(|i| a.luma[i].abs_diff(b.luma[i]) > THRESHOLD)
        .collect();
    let mut seen = vec![false; w * h];
    let mut best: Option<(usize, [usize; 4])> = None;
    for start in 0..w * h {
        if !moved[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut bounds = [usize::MAX, usize::MAX, 0, 0];
        let mut todo = vec![start];
        while let Some(i) = todo.pop() {
            let (x, y) = (i % w, i / w);
            bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x + 1), bounds[3].max(y + 1)];
            for ny in y.saturating_sub(JOIN)..(y + JOIN + 1).min(h) {
                for nx in x.saturating_sub(JOIN)..(x + JOIN + 1).min(w) {
                    let j = ny * w + nx;
                    if moved[j] && !seen[j] {
                        seen[j] = true;
                        todo.push(j);
                    }
                }
            }
        }
        let area = (bounds[2] - bounds[0]) * (bounds[3] - bounds[1]);
        if best.is_none_or(|(a, _)| area > a) {
            best = Some((area, bounds));
        }
    }
    let Some((_, [left, top, right, bottom])) = best else {
        return Vec::new();
    };
    let sx = f64::from(width) / w as f64;
    let sy = f64::from(height) / h as f64;
    let x = (left as f64 * sx).floor() as i64;
    let y = (top as f64 * sy).floor() as i64;
    vec![
        x,
        y,
        ((right as f64 * sx).ceil() as i64 - x).min(i64::from(width) - x),
        ((bottom as f64 * sy).ceil() as i64 - y).min(i64::from(height) - y),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thumb(width: usize, height: usize, lit: &[(usize, usize)]) -> Thumb {
        let mut luma = vec![10u8; width * height];
        for &(x, y) in lit {
            luma[y * width + x] = 200;
        }
        Thumb { width, height, luma }
    }

    #[test]
    fn the_change_is_boxed_in_frame_pixels() {
        let a = thumb(10, 10, &[]);
        let b = thumb(10, 10, &[(2, 3), (4, 5)]);
        assert_eq!(changed(&a, &b, 80, 80), vec![16, 24, 24, 24]);
    }

    #[test]
    fn far_apart_small_changes_are_not_one_large_one() {
        let a = thumb(40, 40, &[]);
        let b = thumb(40, 40, &[(1, 1), (2, 1), (38, 38)]);
        assert_eq!(changed(&a, &b, 320, 320), vec![8, 8, 16, 8]);
    }

    #[test]
    fn no_change_is_an_empty_box() {
        let a = thumb(10, 10, &[(1, 1)]);
        assert_eq!(changed(&a, &thumb(10, 10, &[(1, 1)]), 80, 80), Vec::<i64>::new());
    }

    #[test]
    fn the_first_frame_and_a_bad_jpeg_have_no_box() {
        let mut tracker = ChangeTracker::default();
        assert_eq!(tracker.observe(b"not a jpeg", 80, 80), None);
    }
}
