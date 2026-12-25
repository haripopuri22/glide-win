//! The Win32 side of the tray: a hidden window that owns the notification
//! icon and its menu. The brain starts on a worker thread, so the icon is
//! there at once; the worker posts a message when the brain is ready or
//! failed. A timer then watches the brain, and adds the icon if the taskbar
//! was not there yet.
//!
//! The tray's state is only borrowed to read or change it, never while a
//! Windows call runs: a call to the shell can dispatch messages to this
//! window, which read the state again.

use super::state::{TalkKeyHold, TrayState};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFY_ICON_MESSAGE,
    NOTIFYICONDATAW, Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, IDI_APPLICATION, IDYES, LoadIconW, MB_DEFBUTTON2,
    MB_ICONERROR, MB_ICONWARNING, MB_YESNO, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR,
    MF_STRING, MSG, MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SW_SHOWNORMAL, SetForegroundWindow, SetTimer, TPM_BOTTOMALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WINDOW_EX_STYLE, WM_APP,
    WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER,
    WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::agents::{self, AgentSession};
use super::hands_free::{self, Listening, WM_HANDS_FREE};
use super::popover;
use super::status::{BrainStatus, failure_message};
use super::talk_key::{self, HOTKEY_ID, KEYS, RELEASE_TIMER, Talked};
use crate::brain::BrainProcess;
use crate::keys::has_key;
use crate::model::{BrainModels, FreefallConfig, MODELS, Model};
use crate::run_brain;
use crate::settings::{Settings, settings_file};
use crate::voice::speaker;

/// The icon reports mouse events with this message.
const WM_TRAY: u32 = WM_APP + 1;
/// The brain worker has a result.
const WM_BRAIN: u32 = WM_APP + 2;
const ICON_ID: u32 = 1;
const WATCH_TIMER: usize = 1;
const WATCH_EVERY_MS: u32 = 2_000;
const MENU_OPEN_POPOVER: usize = 1;
const MENU_OPEN_LOG: usize = 2;
const MENU_QUIT: usize = 3;
const MENU_AGENTS: usize = 4;
const MENU_OPEN_AGENTS_LOG: usize = 5;
const MENU_HANDS_FREE: usize = 6;
const MENU_REPLIES: usize = 7;
const MENU_TALK_KEY: usize = 8;
const MENU_MODEL_DIALOG: usize = 9;
const MENU_LIVE: usize = 10;
const MENU_ENTER_ASKS: usize = 11;
const MENU_GET_STARTED: usize = 12;
/// Live mode's default model is Gemini's, as in Freefall.
const LIVE_KEY: &str = "GEMINI_API_KEY";
/// Hands-free hears an utterance only after the silence that ends it: what
/// was said in a push to talk arrives just after the keys come up.
const AFTER_PUSH_TO_TALK: Duration = Duration::from_secs(2);
/// Likewise, what the microphone heard while glide spoke a reply.
const AFTER_SPEAKING: Duration = Duration::from_secs(2);
/// What hands-free listening says when "Hey glide" was heard alone.
const WOKE_LINE: &str = "listening... say what to do";
const FOLLOW_UP_LINE: &str = "listening for a follow-up... just say it, no \"Hey glide\" needed";
/// The Model submenu's items are this plus their place in `MODELS`.
const MENU_FIRST_MODEL: usize = 100;

