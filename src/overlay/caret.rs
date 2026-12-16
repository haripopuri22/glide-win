//! Where typed text will land when glide has not moved the pointer: the
//! text cursor (caret) of the app glide types into, else its focused
//! control, else its window.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowRect,
    GetWindowThreadProcessId, IsWindowVisible,
};
use windows::core::BOOL;

/// For the app with this process id, or the window in front when None.
pub fn typing_point(pid: Option<u32>) -> Option<(f64, f64)> {
    let window = match pid {
        Some(pid) => first_visible_window(pid)?,
        // SAFETY: a plain query.
        None => unsafe { GetForegroundWindow() },
    };
    if window.0.is_null() {
        return None;
    }
    // SAFETY: plain queries on a live window; the out structs are ours.
    unsafe {
        let thread = GetWindowThreadProcessId(window, None);
        let mut gui = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if GetGUIThreadInfo(thread, &mut gui).is_ok() {
            if !gui.hwndCaret.0.is_null() {
                let mut corner = POINT {
                    x: gui.rcCaret.left,
                    y: gui.rcCaret.bottom,
                };
                if ClientToScreen(gui.hwndCaret, &mut corner).as_bool() {
                    return Some((f64::from(corner.x), f64::from(corner.y)));
                }
            }
            if !gui.hwndFocus.0.is_null() {
                return center(gui.hwndFocus);
            }
        }
        center(window)
    }
}

fn center(window: HWND) -> Option<(f64, f64)> {
    let mut rect = RECT::default();
    // SAFETY: a plain query into our RECT.
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    Some((
        f64::from(rect.left + rect.right) / 2.0,
        f64::from(rect.top + rect.bottom) / 2.0,
    ))
}

fn first_visible_window(pid: u32) -> Option<HWND> {
    let mut search = (pid, HWND::default());
    // SAFETY: the callback only runs during EnumWindows, while `search` lives.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    (!search.1.0.is_null()).then_some(search.1)
}

extern "system" fn visit(window: HWND, search: LPARAM) -> BOOL {
    // SAFETY: `search` is the tuple `first_visible_window` passed in.
    let (pid, found) = unsafe { &mut *(search.0 as *mut (u32, HWND)) };
    let mut owner = 0u32;
    // SAFETY: plain queries.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut owner));
        if owner == *pid && IsWindowVisible(window).as_bool() {
            *found = window;
            return BOOL(0); // stop
        }
    }
    BOOL(1)
}
