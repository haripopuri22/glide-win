//! Child controls for glide's small windows, in the standard dialog font.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{DEFAULT_GUI_FONT, GetStockObject};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, HMENU, SendMessageW, SetWindowTextW, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_SETFONT, WS_CHILD, WS_VISIBLE,
};
use windows::core::PCWSTR;

/// # Safety
/// `control` must be a live window on this thread.
pub unsafe fn set_text(control: HWND, text: PCWSTR) -> windows::core::Result<HWND> {
    // SAFETY: the caller's contract; `text` is a NUL-terminated string.
    unsafe { SetWindowTextW(control, text) }?;
    Ok(control)
}

/// A control in the standard dialog font.
///
/// # Safety
/// `parent` must be a live window on this thread.
pub unsafe fn control(
    parent: HWND,
    class: PCWSTR,
    style: WINDOW_STYLE,
    (x, y, width, height): (i32, i32, i32, i32),
    id: i32,
) -> windows::core::Result<HWND> {
    // SAFETY: the caller's contract; the id is passed as the child's menu
    // handle, as Win32 expects.
    unsafe {
        let control = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            width,
            height,
            Some(parent),
            Some(HMENU(id as isize as *mut _)),
            None,
            None,
        )?;
        let font = GetStockObject(DEFAULT_GUI_FONT);
        SendMessageW(
            control,
            WM_SETFONT,
            Some(WPARAM(font.0 as usize)),
            Some(LPARAM(1)),
        );
        Ok(control)
    }
}
