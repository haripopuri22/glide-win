//! The popover: type a task, run it, read what glide would do. It opens
//! from the tray icon and hides (never closes) on Esc or the close button.
//!
//! Like the tray, its state is only borrowed to read or change it, never
//! while a Windows call runs.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{DEFAULT_GUI_FONT, GetStockObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{EM_SCROLLCARET, EM_SETSEL};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBN_SELCHANGE,
    CBS_DROPDOWNLIST, CreateWindowExW, DefWindowProcW, ES_AUTOHSCROLL, ES_AUTOVSCROLL,
    ES_MULTILINE, ES_READONLY, GetWindowTextLengthW, GetWindowTextW, HMENU, IDCANCEL, IDOK,
    IsDialogMessageW, KillTimer, MSG, PostMessageW, RegisterClassW, SPI_GETWORKAREA, SW_HIDE,
    SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SendMessageW, SetForegroundWindow, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow,
    SystemParametersInfoW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_SETFONT,
    WM_TIMER, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::recent::{RecentTasks, Watching};
use super::status::BrainStatus;
use super::task::{OutputLog, TaskMode, TaskRequest};
use super::task_log::TaskLog;
use super::task_process::{TaskEvent, TaskProcess};
use super::waiting::{Queued, Waiting};
use crate::settings::{Settings, settings_file};

/// A task process has printed or ended.
const WM_TASK: u32 = WM_APP + 10;
const ID_TASK: i32 = 101;
const ID_RUN: i32 = 102;
const ID_STOP: i32 = 103;
const ID_OUTPUT: i32 = 104;
const ID_MODE: i32 = 105;
const ID_APP: i32 = 106;
const WIDTH: i32 = 460;
const HEIGHT: i32 = 350;
const MARGIN: i32 = 12;
const OUTPUT_LINES: usize = 500;
/// The popover's timer that starts the next waiting request.
const NEXT_TIMER: usize = 1;
/// How soon it does, and how often it looks again while keys are down.
const NEXT_AFTER_MS: u32 = 300;
const ANSWER_DRIVE_FIRST: &str = "(not kept: answer the Drive question first, then say it again)";
const LINE_FULL: &str = "(3 requests are already waiting: say this one once they have run)";
const WAITING: &str = "Spoken requests are waiting their turn: press Stop to clear them.";
/// How long the next request waits for the talk keys to come up.
const LONGEST_KEY_WAIT: Duration = Duration::from_secs(30);
const BUSY: &str = "A task is still running: stop it first.";

struct Popover {
    window: HWND,
    task_box: HWND,
    run_button: HWND,
    stop_button: HWND,
    mode_box: HWND,
    app_box: HWND,
    note: HWND,
    output_box: HWND,
    brain: BrainStatus,
    task: Option<TaskProcess>,
    events: Receiver<TaskEvent>,
    events_sender: Sender<TaskEvent>,
    output: OutputLog,
    /// A push to talk being heard; deleted when its task ends.
    speech: Option<PathBuf>,
    /// The Drive consent box is open: no other task may start meanwhile.
    asking: bool,
    /// The running task's request and outcome, read from its output.
    watching: Option<Watching>,
    /// Earlier tasks, for the next one's follow-ups.
    recent: RecentTasks,
    /// Spoken requests said while a task ran, to run after it.
    waiting: Waiting<Said>,
    /// The running task clicks and types (Drive, Background).
    driving: bool,
    /// The running task is a Live conversation, which hears the user itself.
    live: bool,
    /// Since when the next request has waited for the talk keys.
    keys_down_since: Option<Instant>,
    /// Stop was pressed for the running task, even if it ended anyway.
    stop_pressed: bool,
    /// The user quieted glide (Esc, a push to talk): the running task's
    /// replies are shown, not said.
    quiet: bool,
    /// The running task's entry in the tasks log.
    log: Option<TaskLog>,
}

impl Popover {
    /// A task runs, the Drive question is open, or requests wait their
    /// turn: nothing else may start (no other task, no agents' session).
    fn busy(&self) -> bool {
        self.task.is_some() || self.asking || !self.waiting.is_empty()
    }
}