struct Tray {
    window: HWND,
    status: BrainStatus,
    /// The planner glide chose; None when Freefall's own config chose.
    model: Option<&'static Model>,
    icon_shown: bool,
    /// Held so the brain runs as long as the tray; dropping it stops the brain.
    brain: Option<BrainProcess>,
    brain_result: Receiver<Result<BrainProcess, String>>,
    /// Explorer sends this when the taskbar is created again after a crash.
    taskbar_created: u32,
    /// Whether hold-to-talk is on, for the menu.
    talk_line: String,
    /// Whether other agents may work through glide (saved in settings).
    agents_on: bool,
    /// The app session they work through, while the brain is ready.
    agents: Option<AgentSession>,
    /// Why that session ended, until it is turned on again.
    agents_note: Option<String>,
    /// Whether to listen for "Hey glide" (saved in settings).
    hands_free_on: bool,
    /// Hands-free listens for a follow-up to the last task now.
    awaiting_follow_up: bool,
    /// glide's replies are said aloud.
    replies_on: bool,
    /// Hold-to-talk (Ctrl+Space) is wanted; the tray may still not hold it.
    talk_key_on: bool,
    /// A plain Enter in a text box asks first (saved in settings).
    enter_asks_on: bool,
    /// Listening for it, once the brain is ready.
    hands_free: Option<Listening>,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Read or change the tray's state. `change` must not call Windows.
fn with_tray<R>(change: impl FnOnce(&mut Tray) -> R) -> Option<R> {
    TRAY.with_borrow_mut(|tray| tray.as_mut().map(change))
}

/// Run the tray until Quit. Returns the process exit code.
pub fn run() -> i32 {
    let Some(_only_instance) = claim_single_instance() else {
        show_error("glide is already running: its icon is in the tray, by the clock.");
        return 0;
    };
    // An earlier run's record is not this run's: doctor reads none until
    // this run writes its own.
    super::state::forget();
    match open() {
        Ok(()) => {
            pump_messages();
            popover::close();
            // Dropping the state stops the brain.
            TRAY.with_borrow_mut(Option::take);
            0
        }
        Err(message) => {
            show_error(&message);
            1
        }
    }
}

/// The tray's mutex in this sign-in session; `glide doctor` looks for it.
pub const TRAY_MUTEX: &str = "Local\\glide.tray";

/// A named mutex for this sign-in session: only one tray, so only one brain.
/// Windows releases it when this process ends, however it ends.
fn claim_single_instance() -> Option<HANDLE> {
    // SAFETY: a named mutex in this session's namespace, owned by this process.
    let mutex = unsafe { CreateMutexW(None, true, &HSTRING::from(TRAY_MUTEX)) }.ok()?;
    // SAFETY: read right after the call that set it.
    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    (!already_running).then_some(mutex)
}

fn open() -> Result<(), String> {
    let window = create_window()?;
    // SAFETY: a constant, NUL-terminated name.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let models = run_brain::brain_models(None);
    let model = models.planner.as_deref().and_then(Model::find);
    let brain_result = start_brain_in_background(window, models);
    // A new install: no choice saved yet. Saving one now opens it only once.
    let first_run = !settings_file().exists();
    let settings = Settings::load(&settings_file());
    let talk_line = take_talk_key(window, !settings.talk_key_off);
    speaker::set_on(!settings.silent_replies);
    TRAY.with_borrow_mut(|tray| {
        *tray = Some(Tray {
            window,
            status: BrainStatus::Starting,
            model,
            icon_shown: false,
            brain: None,
            brain_result,
            taskbar_created,
            talk_line,
            agents_on: settings.agents,
            agents: None,
            agents_note: None,
            hands_free_on: settings.hands_free,
            awaiting_follow_up: false,
            replies_on: !settings.silent_replies,
            talk_key_on: !settings.talk_key_off,
            enter_asks_on: !settings.enter_asks_off,
            hands_free: None,
        })
    });
    // At sign-in the taskbar may not be there yet: the timer and
    // TaskbarCreated add the icon then.
    show_icon_if_missing();
    if first_run {
        let _ = Settings::update(&settings_file(), |_| {});
        show_get_started();
    }
    // SAFETY: a timer on our own window; WM_TIMER arrives on this thread.
    unsafe { SetTimer(Some(window), WATCH_TIMER, WATCH_EVERY_MS, None) };
    Ok(())
}

fn start_brain_in_background(
    window: HWND,
    models: BrainModels,
) -> Receiver<Result<BrainProcess, String>> {
    let (sender, receiver) = channel();
    // A window handle is a plain number that any thread may post to.
    let window_id = window.0 as isize;
    thread::spawn(move || {
        let _ = sender.send(run_brain::start_for_tray(&models, super::owner_token()));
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
        // Never shown: it only receives the icon's, the timer's and the worker's messages.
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

/// Tell the shell about the icon. False when the shell did not take it.
fn notify_icon(window: HWND, action: NOTIFY_ICON_MESSAGE, status: &BrainStatus) -> bool {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        // SAFETY: a stock system icon.
        hIcon: unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default(),
        ..Default::default()
    };
    let tip: Vec<u16> = status.tooltip().encode_utf16().collect();
    data.szTip[..tip.len()].copy_from_slice(&tip);
    // SAFETY: `data` is a filled NOTIFYICONDATAW of the size it states.
    unsafe { Shell_NotifyIconW(action, &data) }.as_bool()
}

fn pump_messages() {
    let mut message = MSG::default();
    // SAFETY: the standard message loop on the thread that owns the window.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            if popover::handles_dialog_key(&message)
                || super::model_dialog::handles_dialog_key(&message)
                || super::welcome::handles_dialog_key(&message)
            {
                continue;
            }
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
            match lparam.0 as u32 {
                WM_LBUTTONUP => show_popover(),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(window),
                _ => {}
            }
            LRESULT(0)
        }
        WM_BRAIN => {
            take_brain_result();
            LRESULT(0)
        }
        WM_HANDS_FREE => {
            hands_free_heard();
            LRESULT(0)
        }
        WM_HOTKEY if wparam.0 == HOTKEY_ID as usize => {
            talk_pressed(window);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == RELEASE_TIMER => {
            talk_check_release(window);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == WATCH_TIMER => {
            watch_brain();
            watch_agents();
            show_icon_if_missing();
            LRESULT(0)
        }
        WM_DESTROY => {
            talk_key::unregister(window);
            remove_icon();
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ if is_taskbar_created(message) => {
            with_tray(|tray| tray.icon_shown = false);
            show_icon_if_missing();
            LRESULT(0)
        }
        // SAFETY: every other message gets Windows' default handling.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn take_brain_result() {
    let Some(Ok(result)) = with_tray(|tray| tray.brain_result.try_recv()) else {
        return;
    };
    let status = match result {
        Ok(brain) => {
            let status = BrainStatus::Ready {
                url: brain.endpoint().session_url(),
            };
            with_tray(|tray| tray.brain = Some(brain));
            status
        }
        Err(reason) => BrainStatus::Failed { reason },
    };
    set_status(status);
    start_agents_if_on();
    start_hands_free_if_on();
}

/// While a task of the user's runs, the agents' session waits: the brain
/// serves MCP only while one session is connected.
pub fn pause_agents() {
    with_tray(|tray| tray.agents = None);
}

/// After the user's task: connect the agents' session again, if it is on.
pub fn resume_agents() {
    start_agents_if_on();
}

/// Connect the app session for other agents, if they may use glide, the
/// brain is ready and no task of the user's is running.
fn start_agents_if_on() {
    if popover::task_running() {
        return;
    }
    let Some(Some(url)) = with_tray(|tray| match (&tray.status, &tray.agents) {
        (BrainStatus::Ready { url }, None) if tray.agents_on => Some(url.clone()),
        _ => None,
    }) else {
        return;
    };
    match AgentSession::start(&url) {
        Ok(session) => {
            with_tray(|tray| {
                tray.agents = Some(session);
                tray.agents_note = None;
            });
        }
        Err(e) => show_error(&format!("glide cannot connect for other agents: {e}")),
    }
}

/// An app session that ended on its own (Esc twice, no frames, the brain
/// closed) turns agents off, saved, and the menu says so until the user
/// turns them on again.
fn watch_agents() {
    let ended = with_tray(|tray| {
        let status = tray.agents.as_mut()?.ended()?;
        tray.agents = None;
        tray.agents_on = false;
        tray.agents_note = Some(format!("Agents: stopped ({status}); see the agents' log"));
        Some(())
    })
    .flatten();
    if ended.is_some() {
        save_agents(false);
    }
}

fn save_agents(on: bool) {
    if let Err(e) = Settings::update(&settings_file(), |s| s.agents = on) {
        show_error(&format!("glide could not save this choice: {e}"));
    }
}

/// The "Get started" window, with what it reads and does in the tray.
fn show_get_started() {
    super::welcome::show(super::welcome::Tray {
        model: || with_tray(|tray| tray.model).flatten(),
        brain_ready: || {
            with_tray(|tray| matches!(tray.status, BrainStatus::Ready { .. })).unwrap_or(false)
        },
        hands_free_on: || with_tray(|tray| tray.hands_free_on).unwrap_or(false),
        turn_on_hands_free: || {
            if with_tray(|tray| !tray.hands_free_on).unwrap_or(false) {
                toggle_hands_free();
            }
        },
        open_glide: show_popover,
        open_model_dialog: || super::model_dialog::show(with_tray(|tray| tray.model).flatten()),
    });
}

/// Start or stop listening for "Hey glide", and save the choice.
fn toggle_hands_free() {
    let Some(on) = with_tray(|tray| {
        tray.hands_free_on = !tray.hands_free_on;
        tray.hands_free_on
    }) else {
        return;
    };
    save_hands_free(on);
    if on {
        start_hands_free_if_on();
    } else {
        stop_hands_free();
    }
}

/// Listen for "Hey glide" if it is on and the brain is ready: a request
/// heard before then could not run.
fn start_hands_free_if_on() {
    let Some(Some(window)) = with_tray(|tray| {
        let ready = matches!(tray.status, BrainStatus::Ready { .. });
        (tray.hands_free_on && ready && tray.hands_free.is_none()).then_some(tray.window)
    }) else {
        return;
    };
    let listening = Listening::start(window);
    with_tray(|tray| tray.hands_free = Some(listening));
}

fn stop_hands_free() {
    // Dropped outside `with_tray`: stopping waits for the thread.
    let stopped = with_tray(|tray| tray.hands_free.take());
    drop(stopped);
}

/// Take Ctrl+Space for hold-to-talk, or give it back, and tell `glide
/// doctor` which. The line the tray menu shows for it.
fn take_talk_key(window: HWND, on: bool) -> String {
    let (hold, line) = if on {
        match talk_key::register(window) {
            Ok(()) => (TalkKeyHold::Held, format!("Hold {KEYS} to talk")),
            Err(why) => (TalkKeyHold::Taken, why),
        }
    } else {
        talk_key::unregister(window);
        (
            TalkKeyHold::Off,
            format!("{KEYS} is off: say \"Hey glide\", or type"),
        )
    };
    TrayState {
        talk_key: hold,
        keys: keys_the_brain_gets(),
    }
    .write();
    line
}

/// Turn hold-to-talk on or off, and save the choice. Off gives Ctrl+Space
/// back to other apps; hands-free and typing still work.
fn toggle_talk_key(window: HWND) {
    if talk_key::is_held() {
        talk_ended(talk_key::finish(window));
    }
    let Some(on) = with_tray(|tray| {
        tray.talk_key_on = !tray.talk_key_on;
        tray.talk_key_on
    }) else {
        return;
    };
    let line = take_talk_key(window, on);
    with_tray(|tray| tray.talk_line = line);
    if let Err(e) = Settings::update(&settings_file(), |s| s.talk_key_off = !on) {
        show_error(&format!("glide could not save this choice: {e}"));
    }
}

/// Say glide's replies aloud, or stop, and save the choice.
fn toggle_replies() {
    let Some(on) = with_tray(|tray| {
        tray.replies_on = !tray.replies_on;
        tray.replies_on
    }) else {
        return;
    };
    speaker::set_on(on);
    if let Err(e) = Settings::update(&settings_file(), |s| s.silent_replies = !on) {
        show_error(&format!("glide could not save this choice: {e}"));
    }
}

/// Ask before a plain Enter in a text box, or stop asking, save the choice
/// and start the brain again, which reads it when it starts. If it cannot
/// start again now, nothing changes: the menu never shows a choice the
/// running brain does not have.
fn toggle_enter_asks() {
    let Some(on) = with_tray(|tray| !tray.enter_asks_on) else {
        return;
    };
    if popover::task_running() {
        show_error("Stop the task or Live first: changing this starts glide's brain again.");
        return;
    }
    if let Err(e) = Settings::update(&settings_file(), |s| s.enter_asks_off = !on) {
        show_error(&format!("glide could not save this choice: {e}"));
        return;
    }
    match restart_brain(run_brain::brain_models(None)) {
        Ok(()) => {
            with_tray(|tray| tray.enter_asks_on = on);
        }
        Err(why) => {
            let _ = Settings::update(&settings_file(), |s| s.enter_asks_off = on);
            show_error(why);
        }
    }
}

fn save_hands_free(on: bool) {
    if let Err(e) = Settings::update(&settings_file(), |s| s.hands_free = on) {
        show_error(&format!("glide could not save this choice: {e}"));
    }
}

/// What hands-free listening heard: "Hey glide" alone, a request, or why
/// it stopped (then it is off until glide starts again or it is turned on
/// again: the saved choice stays, as the cause may pass, a headset
/// unplugged). While the talk keys are held, and just after, the push to
/// talk is the request: what hands-free heard meanwhile is set aside.
fn hands_free_heard() {
    let heard = with_tray(|tray| tray.hands_free.as_ref().map(Listening::take))
        .flatten()
        .unwrap_or_default();
    for heard in heard {
        let pushed = talk_key::held_within(AFTER_PUSH_TO_TALK);
        // "Hey glide" while glide speaks interrupts it; anything else heard
        // then is most likely glide itself.
        if matches!(heard, hands_free::Heard::Woke) && !pushed {
            popover::quiet();
        }
        let echo = !pushed
            && !matches!(heard, hands_free::Heard::Woke)
            && speaker::spoke_within(AFTER_SPEAKING);
        if (pushed || echo) && !matches!(heard, hands_free::Heard::Failed(_)) {
            if let hands_free::Heard::Request(wav) = heard {
                let _ = std::fs::remove_file(wav);
                // The user may have meant it: say so, to say it again.
                if echo {
                    popover::show_talk_ended(
                        "(set aside: heard while glide spoke; say it again if it was you)",
                    );
                }
            }
            continue;
        }
        let Some(status) = with_tray(|tray| tray.status.clone()) else {
            return;
        };
        let after_task = with_tray(|tray| {
            std::mem::replace(
                &mut tray.awaiting_follow_up,
                matches!(heard, hands_free::Heard::AwaitingFollowUp),
            )
        })
        .unwrap_or(false);
        match heard {
            hands_free::Heard::Woke => {
                popover::show_listening(&status, WOKE_LINE);
            }
            hands_free::Heard::AwaitingFollowUp => {
                // A task started meanwhile (typed): no follow-up to it.
                if popover::task_running() {
                    end_follow_up();
                } else {
                    popover::show_listening(&status, FOLLOW_UP_LINE);
                }
            }
            hands_free::Heard::NoRequest if after_task => {
                popover::show_talk_ended(
                    "(no follow-up heard: say \"Hey glide\" for the next request)",
                );
            }
            hands_free::Heard::NoRequest => {
                popover::show_talk_ended("(no request heard after \"Hey glide\")");
            }
            hands_free::Heard::Unheard(why) => {
                popover::show_talk_ended(&format!("(glide could not hear that request: {why})"));
            }
            // While a task runs, it waits its turn.
            hands_free::Heard::Request(wav) => popover::run_spoken(&status, &wav, None),
            hands_free::Heard::Failed(why) => {
                with_tray(|tray| tray.hands_free_on = false);
                stop_hands_free();
                show_error(&format!(
                    "glide stopped listening for \"Hey glide\": {why}. It listens again when glide starts, or when you turn it on in the menu."
                ));
            }
        }
    }
}

/// A spoken task ended well, with none waiting: hands-free, when on,
/// listens for a follow-up to it.
pub fn listen_for_follow_up() {
    with_tray(|tray| {
        if let Some(listening) = &tray.hands_free {
            listening.listen_for_follow_up();
        }
    });
}

/// A task started: no follow-up to the last one is listened for.
pub fn end_follow_up() {
    with_tray(|tray| {
        tray.awaiting_follow_up = false;
        if let Some(listening) = &tray.hands_free {
            listening.end_follow_up();
        }
    });
}

/// Turn other agents' access on or off, and save the choice.
fn toggle_agents() {
    let Some(on) = with_tray(|tray| {
        tray.agents_on = !tray.agents_on;
        tray.agents_note = None;
        if !tray.agents_on {
            tray.agents = None;
        }
        tray.agents_on
    }) else {
        return;
    };
    save_agents(on);
    start_agents_if_on();
}

/// A brain that was ready and has stopped is a failure the user should see.
fn watch_brain() {
    let ended = with_tray(|tray| {
        let status = tray.brain.as_mut()?.exit_status()?;
        tray.brain = None;
        Some(status)
    })
    .flatten();
    if let Some(status) = ended {
        with_tray(|tray| tray.agents = None);
        set_status(BrainStatus::Failed {
            reason: format!("the brain stopped ({status})"),
        });
    }
}

fn set_status(status: BrainStatus) {
    let Some(window) = with_tray(|tray| {
        tray.status = status.clone();
        tray.window
    }) else {
        return;
    };
    notify_icon(window, NIM_MODIFY, &status);
    popover::set_brain(&status);
    // A request heard while no brain is ready could not run: listening
    // starts again when one is.
    if !matches!(status, BrainStatus::Ready { .. }) {
        stop_hands_free();
    }
    if let BrainStatus::Failed { reason } = &status {
        show_error(&failure_message(reason, &run_brain::log_file()));
    }
}

fn show_icon_if_missing() {
    let missing = with_tray(|tray| (!tray.icon_shown).then(|| (tray.window, tray.status.clone())));
    let Some((window, status)) = missing.flatten() else {
        return;
    };
    if notify_icon(window, NIM_ADD, &status) {
        with_tray(|tray| tray.icon_shown = true);
    }
}

fn remove_icon() {
    if let Some((window, status)) = with_tray(|tray| (tray.window, tray.status.clone())) {
        notify_icon(window, NIM_DELETE, &status);
        with_tray(|tray| tray.icon_shown = false);
    }
}

/// The talk keys went down. Pressed again while held (Space up and down
/// between two checks), they end the first push to talk and start another.
fn talk_pressed(window: HWND) {
    // The recording must not catch glide's own voice.
    popover::quiet();
    if talk_key::is_held() {
        talk_ended(talk_key::finish(window));
    }
    let Some(status) = with_tray(|tray| tray.status.clone()) else {
        return;
    };
    // Ctrl held down would turn what Drive types into shortcuts.
    if popover::drive_task_running() {
        popover::show_talk_ended(&format!(
            "(not while a task types: release {KEYS}, and say \"Hey glide\" instead)"
        ));
        return;
    }
    if !popover::show_listening(&status, &format!("listening... release {KEYS} to send")) {
        return;
    }
    if let Err(why) = talk_key::pressed(window) {
        popover::show_talk_ended(&why);
    }
}

/// While the keys are held, nothing; once released, send what was said.
fn talk_check_release(window: HWND) {
    if let Some(talked) = talk_key::check_release(window) {
        talk_ended(Some(talked));
    }
}

fn talk_ended(talked: Option<Result<Talked, String>>) {
    let Some(talked) = talked else {
        return;
    };
    let Some(status) = with_tray(|tray| tray.status.clone()) else {
        return;
    };
    match talked {
        Ok(Talked::Speech { wav, cut }) => {
            let note = cut.then_some("(only the first 2 minutes were sent)");
            popover::run_spoken(&status, &wav, note);
        }
        Ok(Talked::Tap) => {
            popover::show_talk_ended(&format!("(too short: hold {KEYS} while you talk)"));
        }
        Err(why) => popover::show_talk_ended(&why),
    }
}

fn show_popover() {
    if let Some(status) = with_tray(|tray| tray.status.clone()) {
        popover::show(&status);
    }
}

fn is_taskbar_created(message: u32) -> bool {
    with_tray(|tray| tray.taskbar_created != 0 && tray.taskbar_created == message).unwrap_or(false)
}

fn show_menu(window: HWND) {
    let Some((
        (status_line, current, starting, talk_line),
        (agents_on, agents_line, hands_free_on, replies_on, talk_key_on, enter_asks_on),
    )) = with_tray(|tray| {
        let starting = tray.status == BrainStatus::Starting;
        let agents_line = if tray.agents.is_some() {
            Some("Agents can see your screen (dry-run first)".to_string())
        } else if tray.agents_on && tray.agents_note.is_none() {
            Some("Agents: waiting for your task or the brain".to_string())
        } else {
            tray.agents_note.clone()
        };
        (
            (
                tray.status.menu_line(),
                tray.model,
                starting,
                tray.talk_line.clone(),
            ),
            (
                tray.agents_on,
                agents_line,
                tray.hands_free_on,
                tray.replies_on,
                tray.talk_key_on,
                tray.enter_asks_on,
            ),
        )
    })
    else {
        return;
    };
    let model_names: Vec<HSTRING> = MODELS
        .iter()
        .map(|m| HSTRING::from(model_label(m)))
        .collect();
    // SAFETY: the menu is created, shown and destroyed here; the strings
    // outlive the calls that read them.
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let status_text = HSTRING::from(status_line);
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(status_text.as_ptr()));
        let talk_text = HSTRING::from(talk_line);
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(talk_text.as_ptr()));
        let agents_text = agents_line.map(HSTRING::from);
        if let Some(text) = &agents_text {
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(text.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN_POPOVER, w!("Open glide"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_GET_STARTED, w!("Get started..."));
        let (live_flags, live_text) = if has_key(LIVE_KEY) {
            (MF_STRING, w!("Talk with Live (preview)"))
        } else {
            (
                MF_STRING | MF_GRAYED,
                w!("Talk with Live (preview): save GEMINI_API_KEY, then restart glide"),
            )
        };
        let _ = AppendMenuW(menu, live_flags, MENU_LIVE, live_text);
        // In the menu itself, not only under Model: that submenu is greyed
        // while a brain starts, and the window says so itself.
        let _ = AppendMenuW(menu, MF_STRING, MENU_MODEL_DIALOG, w!("Model and key..."));
        if let Ok(models) = CreatePopupMenu() {
            for (place, (model, name)) in MODELS.iter().zip(&model_names).enumerate() {
                let mut flags = MF_STRING;
                if current == Some(model) {
                    flags |= MF_CHECKED;
                }
                if !model.can_run(&has_key) || !model.is_served() {
                    flags |= MF_GRAYED;
                }
                let _ = AppendMenuW(
                    models,
                    flags,
                    MENU_FIRST_MODEL + place,
                    PCWSTR(name.as_ptr()),
                );
            }
            // One brain at a time: no switching while one is starting.
            let flags = if starting {
                MF_POPUP | MF_GRAYED
            } else {
                MF_POPUP
            };
            // The submenu is destroyed with the menu.
            let _ = AppendMenuW(menu, flags, models.0 as usize, w!("Model"));
        }
        let hands_free_flags = if hands_free_on {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let _ = AppendMenuW(
            menu,
            hands_free_flags,
            MENU_HANDS_FREE,
            w!("Listen for \"Hey glide\" (on this PC)"),
        );
        let talk_key_flags = if talk_key_on {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let _ = AppendMenuW(
            menu,
            talk_key_flags,
            MENU_TALK_KEY,
            w!("Hold Ctrl+Space to talk"),
        );
        let replies_flags = if replies_on {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let _ = AppendMenuW(
            menu,
            replies_flags,
            MENU_REPLIES,
            w!("Say glide's replies aloud"),
        );
        // Changing it starts the brain again: never while it is starting,
        // or while a task or Live runs, which that would end.
        let enter_asks_locked = starting || popover::task_running();
        let enter_asks_flags = match (enter_asks_on, enter_asks_locked) {
            (true, false) => MF_STRING | MF_CHECKED,
            (false, false) => MF_STRING,
            (true, true) => MF_STRING | MF_CHECKED | MF_GRAYED,
            (false, true) => MF_STRING | MF_GRAYED,
        };
        let _ = AppendMenuW(
            menu,
            enter_asks_flags,
            MENU_ENTER_ASKS,
            w!("Ask before Enter in text boxes"),
        );
        let agents_flags = if agents_on {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let _ = AppendMenuW(
            menu,
            agents_flags,
            MENU_AGENTS,
            w!("Let Claude Code and other agents use glide"),
        );
        let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN_LOG, w!("Open the brain's log"));
        if agents::log_file().exists() {
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_AGENTS_LOG,
                w!("Open the agents' log"),
            );
        }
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
        chosen.0 as usize
    };
    match chosen {
        MENU_OPEN_POPOVER => show_popover(),
        MENU_GET_STARTED => show_get_started(),
        MENU_OPEN_LOG => open_file(run_brain::log_file()),
        MENU_AGENTS => toggle_agents(),
        MENU_HANDS_FREE => toggle_hands_free(),
        MENU_REPLIES => toggle_replies(),
        MENU_ENTER_ASKS => toggle_enter_asks(),
        MENU_TALK_KEY => toggle_talk_key(window),
        MENU_MODEL_DIALOG => super::model_dialog::show(with_tray(|tray| tray.model).flatten()),
        MENU_LIVE => {
            if let Some(status) = with_tray(|tray| tray.status.clone()) {
                popover::start_live(&status);
            }
        }
        MENU_OPEN_AGENTS_LOG => open_file(agents::log_file()),
        id if (MENU_FIRST_MODEL..MENU_FIRST_MODEL + MODELS.len()).contains(&id) => {
            switch_model(&MODELS[id - MENU_FIRST_MODEL]);
        }
        // SAFETY: our own window, on its own thread.
        MENU_QUIT => unsafe {
            let _ = DestroyWindow(window);
        },
        _ => {}
    }
}

/// A model's menu line; one without its key says which to set.
/// A provider in the Model menu, with the model it would run.
fn model_label(provider: &Model) -> String {
    let spec = spec_for_switch(provider);
    let model = spec
        .split_once(':')
        .map_or(provider.default_model, |(_, m)| m);
    if !provider.is_served() {
        return format!("{}: {model} (start Ollama first)", provider.name);
    }
    match provider.keys.first() {
        Some(key) if !provider.can_run(&has_key) => {
            format!(
                "{}: {model} (glide key set {key}, then restart glide)",
                provider.name
            )
        }
        _ => format!("{}: {model}", provider.name),
    }
}

/// The provider's model picked before, if the saved pick is this
/// provider's; else its default.
pub(super) fn spec_for_switch(provider: &Model) -> String {
    Settings::load(&settings_file())
        .model
        .filter(|saved| Model::find(saved) == Some(provider))
        .unwrap_or_else(|| provider.default_spec())
}

/// The key names this tray's brains get, for `glide doctor` to read.
fn keys_the_brain_gets() -> Vec<String> {
    crate::doctor::tracked_names()
        .into_iter()
        .filter(|name| has_key(name))
        .map(str::to_string)
        .collect()
}

/// A provider picked in the Model menu: its model, unless it runs already.
fn switch_model(model: &'static Model) {
    if with_tray(|tray| tray.model == Some(model)).unwrap_or(true) {
        return;
    }
    if let Err(why) = use_model(model, spec_for_switch(model)) {
        show_error(why);
    }
}

pub(super) const BRAIN_STARTING: &str = "glide's brain is still starting: try again in a moment.";

/// Save `spec` as the pick and restart the brain with it, and with any key
/// saved meanwhile. Not while a brain is starting: one at a time.
pub(super) fn use_model(model: &'static Model, spec: String) -> Result<(), &'static str> {
    if with_tray(|tray| tray.status == BrainStatus::Starting) == Some(true) {
        return Err(BRAIN_STARTING);
    }
    let saved = Settings::update(&settings_file(), |s| s.model = Some(spec.clone()));
    let models = BrainModels::new(Some(&spec), FreefallConfig::from_environment(), &has_key);
    restart_brain(models)?;
    with_tray(|tray| tray.model = Some(model));
    if let Err(e) = saved {
        show_error(&format!(
            "glide switched to {}, but could not save the choice: {e}",
            model.name
        ));
    }
    Ok(())
}

/// Stop the brain and start it again with `models`, once it is not starting.
fn restart_brain(models: BrainModels) -> Result<(), &'static str> {
    let Some((window, starting)) =
        with_tray(|tray| (tray.window, tray.status == BrainStatus::Starting))
    else {
        return Ok(());
    };
    if starting {
        return Err(BRAIN_STARTING);
    }
    // Stop the old brain before the new one opens the log; its app session
    // goes with it and reconnects to the new one.
    with_tray(|tray| {
        tray.agents = None;
        tray.brain = None;
    });
    // A key just saved reaches this brain: the record says so.
    if let Some(mut state) = TrayState::read() {
        state.keys = keys_the_brain_gets();
        state.write();
    }
    let brain_result = start_brain_in_background(window, models);
    with_tray(|tray| tray.brain_result = brain_result);
    set_status(BrainStatus::Starting);
    Ok(())
}

/// Open a file with the app Windows uses for its type (Notepad for a log).
fn open_file(path: PathBuf) {
    let file = HSTRING::from(path.as_os_str());
    // SAFETY: valid strings for the duration of the call.
    unsafe { ShellExecuteW(None, w!("open"), &file, None, None, SW_SHOWNORMAL) };
}

fn show_error(message: &str) {
    let text = HSTRING::from(message);
    // SAFETY: a modal message box with valid strings.
    unsafe { MessageBoxW(None, &text, w!("glide"), MB_ICONERROR) };
}

const DRIVE_QUESTION: &str = "Drive lets glide use your own mouse and keyboard, in any app, \
to do what you ask.\n\n\
While it works, keep your hands off them. Press Esc twice to stop it at any time. \
It can click and type anything you could, so check what you ask for.\n\n\
Allow Drive? You are asked once; it stays allowed until you remove drive=allowed from settings.txt.";

/// Whether the user allows Drive: asked once, the yes is kept.
pub fn drive_allowed(owner: HWND) -> bool {
    let file = settings_file();
    if Settings::load(&file).drive_allowed {
        return true;
    }
    // SAFETY: a modal box owned by the popover; the strings live through it.
    let answer = unsafe {
        MessageBoxW(
            Some(owner),
            &HSTRING::from(DRIVE_QUESTION),
            w!("glide: allow Drive?"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    if answer != IDYES {
        return false;
    }
    if let Err(e) = Settings::update(&file, |s| s.drive_allowed = true) {
        show_error(&format!(
            "Drive is allowed for now, but glide could not save that: {e}"
        ));
    }
    true
}
