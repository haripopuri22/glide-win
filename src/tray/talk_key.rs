//! Hold Ctrl+Space to talk. The keys are a system-wide hotkey of the tray
//! window, so other apps do not also get them; Windows reports only the
//! press, so a timer checks while they are held and ends the push to talk
//! when either key comes up.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_CONTROL,
    VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::voice::hold::{Hold, Released};
use crate::voice::{Microphone, Recording};

pub const HOTKEY_ID: i32 = 1;
pub const RELEASE_TIMER: usize = 2;
const CHECK_EVERY: Duration = Duration::from_millis(30);
pub const KEYS: &str = "Ctrl+Space";

/// What a release produced.
pub enum Talked {
    /// A recording saved here, for the brain to hear.
    Speech(PathBuf),
    /// A tap, dropped.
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

/// The keys went down: start recording, and watch for their release.
pub fn pressed(window: HWND) -> Result<(), String> {
    let starts = TALK.with_borrow_mut(|talk| talk.hold.press(Instant::now()));
    if !starts {
        return Ok(());
    }
    let recording = Arc::new(Mutex::new(Recording::new()));
    let sink = Arc::clone(&recording);
    let microphone = Microphone::start(move |pcm| {
        if let Ok(mut recording) = sink.lock() {
            recording.push(pcm);
        }
    });
    match microphone {
        Ok(microphone) => {
            TALK.with_borrow_mut(|talk| {
                talk.microphone = Some(microphone);
                talk.recording = recording;
            });
            // SAFETY: a timer on our own window.
            unsafe {
                SetTimer(
                    Some(window),
                    RELEASE_TIMER,
                    CHECK_EVERY.as_millis() as u32,
                    None,
                )
            };
            Ok(())
        }
        Err(e) => {
            TALK.with_borrow_mut(|talk| talk.hold.release(Instant::now()));
            Err(e)
        }
    }
}

/// On the timer: None while the keys are held; what was said once released.
pub fn check_release(window: HWND) -> Option<Result<Talked, String>> {
    if keys_down() {
        return None;
    }
    // SAFETY: our own window's timer.
    let _ = unsafe { KillTimer(Some(window), RELEASE_TIMER) };
    let (released, microphone, recording) = TALK.with_borrow_mut(|talk| {
        (
            talk.hold.release(Instant::now()),
            talk.microphone.take(),
            std::mem::take(&mut talk.recording),
        )
    });
    let stopped = microphone.map_or(Ok(()), Microphone::stop);
    Some(match (released?, stopped) {
        (_, Err(e)) => Err(e),
        (Released::TooShort, Ok(())) => Ok(Talked::Tap),
        (Released::Send, Ok(())) => save(&recording).map(Talked::Speech),
    })
}

fn keys_down() -> bool {
    // SAFETY: reads the keyboard state; the high bit means down now.
    unsafe {
        GetAsyncKeyState(i32::from(VK_SPACE.0)) < 0 && GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0
    }
}

/// `%LOCALAPPDATA%\glide\voice\talk.wav`: one at a time, deleted once heard.
fn save(recording: &Mutex<Recording>) -> Result<PathBuf, String> {
    let wav = recording
        .lock()
        .map_err(|_| "the recording failed")?
        .to_wav();
    let path = crate::data_folder().join("voice").join("talk.wav");
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("cannot save the recording: {e}"))?;
    }
    std::fs::write(&path, wav).map_err(|e| format!("cannot save the recording: {e}"))?;
    Ok(path)
}
