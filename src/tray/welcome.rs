//! "Get started": the window a new install opens with, and the tray menu's
//! "Get started...". Three steps from install to a first task: a model and
//! its key, a way to ask, and a task to try. Without them a new user meets
//! the scripted demo and an empty popover, and takes glide for broken.
//!
//! Each step's button opens what it names; the window says what is set
//! already, read again whenever it comes back to the front.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow, IDCANCEL,
    IDOK, IsDialogMessageW, MSG, RegisterClassW, SW_SHOW, SetForegroundWindow, ShowWindow,
    WA_INACTIVE, WINDOW_STYLE, WM_ACTIVATE, WM_CLOSE, WM_COMMAND, WNDCLASSW, WS_CAPTION, WS_POPUP,
    WS_SYSMENU, WS_TABSTOP,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::controls::{control, set_text};
use crate::model::Model;

const ID_MODEL: i32 = 301;
const ID_HANDS_FREE: i32 = 302;
/// The default button, so Enter opens glide.
const ID_OPEN: i32 = IDOK.0;
const WIDTH: i32 = 540;
const HEIGHT: i32 = 400;
const MARGIN: i32 = 16;
const BUTTON_WIDTH: i32 = 150;
const STEP_HEIGHT: i32 = 92;

/// What the tray tells the window, and does for its buttons.
pub struct Tray {
    /// The brain's model, when glide picked it (None: Freefall's own
    /// config did, or no brain is up yet).
    pub model: fn() -> Option<&'static Model>,
    pub brain_ready: fn() -> bool,
    pub hands_free_on: fn() -> bool,
    pub turn_on_hands_free: fn(),
    pub open_glide: fn(),
    pub open_model_dialog: fn(),
}

struct Welcome {
    window: HWND,
    model_note: HWND,
    hands_free_button: HWND,
    tray: Tray,
}

thread_local! {
    static WELCOME: RefCell<Option<Welcome>> = const { RefCell::new(None) };
}

/// Open the window, or bring it forward.
pub fn show(tray: Tray) {
    if let Some(window) = WELCOME.with_borrow(|w| w.as_ref().map(|w| w.window)) {
        // SAFETY: our own window.
        let _ = unsafe { SetForegroundWindow(window) };
        return;
    }
    let Ok(welcome) = create(tray) else {
        return;
    };
    let window = welcome.window;
    WELCOME.with_borrow_mut(|w| *w = Some(welcome));
    refresh();
    // SAFETY: our own window.
    unsafe {
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
    }
}

/// Tab and Enter move between the window's buttons.
pub fn handles_dialog_key(message: &MSG) -> bool {
    let Some(window) = WELCOME.with_borrow(|w| w.as_ref().map(|w| w.window)) else {
        return false;
    };
    // SAFETY: a message from this thread's queue and our own window.
    unsafe { IsDialogMessageW(window, message) }.as_bool()
}

/// Where step one stands: the model glide runs, or that it runs the demo.
fn model_line(model: Option<&Model>, brain_ready: bool) -> String {
    match model {
        None if brain_ready => "Done: glide uses the model set in Freefall's own config \
             (~/.config/freefall/config.toml). Pick another here to use glide's."
            .into(),
        None => "glide's brain is starting...".into(),
        Some(model) if model.is_scripted() => "Not yet: glide runs a scripted demo. Paste a key \
             from OpenAI, Gemini, Anthropic, OpenRouter or DeepSeek, or pick Ollama for a model \
             on this PC."
            .into(),
        Some(model) => format!("Done: glide uses {}. Change it here any time.", model.name),
    }
}

/// Read the steps' state again: the model may have changed meanwhile.
fn refresh() {
    WELCOME.with_borrow(|w| {
        let Some(w) = w else {
            return;
        };
        let line = HSTRING::from(model_line((w.tray.model)(), (w.tray.brain_ready)()));
        let listening = (w.tray.hands_free_on)();
        let button = if listening {
            w!("Listening for \"Hey glide\"")
        } else {
            w!("Listen for \"Hey glide\"")
        };
        // SAFETY: our own controls.
        unsafe {
            let _ = set_text(w.model_note, PCWSTR(line.as_ptr()));
            let _ = set_text(w.hands_free_button, button);
            let _ = EnableWindow(w.hands_free_button, !listening);
        }
    });
}

fn close() {
    if let Some(welcome) = WELCOME.with_borrow_mut(Option::take) {
        // SAFETY: our own window, destroyed once.
        let _ = unsafe { DestroyWindow(welcome.window) };
    }
}

/// Run a step's button: the tray call, outside the window's borrow (it
/// may open another window, or call back here).
fn pressed(pick: fn(&Tray) -> fn()) {
    if let Some(action) = WELCOME.with_borrow(|w| w.as_ref().map(|w| pick(&w.tray))) {
        action();
    }
    refresh();
}