thread_local! {
    static POPOVER: RefCell<Option<Popover>> = const { RefCell::new(None) };
}

fn with_popover<R>(change: impl FnOnce(&mut Popover) -> R) -> Option<R> {
    POPOVER.with_borrow_mut(|popover| popover.as_mut().map(change))
}

/// Show the popover by the tray, creating it the first time, ready to type.
pub fn show(brain: &BrainStatus) {
    let Some((window, task_box)) = open(brain) else {
        return;
    };
    // SAFETY: our own windows, on their own thread.
    unsafe {
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
        let _ = SetFocus(Some(task_box));
    }
}

/// Show the popover without taking the focus from the app in use: the
/// user is talking about it.
fn show_quietly(brain: &BrainStatus) -> bool {
    let Some((window, _)) = open(brain) else {
        return false;
    };
    // SAFETY: our own window.
    let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
    true
}

/// The popover, created the first time, placed by the tray.
fn open(brain: &BrainStatus) -> Option<(HWND, HWND)> {
    if with_popover(|p| p.brain = brain.clone()).is_none() {
        let popover = create(brain.clone()).ok()?;
        POPOVER.with_borrow_mut(|slot| *slot = Some(popover));
    }
    let (window, task_box) = with_popover(|p| (p.window, p.task_box))?;
    place_by_the_tray(window);
    Some((window, task_box))
}

/// glide is listening (the talk keys are held, or "Hey glide" was heard):
/// say so with `line`, without taking the focus. While a task runs, what
/// is said waits its turn, and the task's output stays. False when the
/// popover cannot be shown.
pub fn show_listening(brain: &BrainStatus, line: &str) -> bool {
    if !show_quietly(brain) {
        return false;
    }
    if live_running() {
        show_output(LIVE_HEARS);
        return false;
    }
    // A request said now would be thrown away if the answer is No.
    if with_popover(|p| p.asking && p.task.is_none() && p.waiting.is_empty()).unwrap_or(false) {
        show_output(ANSWER_DRIVE_FIRST);
        return false;
    }
    // Nothing more can wait: do not record what would be thrown away.
    if with_popover(|p| p.waiting.is_full()).unwrap_or(false) {
        show_output(LINE_FULL);
        return false;
    }
    match with_popover(|p| p.busy()) {
        None => false,
        // What is said now waits its turn: the output in view stays.
        Some(true) => {
            show_output(&format!("{line} (it runs when this task is done)"));
            true
        }
        Some(false) => {
            with_popover(|p| p.output.clear());
            show_output(line);
            true
        }
    }
}

/// Start a Live conversation (preview) with the mode and app chosen in the
/// popover; it runs as a task until Stop or Esc twice.
pub fn start_live(brain: &BrainStatus) {
    // Not in front: Live is about the app in use, as a spoken task is.
    show_quietly(brain);
    if start_request(Earlier::Clear, TaskRequest::live) {
        // The Live model speaks for itself: glide's own voice would say
        // its replies a second time.
        with_popover(|p| {
            p.quiet = true;
            p.live = true;
        });
    }
}

/// Live hears the user itself: a request recorded meanwhile would run as
/// another task once the conversation ends.
const LIVE_HEARS: &str =
    "(Live is listening already: just talk. Esc twice or Stop ends the conversation.)";

fn live_running() -> bool {
    with_popover(|p| p.task.is_some() && p.live).unwrap_or(false)
}

/// Whether a typed or spoken task is running now.
pub fn task_running() -> bool {
    with_popover(|p| p.busy()).unwrap_or(false)
}

/// A push to talk ended in nothing to send (a tap, a failed microphone).
pub fn show_talk_ended(line: &str) {
    show_output(line);
}

