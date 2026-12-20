//! "Model and key...": pick a provider, its model, and paste its key, as
//! Freefall for Mac's Settings > Models does. The key goes straight to
//! Windows Credential Manager (`keys::Vault`), never to a file or log; the
//! brain then restarts with the new model and the key in its environment.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{DEFAULT_GUI_FONT, GetStockObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBN_SELCHANGE,
    CBS_DROPDOWNLIST, CreateWindowExW, DefWindowProcW, DestroyWindow, ES_AUTOHSCROLL, ES_PASSWORD,
    GetWindowTextLengthW, GetWindowTextW, HMENU, IDCANCEL, IDOK, IsDialogMessageW, MSG,
    RegisterClassW, SW_SHOW, SendMessageW, SetForegroundWindow, SetWindowTextW, ShowWindow,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_SETFONT, WNDCLASSW, WS_BORDER,
    WS_CAPTION, WS_CHILD, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::keys::Vault;
use crate::model::{MODELS, Model, has_key_in_environment};

const ID_PROVIDER: i32 = 201;
const ID_MODEL: i32 = 202;
const ID_KEY: i32 = 203;
const WIDTH: i32 = 440;
const HEIGHT: i32 = 250;
const MARGIN: i32 = 14;
const LABEL_WIDTH: i32 = 70;

struct Dialog {
    window: HWND,
    provider_box: HWND,
    model_box: HWND,
    key_box: HWND,
    key_note: HWND,
}

thread_local! {
    static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

/// Open the window, or bring it forward, on the provider picked now.
pub fn show(current: Option<&'static Model>) {
    if let Some(window) = DIALOG.with_borrow(|d| d.as_ref().map(|d| d.window)) {
        // SAFETY: our own window.
        let _ = unsafe { SetForegroundWindow(window) };
        return;
    }
    let Ok(dialog) = create() else {
        return;
    };
    let window = dialog.window;
    DIALOG.with_borrow_mut(|d| *d = Some(dialog));
    let place = current
        .and_then(|model| MODELS.iter().position(|m| m == model))
        .unwrap_or(0);
    with_dialog(|d| {
        // SAFETY: our own combo box.
        unsafe { SendMessageW(d.provider_box, CB_SETCURSEL, Some(WPARAM(place)), None) };
    });
    provider_picked();
    // SAFETY: our own window.
    unsafe {
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
    }
}

/// Tab and Enter move between the window's controls.
pub fn handles_dialog_key(message: &MSG) -> bool {
    let Some(window) = DIALOG.with_borrow(|d| d.as_ref().map(|d| d.window)) else {
        return false;
    };
    // SAFETY: a message from this thread's queue and our own window.
    unsafe { IsDialogMessageW(window, message) }.as_bool()
}

fn with_dialog<R>(read: impl FnOnce(&Dialog) -> R) -> Option<R> {
    DIALOG.with_borrow(|d| d.as_ref().map(read))
}

fn selected() -> &'static Model {
    let place = with_dialog(|d| {
        // SAFETY: our own combo box.
        unsafe { SendMessageW(d.provider_box, CB_GETCURSEL, None, None) }.0
    })
    .unwrap_or(0);
    usize::try_from(place)
        .ok()
        .and_then(|place| MODELS.get(place))
        .unwrap_or(&MODELS[0])
}

/// A provider was picked: its model, and where its key stands.
fn provider_picked() {
    let provider = selected();
    let spec = super::shell::spec_for_switch(provider);
    let model = spec
        .split_once(':')
        .map_or(provider.default_model, |(_, m)| m);
    let saved = provider
        .keys
        .first()
        .is_some_and(|key| Vault::glide().read(key).is_some());
    let in_environment = provider.keys.iter().any(|key| has_key_in_environment(key));
    let note = key_note(provider, in_environment, saved);
    with_dialog(|d| {
        // SAFETY: our own controls.
        unsafe {
            let _ = SetWindowTextW(d.model_box, &HSTRING::from(model));
            let _ = SetWindowTextW(d.key_box, &HSTRING::new());
            let _ = SetWindowTextW(d.key_note, &HSTRING::from(note));
            let _ = EnableWindow(d.key_box, !provider.keys.is_empty());
        }
    });
}

/// Under the key box: where the provider's key stands, and where to get one.
fn key_note(provider: &Model, in_environment: bool, saved: bool) -> String {
    let Some(name) = provider.keys.first() else {
        return provider.key_hint.to_string();
    };
    if in_environment {
        format!("{name} is set in your environment, which wins over one pasted here.")
    } else if saved {
        format!("{name} is saved in glide. Paste a new one to replace it.")
    } else {
        format!("Paste your {name}. Get one: {}", provider.key_hint)
    }
}

/// Save the key, if one was pasted, then switch to the model.
fn save() {
    let provider = selected();
    let Some((model, key)) = with_dialog(|d| (text(d.model_box), text(d.key_box))) else {
        return;
    };
    if provider.names_another_provider(&model) {
        show_note(&format!(
            "That model is another provider's: pick its provider above, or type a {} model.",
            provider.name
        ));
        return;
    }
    if let (Some(name), false) = (provider.keys.first(), key.trim().is_empty()) {
        let saved = Vault::glide().save(name, &key);
        // Out of the window once read, saved or not.
        with_dialog(|d| {
            // SAFETY: our own edit control.
            let _ = unsafe { SetWindowTextW(d.key_box, &HSTRING::new()) };
        });
        if let Err(e) = saved {
            show_note(&format!("{name} was not saved: {e}"));
            return;
        }
    }
    if !provider.is_served() {
        show_note("Ollama does not answer on this PC: start it (ollama.com), then Save.");
        return;
    }
    if !provider.can_run(&crate::keys::has_key) {
        show_note(&format!(
            "{} needs its key first: paste it above.",
            provider.name
        ));
        return;
    }
    match super::shell::use_model(provider, provider.spec_for(&model)) {
        Ok(()) => close(),
        Err(why) => show_note(why),
    }
}

