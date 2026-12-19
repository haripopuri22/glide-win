//! "Hey glide": the tray listens, with no key held, on a thread of its own.
//!
//! Windows' speech engine listens on this computer for the wake phrase
//! (`voice::listener`). What it hears goes to the tray window as a message:
//! "Hey glide" alone shows that glide is listening; a request is saved as
//! a push to talk is, and runs as one.
//!
//! `GLIDE_HANDS_FREE_WAV`, for tests: listen to that WAV file instead of
//! the microphone, then stop quietly at its end.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::talk_key;
use crate::voice::Recording;
use crate::voice::hold::SHORTEST_TALK;
use crate::voice::listener::{Event, HandsFree};

/// Posted to the tray window when the listener heard something for it.
pub const WM_HANDS_FREE: u32 = WM_APP + 3;
/// How often the thread looks at its stop flag.
const LOOK_EVERY: Duration = Duration::from_millis(250);
const TEST_INPUT: &str = "GLIDE_HANDS_FREE_WAV";

pub enum Heard {
    /// "Hey glide" alone: say that glide is listening.
    Woke,
    /// No request came after it.
    NoRequest,
    /// A request was heard, but not its sound.
    Unheard(String),
    /// A request, saved for the brain to hear.
    Request(PathBuf),
    /// Listening could not start, or stopped.
    Failed(String),
}

pub struct Listening {
    stop: Arc<AtomicBool>,
    heard: Receiver<Heard>,
}

impl Listening {
    /// Start listening; what it hears is posted to `window`.
    pub fn start(window: HWND) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (send, heard) = channel();
        let window = window.0 as isize;
        {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || listen(&stop, &Post { send, window }));
        }
        Self { stop, heard }
    }

    /// Everything heard since the last call.
    pub fn take(&self) -> Vec<Heard> {
        self.heard.try_iter().collect()
    }
}

impl Drop for Listening {
    /// Tells the thread to stop, without waiting for it: starting the
    /// engine can take seconds, and the tray must not hang meanwhile. A
    /// recording it saved that no one took is deleted, here or by it.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for heard in self.heard.try_iter() {
            forget(heard);
        }
    }
}

/// A recording saved for a request no one will take.
fn forget(heard: Heard) {
    if let Heard::Request(wav) = heard {
        let _ = std::fs::remove_file(wav);
    }
}

/// Hands what was heard to the tray thread, and wakes it.
struct Post {
    send: Sender<Heard>,
    window: isize,
}

impl Post {
    fn heard(&self, heard: Heard) {
        if let Err(unsent) = self.send.send(heard) {
            // Listening was stopped: no one takes it.
            forget(unsent.0);
        } else {
            // SAFETY: a message to the tray's own window; a closed window
            // only makes the post fail.
            let _ = unsafe {
                PostMessageW(
                    Some(HWND(self.window as *mut _)),
                    WM_HANDS_FREE,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        }
    }
}

fn listen(stop: &AtomicBool, post: &Post) {
    // SAFETY: COM for this thread, undone before it ends.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let test_input = std::env::var_os(TEST_INPUT).map(PathBuf::from);
    let started = match &test_input {
        Some(wav) => HandsFree::on_wav(wav),
        None => HandsFree::on_microphone(),
    };
    match started {
        Ok(mut hands_free) => {
            while !stop.load(Ordering::Relaxed) {
                match hands_free.next(LOOK_EVERY) {
                    Ok(Some(Event::Woke)) => post.heard(Heard::Woke),
                    Ok(Some(Event::NoRequest)) => post.heard(Heard::NoRequest),
                    Ok(Some(Event::Unheard(why))) => post.heard(Heard::Unheard(why)),
                    Ok(Some(Event::Ended)) if test_input.is_some() => break,
                    Ok(Some(Event::Request(pcm))) => post.heard(request(&pcm)),
                    Ok(Some(Event::Ended)) => {
                        post.heard(Heard::Failed("the microphone stopped".into()));
                        break;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        post.heard(Heard::Failed(e));
                        break;
                    }
                }
            }
        }
        Err(e) => post.heard(Heard::Failed(e)),
    }
    if com.is_ok() {
        // SAFETY: pairs the CoInitializeEx above, on this thread.
        unsafe { CoUninitialize() };
    }
}

/// A request saved as a push to talk; too short to be speech, none.
fn request(pcm: &[u8]) -> Heard {
    let mut recording = Recording::new();
    recording.push(pcm);
    if recording.duration() < SHORTEST_TALK {
        return Heard::NoRequest;
    }
    match talk_key::save(&recording) {
        Ok(wav) => Heard::Request(wav),
        Err(e) => Heard::Failed(e),
    }
}