/// Run a push to talk with the mode and app chosen in the popover. The
/// recording is deleted once its task ends, or now if it cannot start.
/// While a task runs, a spoken request waits its turn instead.
pub fn run_spoken(brain: &BrainStatus, wav: &Path, note: Option<&'static str>) {
    show_quietly(brain);
    if live_running() {
        let _ = std::fs::remove_file(wav);
        show_output(LIVE_HEARS);
        return;
    }
    // Behind a running task, or requests already waiting: in turn.
    if with_popover(|p| p.task.is_some() || !p.waiting.is_empty()).unwrap_or(false) {
        wait_for_turn(Said {
            wav: wav.to_path_buf(),
            note,
        });
        return;
    }
    // The Drive box may be answered No, and then no task ends to run it.
    if with_popover(|p| p.asking).unwrap_or(false) {
        let _ = std::fs::remove_file(wav);
        show_output(ANSWER_DRIVE_FIRST);
        return;
    }
    start_spoken(wav, note, Earlier::Clear);
}

/// Start a task for a recording, deleted if none starts; false then.
fn start_spoken(wav: &Path, note: Option<&str>, earlier: Earlier) -> bool {
    let started = start_request(earlier, |url, mode, app| {
        TaskRequest::spoken(url, wav, mode, app)
    });
    if started {
        with_popover(|p| p.speech = Some(wav.to_path_buf()));
        if let Some(note) = note {
            show_output(note);
        }
    } else {
        let _ = std::fs::remove_file(wav);
    }
    started
}

/// A recording waiting its turn, and the note to show when it runs.
struct Said {
    wav: PathBuf,
    note: Option<&'static str>,
}

/// Whether the running task clicks and types: keys held meanwhile would
/// change what it types.
pub fn drive_task_running() -> bool {
    with_popover(|p| p.task.is_some() && p.driving).unwrap_or(false)
}

fn wait_for_turn(said: Said) {
    match with_popover(|p| p.waiting.add(said)) {
        Some(Queued::Waiting(0)) => show_output("(heard: it runs when this task is done)"),
        Some(Queued::Waiting(before)) => show_output(&format!(
            "(heard: it runs when this task is done, after {before} more)"
        )),
        Some(Queued::Full(said)) => {
            let _ = std::fs::remove_file(said.wav);
            show_output(LINE_FULL);
        }
        None => {}
    }
}

/// The task ended: after a success the next waiting request runs; after
/// a failure or a stop, those waiting likely depended on it, so they go.
fn run_waiting(succeeded: bool) {
    if !succeeded {
        drop_waiting("this task did not finish");
        return;
    }
    start_next_soon();
}

/// The next waiting request starts from a timer of the popover's, not in
/// the middle of handling the task that ended.
fn start_next_soon() {
    if let Some(window) = with_popover(|p| (!p.waiting.is_empty()).then_some(p.window)).flatten() {
        // SAFETY: our own window; the timer is killed when it fires.
        let _ = unsafe { SetTimer(Some(window), NEXT_TIMER, NEXT_AFTER_MS, None) };
    }
}

fn start_next_waiting(window: HWND) {
    // SAFETY: our own window's timer.
    let _ = unsafe { KillTimer(Some(window), NEXT_TIMER) };
    let Some((free, mode)) =
        with_popover(|p| (p.task.is_none() && !p.asking, selected_mode(p.mode_box)))
    else {
        return;
    };
    if !free {
        // Whatever runs now starts the next one when it ends.
        return;
    }
    // Ctrl down while a task types would turn its keys into shortcuts:
    // wait for the keys to come up (a push to talk joins the line).
    let types = matches!(mode, TaskMode::Drive | TaskMode::Background);
    if types && (super::talk_key::is_held() || super::talk_key::any_key_down()) {
        // A push to talk (up to 2 minutes) is not a key stuck down.
        let recording = super::talk_key::is_held();
        let since = with_popover(|p| {
            if recording {
                p.keys_down_since = None;
            }
            *p.keys_down_since.get_or_insert_with(Instant::now)
        });
        if since.is_some_and(|since| since.elapsed() > LONGEST_KEY_WAIT) {
            drop_waiting("Ctrl or Space stayed down");
        } else {
            start_next_soon();
        }
        return;
    }
    with_popover(|p| p.keys_down_since = None);
    let Some(Some((said, brain))) =
        with_popover(|p| p.waiting.take_next().map(|said| (said, p.brain.clone())))
    else {
        return;
    };
    // In view: a Drive question it may ask is not missed.
    show_quietly(&brain);
    show_output("(running the next request you said)");
    if !start_spoken(&said.wav, said.note, Earlier::Keep) {
        drop_waiting("that request did not start");
    }
}