fn show_note(note: &str) {
    with_dialog(|d| {
        // SAFETY: our own static control.
        let _ = unsafe { SetWindowTextW(d.key_note, &HSTRING::from(note)) };
    });
}

fn close() {
    if let Some(dialog) = DIALOG.with_borrow_mut(Option::take) {
        // SAFETY: our own window, destroyed once.
        let _ = unsafe { DestroyWindow(dialog.window) };
    }
}

fn text(control: HWND) -> String {
    // SAFETY: the buffer holds the length Windows reported plus the NUL.
    unsafe {
        let length = GetWindowTextLengthW(control).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(control, &mut buffer).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }
}

fn create() -> windows::core::Result<Dialog> {
    let class = w!("glide.model");
    // SAFETY: plain Win32 calls with valid strings; the window procedure has
    // the signature Windows expects. Registering twice fails harmlessly.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        });
        let window = CreateWindowExW(
            WS_EX_TOPMOST,
            class,
            w!("glide: model and key"),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            200,
            200,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let field_x = MARGIN + LABEL_WIDTH;
        let field_width = WIDTH - field_x - 2 * MARGIN;
        let row = |n: i32| MARGIN + n * 34;
        label(window, w!("Provider:"), row(0))?;
        let provider_box = control(
            window,
            w!("COMBOBOX"),
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            (field_x, row(0), field_width, 200),
            ID_PROVIDER,
        )?;
        for provider in MODELS {
            let name = HSTRING::from(provider.name);
            SendMessageW(
                provider_box,
                CB_ADDSTRING,
                None,
                Some(LPARAM(name.as_ptr() as isize)),
            );
        }
        label(window, w!("Model:"), row(1))?;
        let model_box = control(
            window,
            w!("EDIT"),
            WS_BORDER | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            (field_x, row(1), field_width, 24),
            ID_MODEL,
        )?;
        label(window, w!("API key:"), row(2))?;
        let key_box = control(
            window,
            w!("EDIT"),
            WS_BORDER | WS_TABSTOP | WINDOW_STYLE((ES_AUTOHSCROLL | ES_PASSWORD) as u32),
            (field_x, row(2), field_width, 24),
            ID_KEY,
        )?;
        let key_note = control(
            window,
            w!("STATIC"),
            WINDOW_STYLE(0),
            (field_x, row(2) + 28, field_width, 36),
            0,
        )?;
        let button_y = HEIGHT - MARGIN - 64;
        control(
            window,
            w!("BUTTON"),
            WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
            (WIDTH - 2 * MARGIN - 172, button_y, 80, 26),
            IDOK.0,
        )
        .and_then(|button| set_text(button, w!("Save")))?;
        control(
            window,
            w!("BUTTON"),
            WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            (WIDTH - 2 * MARGIN - 86, button_y, 80, 26),
            IDCANCEL.0,
        )
        .and_then(|button| set_text(button, w!("Cancel")))?;
        let _ = SetFocus(Some(provider_box));
        Ok(Dialog {
            window,
            provider_box,
            model_box,
            key_box,
            key_note,
        })
    }
}

/// # Safety
/// `parent` must be a live window on this thread.
unsafe fn label(parent: HWND, text: PCWSTR, y: i32) -> windows::core::Result<()> {
    // SAFETY: the caller's contract.
    unsafe {
        let control = control(
            parent,
            w!("STATIC"),
            WINDOW_STYLE(0),
            (MARGIN, y + 4, LABEL_WIDTH, 20),
            0,
        )?;
        set_text(control, text).map(|_| ())
    }
}

/// # Safety
/// `control` must be a live window on this thread.
unsafe fn set_text(control: HWND, text: PCWSTR) -> windows::core::Result<HWND> {
    // SAFETY: the caller's contract; `text` is a constant string.
    unsafe { SetWindowTextW(control, text) }?;
    Ok(control)
}

/// A control in the standard dialog font.
///
/// # Safety
/// `parent` must be a live window on this thread.
unsafe fn control(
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

extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_COMMAND => {
            let notification = ((wparam.0 >> 16) & 0xFFFF) as u32;
            match (wparam.0 & 0xFFFF) as i32 {
                ID_PROVIDER if notification == CBN_SELCHANGE => provider_picked(),
                id if id == IDOK.0 => save(),
                id if id == IDCANCEL.0 => close(),
                _ => {}
            }
            LRESULT(0)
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

    fn provider(vendor: &str) -> &'static Model {
        MODELS.iter().find(|m| m.vendor == vendor).unwrap()
    }

    #[test]
    fn the_key_note_says_where_the_key_stands() {
        let openai = provider("openai");
        assert!(key_note(openai, true, true).contains("environment"));
        assert!(key_note(openai, false, true).contains("saved in glide"));
        let missing = key_note(openai, false, false);
        assert!(missing.contains("OPENAI_API_KEY"), "{missing}");
        assert!(missing.contains("platform.openai.com"), "{missing}");
    }

    #[test]
    fn a_provider_without_a_key_says_why() {
        assert!(key_note(provider("ollama"), false, false).contains("no key needed"));
    }
}