/// # Safety
/// `parent` must be a live window on this thread.
unsafe fn text(
    parent: HWND,
    text: PCWSTR,
    (x, y, width, height): (i32, i32, i32, i32),
) -> windows::core::Result<HWND> {
    // SAFETY: the caller's contract.
    unsafe {
        let label = control(
            parent,
            w!("STATIC"),
            WINDOW_STYLE(0),
            (x, y, width, height),
            0,
        )?;
        set_text(label, text)
    }
}

/// # Safety
/// `parent` must be a live window on this thread.
unsafe fn button(
    parent: HWND,
    label: PCWSTR,
    style: i32,
    (x, y): (i32, i32),
    id: i32,
) -> windows::core::Result<HWND> {
    // SAFETY: the caller's contract.
    unsafe {
        let button = control(
            parent,
            w!("BUTTON"),
            WS_TABSTOP | WINDOW_STYLE(style as u32),
            (x, y, BUTTON_WIDTH, 28),
            id,
        )?;
        set_text(button, label)
    }
}

fn create(tray: Tray) -> windows::core::Result<Welcome> {
    let class = w!("glide.welcome");
    // SAFETY: plain Win32 calls with valid strings; the window procedure has
    // the signature Windows expects. Registering twice fails harmlessly.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hInstance: instance.into(),
            lpszClassName: class,
            // The dialog grey its text controls are drawn on.
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            ..Default::default()
        });
        let window = CreateWindowExW(
            Default::default(),
            class,
            w!("glide: get started"),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            220,
            160,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let inner = WIDTH - 2 * MARGIN - 16;
        let words = inner - BUTTON_WIDTH - MARGIN;
        let button_x = MARGIN + words + MARGIN;
        text(
            window,
            w!(
                "glide does tasks on this PC when you ask, out loud or typed. Three steps to a first task:"
            ),
            (MARGIN, MARGIN, inner, 20),
        )?;
        let step = |n: i32| MARGIN + 34 + n * STEP_HEIGHT;
        text(
            window,
            w!("1. Pick a model and paste its key"),
            (MARGIN, step(0), words, 18),
        )?;
        let model_note = text(window, w!(""), (MARGIN, step(0) + 20, words, 54))?;
        button(
            window,
            w!("Model and key..."),
            BS_PUSHBUTTON,
            (button_x, step(0)),
            ID_MODEL,
        )?;
        text(
            window,
            w!("2. Choose how to ask"),
            (MARGIN, step(1), words, 18),
        )?;
        text(
            window,
            w!(
                "Hold Ctrl+Space and speak, or type in glide's window. Or let glide listen: say \"Hey glide, open Calculator\", with no key held."
            ),
            (MARGIN, step(1) + 20, words, 54),
        )?;
        let hands_free_button = button(
            window,
            w!(""),
            BS_PUSHBUTTON,
            (button_x, step(1)),
            ID_HANDS_FREE,
        )?;
        text(
            window,
            w!("3. Try a first task"),
            (MARGIN, step(2), words, 18),
        )?;
        text(
            window,
            w!(
                "Open glide, pick Drive (glide clicks and types for you, and asks before it sends, pays or deletes), then ask: \"open Calculator and work out 12 times 7\"."
            ),
            (MARGIN, step(2) + 20, words, 54),
        )?;
        let open = button(
            window,
            w!("Open glide"),
            BS_DEFPUSHBUTTON,
            (button_x, step(2)),
            ID_OPEN,
        )?;
        let _ = SetFocus(Some(open));
        let footer_y = HEIGHT - MARGIN - 66;
        text(
            window,
            w!("Open this again from glide's tray menu: Get started."),
            (MARGIN, footer_y + 6, words, 18),
        )?;
        button(
            window,
            w!("Close"),
            BS_PUSHBUTTON,
            (button_x, footer_y),
            IDCANCEL.0,
        )?;
        Ok(Welcome {
            window,
            model_note,
            hands_free_button,
            tray,
        })
    }
}

extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as i32 {
                ID_MODEL => pressed(|tray| tray.open_model_dialog),
                ID_HANDS_FREE => pressed(|tray| tray.turn_on_hands_free),
                ID_OPEN => pressed(|tray| tray.open_glide),
                id if id == IDCANCEL.0 => close(),
                _ => {}
            }
            LRESULT(0)
        }
        // Back in front: a model saved or listening turned on meanwhile.
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE => {
            refresh();
            // SAFETY: the default handling for our own window.
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        WM_CLOSE => {
            close();
            LRESULT(0)
        }
        // SAFETY: the default handling for our own window.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MODELS;

    #[test]
    fn step_one_says_whether_a_real_model_is_set() {
        let demo = MODELS.iter().find(|m| m.is_scripted()).unwrap();
        let real = MODELS.iter().find(|m| !m.is_scripted()).unwrap();
        assert!(model_line(Some(demo), true).starts_with("Not yet"));
        assert!(model_line(Some(real), true).contains(real.name));
        assert!(model_line(None, false).contains("starting"));
        assert!(model_line(None, true).contains("Freefall's own config"));
    }
}
