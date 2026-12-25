//! "Hey glide": the tray listens, with no key held, on a thread of its own.
//!
//! Windows' speech engine listens on this computer for the wake phrase
//! (`voice::listener`). What it hears goes to the tray window as a message:
//! "Hey glide" alone shows that glide is listening; a request is saved as
//! a push to talk is, and runs as one.
//!
//! After a spoken task, `listen_for_follow_up` takes the next speech as a
//! request with no "Hey glide", for a few seconds once glide has stopped
//! speaking (its own voice is not a request).
//!
//! `GLIDE_HANDS_FREE_WAV`, for tests: listen to that WAV file instead of
//! the microphone, then stop quietly at its end.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::talk_key;
use crate::voice::Recording;
use crate::voice::hold::SHORTEST_TALK;
use crate::voice::listener::{Event, HandsFree};
use crate::voice::speaker;

/// Posted to the tray window when the listener heard something for it.
pub const WM_HANDS_FREE: u32 = WM_APP + 3;
/// How often the thread looks at its stop flag.
const LOOK_EVERY: Duration = Duration::from_millis(250);
const TEST_INPUT: &str = "GLIDE_HANDS_FREE_WAV";
/// A follow-up is listened for once glide has been quiet this long: its
/// last reply may still be on its way to the speakers.
const QUIET_BEFORE_FOLLOW_UP: Duration = Duration::from_secs(2);
/// A follow-up asked for longer ago than this is dropped: glide spoke on
/// and on, and the moment for it passed.
const FOLLOW_UP_GIVES_UP: Duration = Duration::from_secs(90);

pub enum Heard {
    /// "Hey glide" alone: say that glide is listening.
    Woke,
    /// After a task: glide listens for a follow-up, no "Hey glide" needed.
    AwaitingFollowUp,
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
    follow_up: Arc<FollowUpOrders>,
    heard: Receiver<Heard>,
}

impl Listening {
    /// Start listening; what it hears is posted to `window`.
    pub fn start(window: HWND) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let follow_up = Arc::new(FollowUpOrders::default());
        let (send, heard) = channel();
        let window = window.0 as isize;
        {
            let stop = Arc::clone(&stop);
            let follow_up = Arc::clone(&follow_up);
            std::thread::spawn(move || listen(&stop, &follow_up, &Post { send, window }));
        }
        Self {
            stop,
            follow_up,
            heard,
        }
    }

    /// A spoken task ended: once glide is quiet, take the next speech as
    /// a request, with no "Hey glide".
    pub fn listen_for_follow_up(&self) {
        self.follow_up.listen.store(true, Ordering::Relaxed);
    }

    /// A task started: a follow-up to the last one is no longer awaited,
    /// and speech in the room must not queue behind the new one.
    pub fn end_follow_up(&self) {
        self.follow_up.end.store(true, Ordering::Relaxed);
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

/// The tray's word on follow-ups, for the listening thread.
#[derive(Default)]
struct FollowUpOrders {
    listen: AtomicBool,
    end: AtomicBool,
}

/// A follow-up on the listening thread: asked for, then listened for.
#[derive(Default)]
struct FollowUp {
    asked: Option<Instant>,
    open: bool,
}

impl FollowUp {
    /// Take the tray's orders, and open the wait when it is due.
    fn act(&mut self, orders: &FollowUpOrders, hands_free: &mut HandsFree, post: &Post) {
        if orders.listen.swap(false, Ordering::Relaxed) {
            self.asked = Some(Instant::now());
        }
        // After `listen`: a task begun since the ask ends it.
        if orders.end.swap(false, Ordering::Relaxed) {
            self.asked = None;
            if std::mem::take(&mut self.open) {
                hands_free.end_follow_up();
            }
        }
        if let Some(asked) = self.asked
            && follow_up_is_due(asked)
        {
            self.asked = None;
            if asked.elapsed() < FOLLOW_UP_GIVES_UP {
                hands_free.await_follow_up();
                self.open = true;
                post.heard(Heard::AwaitingFollowUp);
            }
        }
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

fn listen(stop: &AtomicBool, orders: &FollowUpOrders, post: &Post) {
    // SAFETY: COM for this thread, undone before it ends.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let test_input = std::env::var_os(TEST_INPUT).map(PathBuf::from);
    let started = match &test_input {
        Some(wav) => HandsFree::on_wav(wav),
        None => HandsFree::on_microphone(),
    };
    match started {
        Ok(mut hands_free) => {
            let mut follow_up = FollowUp::default();
            while !stop.load(Ordering::Relaxed) {
                follow_up.act(orders, &mut hands_free, post);
                let next = hands_free.next(LOOK_EVERY);
                if matches!(next, Ok(Some(_))) {
                    // Whatever was heard, the follow-up wait is over or restarted.
                    follow_up.open = false;
                }
                match next {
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

/// Whether the follow-up asked for at `asked` is to be listened for now,
/// or given up: glide has been quiet a moment, or spoke too long.
fn follow_up_is_due(asked: Instant) -> bool {
    let quiet =
        asked.elapsed() >= QUIET_BEFORE_FOLLOW_UP && !speaker::spoke_within(QUIET_BEFORE_FOLLOW_UP);
    quiet || asked.elapsed() >= FOLLOW_UP_GIVES_UP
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
