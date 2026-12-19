//! glide's replies, said aloud in Windows' own voice (SAPI), as Freefall's
//! Mac app says its `say` lines with the system voice. One thread of its
//! own speaks, so a reply never holds up the tray; a new reply waits for
//! the one before it, and `hush` stops them all.
//!
//! While glide speaks, and just after, `spoke_within` says so: hands-free
//! listening sets aside what the microphone heard meanwhile, which was
//! most likely glide itself.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A reply is cut to this many characters: a long one is for reading.
const LONGEST: usize = 600;
/// How often the speaking thread looks whether it is still speaking.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// How long glide counts as speaking at most, past a reply's own time (a
/// slow voice's): a voice that never reports done (no speakers) must not
/// keep hands-free deaf.
const SPEAKING_SLACK: Duration = Duration::from_secs(10);
/// A slow voice's time for one character.
const PER_CHARACTER: Duration = Duration::from_millis(100);

static ON: AtomicBool = AtomicBool::new(true);
static LAST_SPOKE: Mutex<Option<Instant>> = Mutex::new(None);

enum Order {
    Say(String),
    Hush,
}

/// Turn spoken replies on or off (the tray's saved choice).
pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
    if !on {
        hush();
    }
}

/// Say `text` once the replies before it are said; nothing when replies
/// are off.
pub fn say(text: &str) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    let text = speakable(text);
    if !text.is_empty() {
        send(Order::Say(text));
    }
}

/// Stop speaking, and drop the replies not said yet.
pub fn hush() {
    send(Order::Hush);
}

/// Whether glide was speaking within `lately`.
pub fn spoke_within(lately: Duration) -> bool {
    LAST_SPOKE
        .lock()
        .ok()
        .and_then(|last| *last)
        .is_some_and(|last| last.elapsed() < lately)
}

fn spoke_now() {
    if let Ok(mut last) = LAST_SPOKE.lock() {
        *last = Some(Instant::now());
    }
}

/// The reply as it is said: on one line, cut at a sentence's end past
/// `LONGEST` characters.
fn speakable(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some((cut, _)) = words.char_indices().nth(LONGEST) else {
        return words;
    };
    let head = &words[..cut];
    match head.rfind(['.', '!', '?']) {
        Some(end) => head[..=end].to_string(),
        None => head.to_string(),
    }
}

fn send(order: Order) {
    static ORDERS: OnceLock<Option<Mutex<Sender<Order>>>> = OnceLock::new();
    let orders = ORDERS.get_or_init(|| {
        let (sender, orders) = channel();
        std::thread::Builder::new()
            .name("glide-speaker".into())
            .spawn(move || speak(orders))
            .ok()
            .map(|_| Mutex::new(sender))
    });
    if let Some(Ok(sender)) = orders.as_ref().map(Mutex::lock) {
        let _ = sender.send(order);
    }
}

#[cfg(windows)]
fn speak(orders: Receiver<Order>) {
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::Media::Speech::{
        ISpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK, SPRS_IS_SPEAKING, SPVOICESTATUS,
        SpVoice,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };
    use windows::Win32::System::Threading::WaitForSingleObject;
    use windows::core::{HSTRING, PWSTR};

    // SAFETY: COM is started on this thread and used only from it; the
    // voice is released before COM is uninitialized. The done event is the
    // voice's own, valid while it lives.
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        if let Ok(voice) = CoCreateInstance::<_, ISpVoice>(&SpVoice, None, CLSCTX_ALL) {
            // Signalled once everything queued is said; the voice's own
            // state must agree, so a signal left from before is not taken.
            let done = voice.SpeakCompleteEvent();
            // Its state unreadable counts as idle: glide never stays
            // "speaking" on a voice that cannot say.
            let is_idle = || {
                if WaitForSingleObject(done, 0) != WAIT_OBJECT_0 {
                    return false;
                }
                let mut status = SPVOICESTATUS::default();
                let mut bookmark = PWSTR::null();
                let read = voice.GetStatus(&mut status, &mut bookmark).is_ok();
                // SAPI allocates the bookmark for the caller to free.
                if !bookmark.is_null() {
                    CoTaskMemFree(Some(bookmark.0 as _));
                }
                !read
                    || (status.dwRunningState & SPRS_IS_SPEAKING.0 as u32 == 0
                        && status.ulCurrentStream >= status.ulLastStreamQueued)
            };
            let mut speaking = false;
            // When everything queued should be said by, at the latest.
            let mut said_by = Instant::now();
            loop {
                let order = if speaking {
                    spoke_now();
                    match orders.recv_timeout(LOOK_EVERY) {
                        Ok(order) => order,
                        Err(RecvTimeoutError::Timeout) => {
                            speaking = !is_idle() && Instant::now() < said_by;
                            if !speaking {
                                let _ = voice.Speak(
                                    &HSTRING::new(),
                                    (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32,
                                    None,
                                );
                            }
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                } else {
                    match orders.recv() {
                        Ok(order) => order,
                        Err(_) => break,
                    }
                };
                speaking = match order {
                    Order::Say(text) => {
                        let queued = voice
                            .Speak(
                                &HSTRING::from(text.as_str()),
                                (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32,
                                None,
                            )
                            .is_ok();
                        if queued {
                            // Only speech really queued counts as glide speaking.
                            spoke_now();
                            let takes = PER_CHARACTER * text.chars().count() as u32;
                            said_by = said_by.max(Instant::now()) + takes + SPEAKING_SLACK;
                        }
                        // A reply that failed leaves the one playing playing.
                        speaking || queued
                    }
                    Order::Hush => {
                        said_by = Instant::now();
                        // Quieted (by the user, mostly): what is heard next
                        // is theirs, not an echo of glide.
                        if let Ok(mut last) = LAST_SPOKE.lock() {
                            *last = None;
                        }
                        let _ = voice.Speak(
                            &HSTRING::new(),
                            (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32,
                            None,
                        );
                        false
                    }
                };
            }
        }
        CoUninitialize();
    }
}

#[cfg(not(windows))]
fn speak(orders: Receiver<Order>) {
    while orders.recv().is_ok() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_said_on_one_line() {
        assert_eq!(speakable("  Alex\nsent it.  "), "Alex sent it.");
    }

    /// Speaks aloud: run by hand with `--ignored`.
    #[test]
    #[ignore = "speaks through the speakers"]
    fn windows_says_a_reply_and_glide_knows_it_is_speaking() {
        say("glide can speak.");
        std::thread::sleep(Duration::from_millis(700));
        assert!(spoke_within(Duration::from_millis(300)));
        hush();
        std::thread::sleep(Duration::from_millis(3000));
        assert!(!spoke_within(Duration::from_millis(1000)));
    }

    #[test]
    fn a_long_reply_is_cut_at_a_sentence_end() {
        let long = format!("{} Then more.", "Word word word. ".repeat(60));
        let said = speakable(&long);
        assert!(said.chars().count() <= LONGEST, "{}", said.len());
        assert!(said.ends_with('.'), "{said}");
    }
}