/// Every waiting request goes, its recording deleted, saying `why`.
fn drop_waiting(why: &str) {
    let dropped = take_waiting();
    // The agents, and the Run button, waited for the line to end.
    if !task_running() {
        set_running(false);
        super::shell::resume_agents();
    }
    if !dropped.is_empty() {
        show_output(&format!(
            "({why}, so the {} request(s) said after it were dropped: say them again)",
            dropped.len()
        ));
    }
}

/// Every waiting request taken out, its recording deleted.
fn take_waiting() -> Vec<Said> {
    with_popover(|p| p.keys_down_since = None);
    let dropped = with_popover(|p| p.waiting.drop_all()).unwrap_or_default();
    for said in &dropped {
        let _ = std::fs::remove_file(&said.wav);
    }
    dropped
}

/// The brain's state changed; the next task uses it.
pub fn set_brain(brain: &BrainStatus) {
    with_popover(|p| p.brain = brain.clone());
}

/// Let the popover handle Tab, Enter (Run) and Esc (hide) like a dialog.
/// True when the message was the popover's.
pub fn handles_dialog_key(message: &MSG) -> bool {
    let Some(window) = with_popover(|p| p.window) else {
        return false;
    };
    // SAFETY: a message from this thread's queue and our own window.
    unsafe { IsDialogMessageW(window, message) }.as_bool()
}

/// Stop any running task and forget the popover.
pub fn close() {
    // Recordings waiting their turn are deleted, not left behind.
    take_waiting();
    // Dropping a running task stops it; its recording goes too.
    if let Some(Some(speech)) = POPOVER
        .with_borrow_mut(Option::take)
        .map(|p| p.speech.clone())
    {
        let _ = std::fs::remove_file(speech);
    }
}

fn create(brain: BrainStatus) -> windows::core::Result<Popover> {
    let class = w!("glide.popover");
    // SAFETY: plain Win32 calls with valid strings; the window procedure has
    // the signature Windows expects. Registering twice fails harmlessly.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_info = WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&class_info);
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class,
            w!("glide"),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            0,
            0,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let inner = WIDTH - 2 * MARGIN - 16;
        let button = 76;
        let task_box = child(
            window,
            w!("EDIT"),
            PCWSTR::null(),
            WS_BORDER | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            (MARGIN, MARGIN, inner - 2 * (button + 6), 24),
            ID_TASK,
        )?;
        let run_button = child(
            window,
            w!("BUTTON"),
            w!("Run"),
            WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
            (MARGIN + inner - 2 * button - 6, MARGIN, button, 24),
            ID_RUN,
        )?;
        let stop_button = child(
            window,
            w!("BUTTON"),
            w!("Stop"),
            WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            (MARGIN + inner - button, MARGIN, button, 24),
            ID_STOP,
        )?;
        let mode_width = 110;
        let mode_box = child(
            window,
            w!("COMBOBOX"),
            PCWSTR::null(),
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            // A combo box's height includes its open list.
            (MARGIN, MARGIN + 32, mode_width, 120),
            ID_MODE,
        )?;
        for mode in TaskMode::ALL {
            let name = HSTRING::from(mode.name());
            SendMessageW(
                mode_box,
                CB_ADDSTRING,
                None,
                Some(LPARAM(name.as_ptr() as isize)),
            );
        }
        let mode = saved_mode();
        let place = TaskMode::ALL.iter().position(|m| *m == mode).unwrap_or(0);
        SendMessageW(mode_box, CB_SETCURSEL, Some(WPARAM(place)), None);
        let label_x = MARGIN + mode_width + 10;
        let label_width = 112;
        child(
            window,
            w!("STATIC"),
            w!("App (e.g. notepad):"),
            WINDOW_STYLE(0),
            (label_x, MARGIN + 36, label_width, 18),
            0,
        )?;
        let app_x = label_x + label_width;
        let app_box = child(
            window,
            w!("EDIT"),
            PCWSTR::null(),
            WS_BORDER | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            (app_x, MARGIN + 32, MARGIN + inner - app_x, 24),
            ID_APP,
        )?;
        // The app goes with the mode: Background needs one, and Drive
        // named one stays inside it.
        if let Some(app) = Settings::load(&settings_file()).app {
            let _ = SetWindowTextW(app_box, &HSTRING::from(app));
        }
        let note_text = HSTRING::from(mode.note());
        let note = child(
            window,
            w!("STATIC"),
            PCWSTR(note_text.as_ptr()),
            WINDOW_STYLE(0),
            (MARGIN, MARGIN + 64, inner, 18),
            0,
        )?;
        let output_style = WS_BORDER
            | WS_VSCROLL
            | WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32);
        let output_box = child(
            window,
            w!("EDIT"),
            PCWSTR::null(),
            output_style,
            (MARGIN, MARGIN + 88, inner, HEIGHT - 88 - 3 * MARGIN - 40),
            ID_OUTPUT,
        )?;
        let _ = EnableWindow(stop_button, false);
        let (events_sender, events) = channel();
        Ok(Popover {
            window,
            task_box,
            run_button,
            stop_button,
            mode_box,
            app_box,
            note,
            output_box,
            brain,
            task: None,
            events,
            events_sender,
            output: OutputLog::new(OUTPUT_LINES),
            speech: None,
            asking: false,
            watching: None,
            recent: RecentTasks::default(),
            waiting: Waiting::default(),
            driving: false,
            live: false,
            keys_down_since: None,
            stop_pressed: false,
            quiet: false,
            log: None,
        })
    }
}

