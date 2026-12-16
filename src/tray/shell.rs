//! The Win32 side of the tray: a hidden window that owns the notification
//! icon and its menu. The brain starts on a worker thread, so the icon is
//! there at once; the worker posts a message when the brain is ready or
//! failed.

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, IDI_APPLICATION, LoadIconW, MB_ICONERROR,
    MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, MessageBoxW, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU,
    WM_DESTROY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::status::BrainStatus;
use crate::brain::BrainProcess;
use crate::run_brain;

/// The icon reports mouse events with this message.
const WM_TRAY: u32 = WM_APP + 1;
/// The brain worker has a result.
const WM_BRAIN: u32 = WM_APP + 2;
const ICON_ID: u32 = 1;
const MENU_QUIT: usize = 1;

struct Tray {
    window: HWND,
    status: BrainStatus,
    /// Held so the brain runs as long as the tray; dropping it stops the brain.
    brain: Option<BrainProcess>,
    brain_result: Receiver<Result<BrainProcess, String>>,
    /// Explorer sends this when the taskbar is created again after a crash.
    taskbar_created: u32,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Run the tray until Quit. Returns the process exit code.
pub fn run() -> i32 {
    let Some(_only_instance) = claim_single_instance() else {
        show_error("glide is already running: its icon is in the tray, by the clock.");
        return 0;
    };
    match open() {
        Ok(()) => {
            pump_messages();
            close();
            0
        }
        Err(message) => {
            show_error(&message);
            1
        }
    }
}

/// A named mutex for this sign-in session: only one tray, so only one brain.
/// Windows releases it when this process ends, however it ends.
fn claim_single_instance() -> Option<HANDLE> {
    // SAFETY: a named mutex in this session's namespace, owned by this process.
    let mutex = unsafe { CreateMutexW(None, true, w!("Local\\glide.tray")) }.ok()?;
    // SAFETY: read right after the call that set it.
    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    (!already_running).then_some(mutex)
}

fn open() -> Result<(), String> {
    let window = create_window()?;
    // SAFETY: a constant, NUL-terminated name.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let status = BrainStatus::Starting;
    notify_icon(window, NIM_ADD, &status)?;
    let brain_result = start_brain_in_background(window);
    TRAY.with_borrow_mut(|tray| {
        *tray = Some(Tray {
            window,
            status,
            brain: None,
            brain_result,
            taskbar_created,
        })
    });
    Ok(())
}

fn close() {
    if let Some(tray) = TRAY.with_borrow_mut(Option::take) {
        let _ = notify_icon(tray.window, NIM_DELETE, &tray.status);
        // `tray.brain` drops here, which stops the brain.
    }
}

fn start_brain_in_background(window: HWND) -> Receiver<Result<BrainProcess, String>> {
    let (sender, receiver) = channel();
    // A window handle is a plain number that any thread may post to.
    let window_id = window.0 as isize;
    thread::spawn(move || {
        let _ = sender.send(run_brain::start(None));
        let window = HWND(window_id as *mut _);
        // SAFETY: posting to a window owned by another thread is allowed;
        // if the window is gone, the post fails and nothing happens.
        let _ = unsafe { PostMessageW(Some(window), WM_BRAIN, WPARAM(0), LPARAM(0)) };
    });
    receiver
}

fn create_window() -> Result<HWND, String> {
    let class = w!("glide.tray");
    // SAFETY: plain Win32 calls with valid, NUL-terminated strings; the
    // window procedure has the signature Windows expects.
    unsafe {
        let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let class_info = WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassW(&class_info) == 0 {
            return Err("cannot register the tray window class".into());
        }
        // Never shown: it only receives the icon's and the worker's messages.
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            w!("glide"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(|e| format!("cannot create the tray window: {e}"))
    }
}

fn notify_icon(
    window: HWND,
    action: windows::Win32::UI::Shell::NOTIFY_ICON_MESSAGE,
    status: &BrainStatus,
) -> Result<(), String> {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        // SAFETY: a stock system icon.
        hIcon: unsafe { LoadIconW(None, IDI_APPLICATION) }.map_err(|e| e.to_string())?,
        ..Default::default()
    };
    let tip: Vec<u16> = status.tooltip().encode_utf16().collect();
    data.szTip[..tip.len()].copy_from_slice(&tip);
    // SAFETY: `data` is a filled NOTIFYICONDATAW of the size it states.
    if unsafe { Shell_NotifyIconW(action, &data) }.as_bool() {
        Ok(())
    } else {
        Err("Windows did not accept the tray icon".into())
    }
}

fn pump_messages() {
    let mut message = MSG::default();
    // SAFETY: the standard message loop on the thread that owns the window.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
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
        WM_TRAY => {
            let mouse = lparam.0 as u32;
            if matches!(mouse, WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU) {
                show_menu(window);
            }
            LRESULT(0)
        }
        WM_BRAIN => {
            take_brain_result();
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ if is_taskbar_created(message) => {
            restore_icon();
            LRESULT(0)
        }
        // SAFETY: every other message gets Windows' default handling.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn take_brain_result() {
    TRAY.with_borrow_mut(|tray| {
        let Some(tray) = tray else { return };
        let Ok(result) = tray.brain_result.try_recv() else {
            return;
        };
        tray.status = match result {
            Ok(brain) => {
                let url = brain.endpoint().session_url();
                tray.brain = Some(brain);
                BrainStatus::Ready { url }
            }
            Err(reason) => BrainStatus::Failed { reason },
        };
        let _ = notify_icon(tray.window, NIM_MODIFY, &tray.status);
    });
}

fn is_taskbar_created(message: u32) -> bool {
    TRAY.with_borrow(|tray| {
        tray.as_ref()
            .is_some_and(|t| t.taskbar_created != 0 && t.taskbar_created == message)
    })
}

fn restore_icon() {
    TRAY.with_borrow(|tray| {
        if let Some(tray) = tray {
            let _ = notify_icon(tray.window, NIM_ADD, &tray.status);
        }
    });
}

fn show_menu(window: HWND) {
    let status_line = TRAY.with_borrow(|tray| {
        tray.as_ref()
            .map(|t| t.status.menu_line())
            .unwrap_or_default()
    });
    // SAFETY: the menu is created, shown and destroyed here; the strings
    // outlive the calls that read them.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let status_text = HSTRING::from(status_line);
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(status_text.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit glide"));
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        // Without this the menu stays open when the user clicks elsewhere.
        let _ = SetForegroundWindow(window);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            cursor.x,
            cursor.y,
            None,
            window,
            None,
        );
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        if chosen.0 as usize == MENU_QUIT {
            let _ = DestroyWindow(window);
        }
    }
}

fn show_error(message: &str) {
    let text = HSTRING::from(message);
    // SAFETY: a modal message box with valid strings.
    unsafe { MessageBoxW(None, &text, w!("glide"), MB_ICONERROR) };
}
