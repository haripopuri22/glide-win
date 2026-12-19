//! Hold Ctrl+Space to talk. The keys are a system-wide hotkey of the tray
//! window, so other apps do not also get them; Windows reports only the
//! press, so a timer checks while they are held and ends the push to talk
//! when either key comes up.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_CONTROL,
    VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::voice::hold::{Hold, Released, SHORTEST_TALK};
use crate::voice::{Microphone, Recording};

pub const HOTKEY_ID: i32 = 1;
pub const RELEASE_TIMER: usize = 2;
const CHECK_EVERY: Duration = Duration::from_millis(30);
pub const KEYS: &str = "Ctrl+Space";

/// What a release produced.
pub enum Talked {
    /// A recording saved here, for the brain to hear. `cut` says it ran
    /// past the longest talk the brain takes, and only its start is there.
    Speech { wav: PathBuf, cut: bool },
    /// A tap, or a hold the microphone heard too little of: dropped.
    Tap,
}

#[derive(Default)]
struct TalkKey {
    hold: Hold,
    microphone: Option<Microphone>,
    recording: Arc<Mutex<Recording>>,
}

thread_local! {
    static TALK: RefCell<TalkKey> = RefCell::default();
}

/// Claim the keys for the tray window. Fails when another app holds them.
pub fn register(window: HWND) -> Result<(), String> {
    // SAFETY: a hotkey on our own window; WM_HOTKEY arrives on its thread.
    unsafe {
        RegisterHotKey(
            Some(window),
            HOTKEY_ID,
            MOD_CONTROL | MOD_NOREPEAT,
            u32::from(VK_SPACE.0),
        )
    }
    .map_err(|_| format!("{KEYS} is taken by another app, so hold-to-talk is off"))
}

pub fn unregister(window: HWND) {
    // SAFETY: our own window's hotkey.
    let _ = unsafe { UnregisterHotKey(Some(window), HOTKEY_ID) };
}

/// Whether a push to talk is under way.
pub fn is_held() -> bool {
    TALK.with_borrow(|talk| talk.hold.is_held())
}

/// Whether a push to talk is under way, or ended less than `lately` ago.
pub fn held_within(lately: Duration) -> bool {
    TALK.with_borrow(|talk| talk.hold.was_held_within(lately, Instant::now()))
}

/// The keys went down: start recording, and watch for their release.
/// Call `finish` first if one is under way.
pub fn pressed(window: HWND) -> Result<(), String> {
    if !TALK.with_borrow_mut(|talk| talk.hold.press(Instant::now())) {
        return Ok(());
    }
    let recording = Arc::new(Mutex::new(Recording::new()));
    let sink = Arc::clone(&recording);
    let started = Microphone::start(move |pcm| {
        if let Ok(mut recording) = sink.lock() {
            recording.push(pcm);
        }
    });
    let microphone = match started {
        Ok(microphone) => microphone,
        Err(e) => {
            TALK.with_borrow_mut(|talk| talk.hold.release(Instant::now()));
            return Err(e);
        }
    };
    // SAFETY: a timer on our own window.
    let timer = unsafe {
        SetTimer(
            Some(window),
            RELEASE_TIMER,
            CHECK_EVERY.as_millis() as u32,
            None,
        )
    };
    if timer == 0 {
        // Without the timer the release is never seen: do not record blind.
        let _ = microphone.stop();
        TALK.with_borrow_mut(|talk| talk.hold.release(Instant::now()));
        return Err("Windows could not watch the talk keys; try again".into());
    }
    TALK.with_borrow_mut(|talk| {
        talk.microphone = Some(microphone);
        talk.recording = recording;
    });
    Ok(())
}

/// On the timer: None while the keys are held; what was said once released.
pub fn check_release(window: HWND) -> Option<Result<Talked, String>> {
    if keys_down() {
        return None;
    }
    finish(window)
}

/// End the push to talk now. None when none was under way.
pub fn finish(window: HWND) -> Option<Result<Talked, String>> {
    // SAFETY: our own window's timer.
    let _ = unsafe { KillTimer(Some(window), RELEASE_TIMER) };
    let (released, microphone, recording) = TALK.with_borrow_mut(|talk| {
        (
            talk.hold.release(Instant::now()),
            talk.microphone.take(),
            std::mem::take(&mut talk.recording),
        )
    });
    let released = released?;
    if let Some(Err(e)) = microphone.map(Microphone::stop) {
        return Some(Err(e));
    }
    let recording = match recording.lock() {
        Ok(recording) => recording,
        Err(_) => return Some(Err("the recording failed".into())),
    };
    // The keys may be held longer than the microphone listened (it takes a
    // moment to start): what counts is what it heard.
    if released == Released::TooShort || recording.duration() < SHORTEST_TALK {
        return Some(Ok(Talked::Tap));
    }
    Some(save(&recording).map(|wav| Talked::Speech {
        wav,
        cut: recording.ran_too_long(),
    }))
}

/// Whether a talk key or a modifier is down now, held for glide or not:
/// Ctrl, Alt, Shift or Win down would turn what a task types into
/// shortcuts.
pub fn any_key_down() -> bool {
    [VK_SPACE, VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .into_iter()
        // SAFETY: reads the keyboard state; no pointers.
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
}

fn keys_down() -> bool {
    // SAFETY: reads the keyboard state; the high bit means down now.
    unsafe {
        GetAsyncKeyState(i32::from(VK_SPACE.0)) < 0 && GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0
    }
}

/// `%LOCALAPPDATA%\glide\voice\talk-<time>.wav`: a file of its own for
/// each push to talk, deleted once heard.
/// Saves a recording under a name of its own: push to talk and hands-free
/// save from two threads, maybe in the same millisecond.
pub(super) fn save(recording: &Recording) -> Result<PathBuf, String> {
    static SAVED: AtomicU32 = AtomicU32::new(0);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis())
        .unwrap_or_default();
    let count = SAVED.fetch_add(1, Ordering::Relaxed);
    let path = crate::data_folder()
        .join("voice")
        .join(format!("talk-{stamp}-{count}.wav"));
    let cannot = |e: std::io::Error| format!("cannot save the recording: {e}");
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(cannot)?;
    }
    std::fs::write(&path, recording.to_wav()).map_err(cannot)?;
    Ok(path)
}