/// A control in the popover, in the standard dialog font.
///
/// # Safety
/// `parent` must be a live window on this thread.
unsafe fn child(
    parent: HWND,
    class: PCWSTR,
    text: PCWSTR,
    style: WINDOW_STYLE,
    (x, y, width, height): (i32, i32, i32, i32),
    id: i32,
) -> windows::core::Result<HWND> {
    // SAFETY: the caller's contract; the id is passed as the child's menu handle, as Win32 expects.
    unsafe {
        let control = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            text,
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

/// Bottom right of the work area, above the taskbar where the tray is.
fn place_by_the_tray(window: HWND) {
    let mut work_area = RECT::default();
    // SAFETY: SPI_GETWORKAREA fills a RECT.
    let found = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut work_area).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if found.is_err() {
        return;
    }
    let x = work_area.right - WIDTH - MARGIN;
    let y = work_area.bottom - HEIGHT - MARGIN;
    // SAFETY: our own window.
    let _ = unsafe { SetWindowPos(window, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER) };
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
                ID_MODE if notification == CBN_SELCHANGE => mode_picked(),
                ID_RUN => run_task(),
                ID_STOP => stop_task(),
                // Enter in the task box arrives as IDOK.
                id if id == IDOK.0 => run_task(),
                // Esc hides the popover and quiets glide.
                id if id == IDCANCEL.0 => {
                    quiet();
                    hide(window);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TASK => {
            take_task_events();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == NEXT_TIMER => {
            start_next_waiting(window);
            LRESULT(0)
        }
        WM_CLOSE => {
            hide(window);
            LRESULT(0)
        }
        // SAFETY: every other message gets Windows' default handling.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn hide(window: HWND) {
    // SAFETY: our own window.
    let _ = unsafe { ShowWindow(window, SW_HIDE) };
}

fn run_task() {
    let Some(task_box) = with_popover(|p| p.task_box) else {
        return;
    };
    let text = window_text(task_box);
    start_request(Earlier::Clear, |url, mode, app| {
        TaskRequest::new(url, &text, mode, app)
    });
}

/// Start the task `request` builds from the brain's address and the chosen
/// mode and app. One task at a time. True when it started.
/// What a new task does with the output shown before it.
#[derive(Clone, Copy, PartialEq)]
enum Earlier {
    Clear,
    /// It is the next request in line, run after the one shown, which
    /// stays in view.
    Keep,
}

fn start_request(
    earlier: Earlier,
    request: impl FnOnce(&str, TaskMode, &str) -> Result<TaskRequest, &'static str>,
) -> bool {
    let Some((window, mode_box, app_box, brain, sender, busy)) = with_popover(|p| {
        (
            p.window,
            p.mode_box,
            p.app_box,
            p.brain.clone(),
            p.events_sender.clone(),
            // A request from the line may start with others behind it.
            match earlier {
                Earlier::Clear => p.busy(),
                Earlier::Keep => p.task.is_some() || p.asking,
            },
        )
    }) else {
        return false;
    };
    if busy {
        let waiting = with_popover(|p| p.task.is_none() && !p.waiting.is_empty());
        show_output(if waiting == Some(true) { WAITING } else { BUSY });
        return false;
    }
    let (mode, app) = (selected_mode(mode_box), window_text(app_box));
    if mode == TaskMode::Drive {
        // The box runs its own message loop: the hotkey must not start a
        // second task (or a second box) while it is open.
        with_popover(|p| p.asking = true);
        let allowed = super::shell::drive_allowed(window);
        with_popover(|p| p.asking = false);
        if !allowed {
            // Not kept for the next run, or the next spoken task, either.
            back_to_dry_run();
            show_output(DRIVE_DECLINED);
            // The agents may have been kept out while the box was open.
            if !task_running() {
                super::shell::resume_agents();
            }
            return false;
        }
    }
    let request = match &brain {
        BrainStatus::Ready { url } => request(url, mode, &app).map_err(str::to_string),
        other => Err(other.menu_line()),
    };
    if earlier == Earlier::Clear {
        with_popover(|p| p.output.clear());
        // A new request quiets the last one's replies; one from the line
        // lets the answer before it finish.
        crate::voice::speaker::hush();
    }
    // The brain serves other agents only while one session is connected:
    // theirs waits until this task ends.
    if request.is_ok() {
        super::shell::pause_agents();
    }
    let started = request.and_then(|request| {
        let memory = with_popover(|p| p.recent.as_memory(Instant::now())).unwrap_or_default();
        // Before the task starts, so the brain's first lines for it count.
        let log = TaskLog::start(
            &TaskLog::file(),
            &format!("{} {}", local_time(), request.echo()),
            &crate::run_brain::log_file(),
        );
        let task = match start_task(window, &request, &memory, sender) {
            Ok(task) => task,
            Err(why) => {
                log.finish(&format!("(did not start: {why})"), false);
                return Err(why);
            }
        };
        with_popover(|p| {
            p.watching = Some(request.watching());
            p.log = Some(log);
        });
        Ok((task, request.echo()))
    });
    match started {
        Ok((task, echo)) => {
            keep_task_choice(mode, &app);
            with_popover(|p| {
                p.task = Some(task);
                p.driving = matches!(mode, TaskMode::Drive | TaskMode::Background);
                // Quieting was for the task before.
                p.quiet = false;
            });
            show_output(&echo);
            set_running(true);
            super::shell::end_follow_up();
            // Full-screen Drive types into the window in front: never this one.
            if mode == TaskMode::Drive && app.trim().is_empty() {
                hide(window);
            }
            true
        }
        Err(message) => {
            show_output(&message);
            super::shell::resume_agents();
            false
        }
    }
}

const DRIVE_DECLINED: &str =
    "Drive is off: you said no, so Dry run is picked. Pick Drive again to be asked again.";

fn selected_mode(mode_box: HWND) -> TaskMode {
    // SAFETY: our own combo box.
    let selected = unsafe { SendMessageW(mode_box, CB_GETCURSEL, None, None) }.0;
    usize::try_from(selected)
        .ok()
        .and_then(|place| TaskMode::ALL.get(place).copied())
        .unwrap_or(TaskMode::DryRun)
}

/// The mode picked last time, kept between runs: Dry run until one is.
fn saved_mode() -> TaskMode {
    Settings::load(&settings_file())
        .mode
        .and_then(|flag| TaskMode::from_flag(&flag))
        .unwrap_or(TaskMode::DryRun)
}

/// A mode was picked: say what it does. It is kept once a task runs in
/// it, so Drive is never kept before it is allowed.
fn mode_picked() {
    if let Some(mode_box) = with_popover(|p| p.mode_box) {
        show_mode_note(selected_mode(mode_box));
    }
}

fn show_mode_note(mode: TaskMode) {
    let Some(note) = with_popover(|p| p.note) else {
        return;
    };
    let text = HSTRING::from(mode.note());
    // SAFETY: our own static control.
    let _ = unsafe { SetWindowTextW(note, &text) };
}

/// Drive was declined: pick Dry run, and keep it, so the next spoken task
/// does not ask again.
fn back_to_dry_run() {
    let Some(mode_box) = with_popover(|p| p.mode_box) else {
        return;
    };
    // SAFETY: our own combo box; Dry run is the first item.
    unsafe { SendMessageW(mode_box, CB_SETCURSEL, Some(WPARAM(0)), None) };
    show_mode_note(TaskMode::DryRun);
    keep(|s| s.mode = Some(TaskMode::DryRun.flag().to_string()));
}

/// A task started: keep its mode and app for the next run, so a spoken
/// task ("Hey glide, ...") runs the same way with no click first.
fn keep_task_choice(mode: TaskMode, app: &str) {
    let app = app.trim();
    keep(|s| {
        s.mode = Some(mode.flag().to_string());
        s.app = (!app.is_empty()).then(|| app.to_string());
    });
}

fn keep(change: impl FnOnce(&mut Settings)) {
    if let Err(e) = Settings::update(&settings_file(), change) {
        show_output(&format!("glide could not keep this for next time: {e}"));
    }
}

/// Start the task's `glide` process, with `memory` (the recent tasks) for
/// it to give the brain.
fn start_task(
    window: HWND,
    request: &TaskRequest,
    memory: &str,
    sender: Sender<TaskEvent>,
) -> Result<TaskProcess, String> {
    let sender = Mutex::new(sender);
    let window_id = window.0 as isize;
    // On its standard input, not in its environment: every app the task
    // opens would inherit that.
    let mut environment = super::owner_environment();
    let input = (!memory.is_empty()).then_some(memory);
    if input.is_some() {
        environment.push((crate::session::MEMORY_ON_STDIN, "1"));
    }
    TaskProcess::start(
        &super::glide_exe(),
        &request.arguments(),
        &environment,
        input,
        move |event| {
            if let Ok(sender) = sender.lock() {
                let _ = sender.send(event);
            }
            // SAFETY: posting to a window owned by another thread is allowed.
            let _ = unsafe {
                PostMessageW(
                    Some(HWND(window_id as *mut _)),
                    WM_TASK,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        },
    )
    .map_err(|e| format!("cannot start glide.exe: {e}"))
}

/// Quiet glide: what it is saying, and the running task's next replies.
pub fn quiet() {
    crate::voice::speaker::hush();
    with_popover(|p| p.quiet = true);
}

/// Stop the running task; with none running, clear the waiting line.
fn stop_task() {
    crate::voice::speaker::hush();
    let running = with_popover(|p| {
        p.stop_pressed = p.task.is_some();
        p.task.as_ref().map(TaskProcess::stop).is_some()
    });
    if running == Some(false) {
        drop_waiting("you pressed Stop");
    }
}

fn take_task_events() {
    let events: Vec<TaskEvent> =
        with_popover(|p| p.events.try_iter().collect()).unwrap_or_default();
    for event in events {
        match event {
            TaskEvent::Line(line) => {
                with_popover(|p| {
                    if let Some(watching) = p.watching.as_mut() {
                        watching.line(&line);
                    }
                    if let Some(log) = p.log.as_mut() {
                        log.line(&line);
                    }
                });
                // Once the user stopped it, its last lines are not said.
                let (stopped, rehearsed) = with_popover(|p| {
                    let rehearsed = p.watching.as_ref().is_some_and(Watching::is_rehearsed);
                    // Quieted, or the talk keys held: a recording would catch it.
                    let silent = p.stop_pressed || p.quiet || super::talk_key::is_held();
                    (silent, rehearsed)
                })
                .unwrap_or((true, false));
                if let (Some(reply), false) = (super::task::reply_in(&line), stopped) {
                    // Nothing a dry run says it did really happened.
                    if rehearsed {
                        crate::voice::speaker::say(&format!("Dry run. {reply}"));
                    } else {
                        crate::voice::speaker::say(reply);
                    }
                }
                show_output(&line);
            }
            TaskEvent::Finished(code) => {
                remember_task(code == Some(0));
                let (speech, was_live) = with_popover(|p| {
                    p.task = None;
                    (p.speech.take(), std::mem::take(&mut p.live))
                })
                .unwrap_or((None, false));
                let spoken = speech.is_some();
                if let Some(speech) = speech {
                    let _ = std::fs::remove_file(speech);
                }
                show_output(&finished_line(code));
                log_end(code);
                // Stop pressed as it ended on its own still stops the line.
                let stop_pressed = with_popover(|p| std::mem::take(&mut p.stop_pressed));
                run_waiting(code == Some(0) && stop_pressed != Some(true));
                // Requests waiting keep Stop on, to clear them.
                set_running(task_running());
                if !task_running() {
                    super::shell::resume_agents();
                    // Said, done, not stopped: the user may go on by voice.
                    if spoken && !was_live && code == Some(0) && stop_pressed != Some(true) {
                        super::shell::listen_for_follow_up();
                    }
                }
            }
        }
    }
}

/// The task that ended joins the recent ones, for the next task to see.
fn remember_task(succeeded: bool) {
    with_popover(|p| {
        let finished = p.watching.take()?.finished(succeeded)?;
        p.recent.remember(finished, Instant::now());
        Some(())
    });
}

/// The task's entry in the tasks log ends; for a task that failed, the
/// popover says where to read why.
fn log_end(code: Option<i32>) {
    let failed = code != Some(0);
    if let Some(Some(log)) = with_popover(|p| p.log.take()) {
        log.finish(&finished_line(code), failed);
        if failed {
            show_output(&format!("(why, in full: {})", TaskLog::file().display()));
        }
    }
}

/// Now, as "2026-12-19 14:03:22".
fn local_time() -> String {
    // SAFETY: GetLocalTime only fills in the returned struct.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn finished_line(code: Option<i32>) -> String {
    match code {
        Some(0) => "(done)".into(),
        Some(code) => format!("(stopped, exit code {code})"),
        None => "(stopped)".into(),
    }
}

fn show_output(line: &str) {
    let Some((output_box, text)) = with_popover(|p| {
        p.output.push(line);
        (p.output_box, p.output.text())
    }) else {
        return;
    };
    let text = HSTRING::from(text);
    // SAFETY: our own edit control; select the end and scroll to it.
    unsafe {
        let _ = SetWindowTextW(output_box, &text);
        let end = GetWindowTextLengthW(output_box).max(0) as usize;
        SendMessageW(
            output_box,
            EM_SETSEL,
            Some(WPARAM(end)),
            Some(LPARAM(end as isize)),
        );
        SendMessageW(output_box, EM_SCROLLCARET, None, None);
    }
}

/// While a task runs, its mode and app are fixed: the note must keep
/// describing what the running task may do.
fn set_running(running: bool) {
    let Some(controls) = with_popover(|p| [p.run_button, p.stop_button, p.mode_box, p.app_box])
    else {
        return;
    };
    let [run_button, stop_button, mode_box, app_box] = controls;
    // SAFETY: our own controls.
    unsafe {
        let _ = EnableWindow(run_button, !running);
        let _ = EnableWindow(stop_button, running);
        let _ = EnableWindow(mode_box, !running);
        let _ = EnableWindow(app_box, !running);
    }
}

fn window_text(control: HWND) -> String {
    // SAFETY: the buffer holds the length Windows reported plus the NUL.
    unsafe {
        let length = GetWindowTextLengthW(control).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(control, &mut buffer).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_a_task_ended_reads_plainly() {
        assert_eq!(finished_line(Some(0)), "(done)");
        assert_eq!(finished_line(Some(1)), "(stopped, exit code 1)");
        assert_eq!(finished_line(None), "(stopped)");
    }
}
