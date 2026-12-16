//! A throwaway window with one text box, for live tests that click and
//! type: run it, point glide at it with `--private glide_test_window`, and
//! close it after. It saves nothing. `--maximized` fills the screen, so a
//! scripted click anywhere lands in it.

#[cfg(windows)]
fn main() {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, ES_AUTOVSCROLL, ES_MULTILINE,
        GetMessageW, MSG, MoveWindow, PostQuitMessage, RegisterClassW, SW_MAXIMIZE, SW_SHOW,
        ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DESTROY, WM_SETFOCUS,
        WNDCLASSW, WS_BORDER, WS_CHILD, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };
    use windows::core::w;

    use std::sync::atomic::{AtomicIsize, Ordering};

    /// The text box, which takes the focus whenever the window gets it.
    static TEXT_BOX: AtomicIsize = AtomicIsize::new(0);

    extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if message == WM_SETFOCUS {
            let text_box = HWND(TEXT_BOX.load(Ordering::Relaxed) as *mut _);
            // SAFETY: a child of this window, on this thread.
            let _ = unsafe { SetFocus(Some(text_box)) };
            return LRESULT(0);
        }
        if message == WM_DESTROY {
            // SAFETY: ends this thread's loop.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        // SAFETY: default handling.
        unsafe { DefWindowProcW(window, message, w, l) }
    }

    // SAFETY: plain Win32 setup and message loop on this thread.
    unsafe {
        let instance = GetModuleHandleW(None).unwrap();
        let class = w!("glide.test.window");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        });
        // On top, so no other window covers a scripted click.
        let window = CreateWindowExW(
            WS_EX_TOPMOST,
            class,
            w!("glide test window"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            200,
            200,
            500,
            300,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .unwrap();
        let text_box = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            None,
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL) as u32),
            10,
            10,
            460,
            230,
            Some(window),
            None,
            Some(instance.into()),
            None,
        )
        .unwrap();
        let maximized = std::env::args().any(|a| a == "--maximized");
        let _ = ShowWindow(window, if maximized { SW_MAXIMIZE } else { SW_SHOW });
        if maximized {
            let _ = MoveWindow(text_box, 10, 10, 4000, 3000, true);
        }
        // Typed text lands in the text box.
        TEXT_BOX.store(text_box.0 as isize, Ordering::Relaxed);
        let _ = SetFocus(Some(text_box));
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(not(windows))]
fn main() {}
