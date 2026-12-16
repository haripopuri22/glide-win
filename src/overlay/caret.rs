//! Where typed text will land: the text cursor (caret) of the window that
//! takes the keys, else that window's middle. The window is found as
//! Freefall's input backend finds it: the target app's topmost window (its
//! CoreWindow for a Store app), or the window in front with no target, then
//! that thread's focus or active window.

use freefall_client_core::privacy::TargetBinding;
use freefall_windows::win::probe;
use freefall_windows::winlist;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowRect, GetWindowThreadProcessId,
};

/// In screen pixels, as the session (per-monitor DPI aware) sees them.
pub fn typing_point(target: Option<TargetBinding>) -> Option<(f64, f64)> {
    let top = match target {
        Some(binding) => topmost_window(binding)?,
        // SAFETY: a plain query.
        None => unsafe { GetForegroundWindow() },
    };
    if top.0.is_null() {
        return None;
    }
    let top = probe::hwnd(probe::owner_of(top).1);
    let gui = thread_info(top);
    if let Some(gui) = gui.filter(|g| !g.hwndCaret.0.is_null()) {
        let corner = POINT {
            x: gui.rcCaret.left,
            y: gui.rcCaret.bottom,
        };
        if let Some(point) = on_screen(gui.hwndCaret, corner) {
            return Some(point);
        }
    }
    let candidates = gui.map_or([0; 2], |g| {
        [g.hwndFocus, g.hwndActive].map(|h| h.0 as isize)
    });
    middle(probe::hwnd(winlist::first_window(
        &candidates,
        top.0 as isize,
    )))
}

fn topmost_window(binding: TargetBinding) -> Option<HWND> {
    winlist::paint_order(&probe::windows(), binding)
        .last()
        .map(|(window, _)| probe::hwnd(*window))
}

fn thread_info(window: HWND) -> Option<GUITHREADINFO> {
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: plain queries into our struct.
    unsafe {
        let thread = GetWindowThreadProcessId(window, None);
        GetGUIThreadInfo(thread, &mut gui).ok()?;
    }
    Some(gui)
}

/// A point in `window`'s client area, in that window's own units, to
/// screen pixels. An app that is not DPI aware, or only system aware, works
/// in units Windows stretches to the monitor's scale.
fn on_screen(window: HWND, client: POINT) -> Option<(f64, f64)> {
    let mut origin = POINT::default();
    // SAFETY: plain queries on a live window, into our point.
    let (window_dpi, monitor_dpi) = unsafe {
        ClientToScreen(window, &mut origin).ok().ok()?;
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let (mut x, mut y) = (0, 0);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).ok()?;
        (GetDpiForWindow(window), x)
    };
    let scale = stretch(window_dpi, monitor_dpi);
    Some((
        f64::from(origin.x) + f64::from(client.x) * scale,
        f64::from(origin.y) + f64::from(client.y) * scale,
    ))
}

/// How much Windows stretches a window drawn at `window_dpi` on a monitor
/// at `monitor_dpi`.
fn stretch(window_dpi: u32, monitor_dpi: u32) -> f64 {
    if window_dpi == 0 || monitor_dpi == 0 {
        return 1.0;
    }
    f64::from(monitor_dpi) / f64::from(window_dpi)
}

fn middle(window: HWND) -> Option<(f64, f64)> {
    let mut rect = RECT::default();
    // SAFETY: a plain query into our RECT.
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    Some((
        f64::from(rect.left + rect.right) / 2.0,
        f64::from(rect.top + rect.bottom) / 2.0,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By hand, with `examples/glide_test_window` open: prints where glide
    /// would mark typing in it.
    #[test]
    #[ignore = "needs the test window open"]
    fn prints_the_typing_point() {
        freefall_windows::win::init().unwrap();
        let target = freefall_windows::win::find_target("glide_test_window").unwrap();
        let point = typing_point(Some(target)).unwrap();
        println!("typing point: {} {}", point.0, point.1);
    }

    #[test]
    fn an_unaware_app_is_stretched_to_the_monitor() {
        assert_eq!(stretch(96, 144), 1.5);
        assert_eq!(stretch(144, 144), 1.0);
        assert_eq!(stretch(0, 144), 1.0);
    }
}
