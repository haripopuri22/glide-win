//! The marker: a small ring drawn over the screen where glide is about to
//! act. It lets clicks through, never takes the focus, is left out of
//! screen captures (so the brain never sees it), and fades after a moment.
//! It runs on a thread of its own, so the session never waits for it.

use std::cell::Cell;
use std::sync::mpsc::channel;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, CreateSolidBrush, DeleteObject, Ellipse, EndPaint, FillRect,
    GetStockObject, HGDIOBJ, InvalidateRect, NULL_BRUSH, PAINTSTRUCT, PS_SOLID, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_TOPMOST,
    KillTimer, LWA_ALPHA, LWA_COLORKEY, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetTimer,
    SetWindowDisplayAffinity, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WM_APP, WM_CLOSE,
    WM_DESTROY, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use super::marks::{Mark, MarkKind};

/// Show a mark: wparam is x, lparam is y; the kind is in the message.
const WM_CLICK: u32 = WM_APP + 1;
const WM_TYPE: u32 = WM_APP + 2;
const WM_POINT: u32 = WM_APP + 3;
const FADE_TIMER: usize = 1;
const SHOWN_MS: u32 = 900;
/// The ring's radius in pixels, and its pen.
const RADIUS: i32 = 22;
const PEN: i32 = 4;
/// Painted where the window shows nothing; made transparent.
const SEE_THROUGH: COLORREF = COLORREF(0x00FF_00FF);

pub struct Overlay {
    window: isize,
    thread: Option<JoinHandle<()>>,
    /// When the last mark went up, so the session's end does not wipe it
    /// before it can be seen.
    last_shown: Cell<Option<Instant>>,
}

/// The least time a mark stays up, even when the task ends at once.
const SEEN_FOR: Duration = Duration::from_millis(400);

thread_local! {
    static SHOWING: Cell<MarkKind> = const { Cell::new(MarkKind::Point) };
}

impl Overlay {
    pub fn start() -> Result<Self, String> {
        let (created, result) = channel();
        let thread = thread::spawn(move || match create_window() {
            Ok(window) => {
                let _ = created.send(Ok(window.0 as isize));
                pump_messages();
            }
            Err(e) => {
                let _ = created.send(Err(e));
            }
        });
        match result.recv() {
            Ok(Ok(window)) => Ok(Self {
                window,
                thread: Some(thread),
                last_shown: Cell::new(None),
            }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the overlay thread ended".into()),
        }
    }

    /// Show the mark at once; it never blocks the caller.
    pub fn show(&self, mark: Mark) {
        let message = match mark.kind {
            MarkKind::Click => WM_CLICK,
            MarkKind::Type => WM_TYPE,
            MarkKind::Point => WM_POINT,
        };
        let (x, y) = (mark.x.floor() as i32, mark.y.floor() as i32);
        self.last_shown.set(Some(Instant::now()));
        // SAFETY: posting to a window owned by the overlay thread.
        let _ = unsafe {
            PostMessageW(
                Some(self.hwnd()),
                message,
                WPARAM(x as isize as usize),
                LPARAM(y as isize),
            )
        };
    }

    fn hwnd(&self) -> HWND {
        HWND(self.window as *mut _)
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        if let Some(shown) = self.last_shown.get() {
            std::thread::sleep(SEEN_FOR.saturating_sub(shown.elapsed()));
        }
        // SAFETY: as in `show`; WM_CLOSE ends the overlay thread's loop.
        let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn create_window() -> Result<HWND, String> {
    let class = w!("glide.overlay");
    // SAFETY: plain Win32 calls with valid strings, on this thread.
    unsafe {
        let instance = GetModuleHandleW(None).map_err(|e| e.message())?;
        let class_info = WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&class_info);
        let size = 2 * RADIUS;
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("glide"),
            WS_POPUP,
            0,
            0,
            size,
            size,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(|e| format!("cannot create the overlay: {}", e.message()))?;
        SetLayeredWindowAttributes(window, SEE_THROUGH, 230, LWA_COLORKEY | LWA_ALPHA)
            .map_err(|e| e.message())?;
        // Not fatal on Windows before 10 (2004): the ring may then show in
        // the brain's frames, which is only cosmetic.
        let _ = SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE);
        Ok(window)
    }
}

fn pump_messages() {
    let mut message = MSG::default();
    // SAFETY: the standard loop on the thread that owns the window.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_CLICK | WM_TYPE | WM_POINT => {
            let kind = match message {
                WM_CLICK => MarkKind::Click,
                WM_TYPE => MarkKind::Type,
                _ => MarkKind::Point,
            };
            show_at(window, wparam.0 as isize as i32, lparam.0 as i32, kind);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FADE_TIMER => {
            // SAFETY: our own window and timer.
            unsafe {
                let _ = KillTimer(Some(window), FADE_TIMER);
                let _ = ShowWindow(window, SW_HIDE);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            paint(window);
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: our own window, on its own thread.
            let _ = unsafe { DestroyWindow(window) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends this thread's loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: Windows' default handling for everything else.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn show_at(window: HWND, x: i32, y: i32, kind: MarkKind) {
    SHOWING.set(kind);
    let size = 2 * RADIUS;
    // SAFETY: our own window; shown without activation, above everything.
    unsafe {
        let _ = SetWindowPos(
            window,
            Some(HWND_TOPMOST),
            x - RADIUS,
            y - RADIUS,
            size,
            size,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(Some(window), None, true);
        SetTimer(Some(window), FADE_TIMER, SHOWN_MS, None);
    }
}

/// Orange for a click, blue for typing, grey for a bare move.
fn color(kind: MarkKind) -> COLORREF {
    match kind {
        MarkKind::Click => COLORREF(0x0000_8CFF),
        MarkKind::Type => COLORREF(0x00F0_9A2E),
        MarkKind::Point => COLORREF(0x00A0_A0A0),
    }
}

fn paint(window: HWND) {
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: a paint cycle on our own window; every GDI object made here is
    // selected out and deleted before EndPaint.
    unsafe {
        let dc = BeginPaint(window, &mut paint);
        let background = CreateSolidBrush(SEE_THROUGH);
        FillRect(dc, &paint.rcPaint, background);
        let pen = CreatePen(PS_SOLID, PEN, color(SHOWING.get()));
        let old_pen = SelectObject(dc, HGDIOBJ(pen.0));
        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        let inset = PEN / 2 + 1;
        let _ = Ellipse(dc, inset, inset, 2 * RADIUS - inset, 2 * RADIUS - inset);
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        let _ = DeleteObject(HGDIOBJ(pen.0));
        let _ = DeleteObject(HGDIOBJ(background.0));
        let _ = EndPaint(window, &paint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By hand: `cargo test -- --ignored shows_a_mark`, then look at
    /// (300, 300) on the main display for 3 s.
    #[test]
    #[ignore = "draws on the real screen"]
    fn shows_a_mark() {
        // As a session does: screen pixels, not scaled points.
        freefall_windows::win::init().unwrap();
        let overlay = Overlay::start().unwrap();
        overlay.show(Mark {
            x: 300.0,
            y: 300.0,
            kind: MarkKind::Click,
        });
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
}
