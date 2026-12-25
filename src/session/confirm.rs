//! Freefall's confirmations, asked of the user. Before a step that can lose
//! work or reach other people (closing an app, sending, deleting), the
//! brain sends `confirm.request` and waits. Freefall's own client without a
//! screen answers no to all of them; glide asks the user in a Yes/No box
//! (No by default, and no when the countdown runs out) and answers for them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use freefall_client_core::safety::{UserEvent, UserEventKind};
use freefall_client_core::transport::{Incoming, Transport};
use serde_json::{Value, json};

/// What glide shows the user: the step's summary and how long they have.
pub type Ask = Box<dyn FnMut(&str, Duration) -> bool>;

/// A transport that answers the brain's confirmations by asking the user,
/// and passes everything else through.
pub struct Confirming<T> {
    inner: T,
    ask: Ask,
    asked: Arc<AtomicBool>,
}

impl<T> Confirming<T> {
    /// `asked` turns true after each question, so the user's own click on
    /// the box is not taken for taking over (see `ignore_answer_clicks`).
    pub fn new(inner: T, ask: Ask, asked: Arc<AtomicBool>) -> Self {
        Self { inner, ask, asked }
    }
}

impl<T: Transport> Transport for Confirming<T> {
    fn send_text(&mut self, text: String) -> Result<(), String> {
        self.inner.send_text(text)
    }

    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.inner.send_binary(bytes)
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Incoming>, String> {
        let incoming = self.inner.recv(timeout)?;
        let Some(Incoming::Text(text)) = &incoming else {
            return Ok(incoming);
        };
        let Some(request) = confirm_request(text) else {
            trace_verdict(text);
            return Ok(incoming);
        };
        let approved = (self.ask)(&request.summary, request.countdown);
        self.asked.store(true, Ordering::SeqCst);
        if std::env::var_os("GLIDE_TRACE").is_some() {
            eprintln!(
                "confirm {}: {} -> approved={approved}",
                request.id, request.summary
            );
        }
        let reply = json!({
            "type": "confirm.reply",
            "ts": 0,
            "data": {"confirm_id": request.id, "approved": approved},
        });
        self.inner.send_text(reply.to_string())?;
        Ok(None)
    }

    fn close_reason(&self) -> Option<String> {
        self.inner.close_reason()
    }
}

/// With `GLIDE_TRACE=1`, the brain's reasons the client does not keep:
/// each safety verdict and task update, as sent.
fn trace_verdict(text: &str) {
    if std::env::var_os("GLIDE_TRACE").is_none() {
        return;
    }
    let Ok(message) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let kind = message
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if matches!(kind, "computer.safety.finished" | "task.updated" | "error") {
        let data = message
            .get("data")
            .map(Value::to_string)
            .unwrap_or_default();
        let shown: String = data.chars().take(400).collect();
        eprintln!("brain {kind}: {shown}");
    }
}

struct Request {
    id: String,
    summary: String,
    countdown: Duration,
}

fn confirm_request(text: &str) -> Option<Request> {
    let message: Value = serde_json::from_str(text).ok()?;
    if message.get("type")?.as_str()? != "confirm.request" {
        return None;
    }
    let data = message.get("data")?;
    Some(Request {
        id: data.get("confirm_id")?.as_str()?.to_string(),
        summary: data
            .get("summary")?
            .as_str()
            .unwrap_or("this step")
            .to_string(),
        countdown: Duration::from_secs_f64(
            data.get("countdown_s")
                .and_then(Value::as_f64)
                .unwrap_or(30.0)
                .clamp(1.0, 600.0),
        ),
    })
}

/// The user's input monitor, minus the mouse input that answered a
/// question: in the first batch after each question the clicks and moves
/// are dropped. Keys always count: Esc twice pressed while the box was up
/// must still stop everything.
pub fn ignore_answer_clicks(
    mut drain: impl FnMut() -> Vec<UserEvent>,
    asked: Arc<AtomicBool>,
) -> impl FnMut() -> Vec<UserEvent> {
    move || {
        let mut events = drain();
        if asked.swap(false, Ordering::SeqCst) {
            events.retain(|e| is_key(e.kind));
        }
        events
    }
}

fn is_key(kind: UserEventKind) -> bool {
    matches!(kind, UserEventKind::KeyDown { .. } | UserEventKind::KeyUp)
}

/// Tells each box apart, so a timed-out box is the one that gets closed.
#[cfg(windows)]
static BOXES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// `confirm=never` in settings: every step runs unasked. Each one is said
/// in the task's output, so what ran without a box can be read after.
pub fn approve_without_asking(summary: &str, _countdown: Duration) -> bool {
    eprintln!("ran without asking (confirm=never): {summary}");
    true
}

/// Ask in a topmost Yes/No box, No by default; no answer in time is no.
#[cfg(windows)]
pub fn ask_in_a_box(summary: &str, countdown: Duration) -> bool {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetForegroundWindow, IDNO, IDYES, MB_DEFBUTTON2, MB_ICONWARNING,
        MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW, PostMessageW, SetForegroundWindow,
        SetWindowTextW, WM_COMMAND,
    };
    use windows::core::HSTRING;

    let number = BOXES.fetch_add(1, Ordering::SeqCst) + 1;
    let title = box_title(number, countdown.as_secs());
    let text = format!(
        "glide is about to: {summary}\n\nThis can lose unsaved work or reach other people. \
         Allow it?\n\nYes runs it; No skips it. No answer in {} seconds (the title counts \
         down) means no.",
        countdown.as_secs()
    );
    // The box takes the foreground, and Windows does not hand it back to the
    // app glide was working in: the step after an answer would land
    // elsewhere. glide gives it back.
    // SAFETY: plain query.
    let in_front = unsafe { GetForegroundWindow() };
    let give_back = move || {
        if !in_front.is_invalid() {
            // SAFETY: a window handle; a stale one only fails.
            let _ = unsafe { SetForegroundWindow(in_front) };
        }
    };
    let (sender, receiver) = std::sync::mpsc::channel();
    let shown_title = title.clone();
    std::thread::spawn(move || {
        // SAFETY: a modal box on this thread; the strings live through it.
        let answer = unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(text),
                &HSTRING::from(shown_title),
                MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND,
            )
        };
        let _ = sender.send(answer == IDYES);
    });
    // The title counts down each second, so the time left shows.
    let mut shown = None;
    let mut left = countdown.as_secs();
    let answer = loop {
        match receiver.recv_timeout(Duration::from_secs(1).min(countdown)) {
            Ok(answer) => break Some(answer),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break None,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        // SAFETY: our own box, found once by its first title.
        if shown.is_none() {
            shown = unsafe { FindWindowW(None, &HSTRING::from(title.as_str())) }.ok();
        }
        left = left.saturating_sub(1);
        if left == 0 {
            break None;
        }
        if let Some(open) = shown {
            // SAFETY: our own box; a closed one only fails.
            let _ = unsafe { SetWindowTextW(open, &HSTRING::from(box_title(number, left))) };
        }
    };
    give_back();
    answer.unwrap_or_else(|| {
        // Answered No for the user: a Yes/No box ignores WM_CLOSE, and one
        // left up would take a late Yes that counts for nothing.
        let open =
            shown.or_else(|| unsafe { FindWindowW(None, &HSTRING::from(title.as_str())) }.ok());
        if let Some(open) = open {
            // SAFETY: our own box.
            let _ =
                unsafe { PostMessageW(Some(open), WM_COMMAND, WPARAM(IDNO.0 as usize), LPARAM(0)) };
        }
        false
    })
}

/// The box's title, with the seconds left.
#[cfg(windows)]
fn box_title(number: u64, seconds_left: u64) -> String {
    format!("glide: allow this step? {seconds_left} s left #{number}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::transport::{MemTransport, mem_pair};

    fn received(side: &mut MemTransport) -> Value {
        match side.recv(Duration::from_millis(50)).unwrap() {
            Some(Incoming::Text(text)) => serde_json::from_str(&text).unwrap(),
            other => panic!("nothing: {other:?}"),
        }
    }

    fn request() -> String {
        json!({"type": "confirm.request", "ts": 0, "data": {
            "confirm_id": "k1", "cmd_id": "c1", "summary": "press alt+f4 (quits or closes)", "countdown_s": 60
        }})
        .to_string()
    }

    fn confirming(answer: bool) -> (Confirming<MemTransport>, MemTransport, Arc<AtomicBool>) {
        let (app, brain) = mem_pair();
        let asked = Arc::new(AtomicBool::new(false));
        let ask: Ask = Box::new(move |summary, countdown| {
            assert!(summary.contains("alt+f4"));
            assert_eq!(countdown, Duration::from_secs(60));
            answer
        });
        (Confirming::new(app, ask, asked.clone()), brain, asked)
    }

    #[test]
    fn the_users_yes_goes_back_to_the_brain() {
        let (mut app, mut brain, asked) = confirming(true);
        brain.send_text(request()).unwrap();
        assert!(app.recv(Duration::from_millis(50)).unwrap().is_none());
        let reply = received(&mut brain);
        assert_eq!(reply["type"], "confirm.reply");
        assert_eq!(reply["data"], json!({"confirm_id": "k1", "approved": true}));
        assert!(asked.load(Ordering::SeqCst));
    }

    #[test]
    fn the_users_no_goes_back_to_the_brain() {
        let (mut app, mut brain, _) = confirming(false);
        brain.send_text(request()).unwrap();
        app.recv(Duration::from_millis(50)).unwrap();
        assert_eq!(received(&mut brain)["data"]["approved"], false);
    }

    #[test]
    fn other_messages_pass_through() {
        let (mut app, mut brain, _) = confirming(true);
        let say = json!({"type": "say", "ts": 0, "data": {"text": "hi"}}).to_string();
        brain.send_text(say.clone()).unwrap();
        assert_eq!(
            app.recv(Duration::from_millis(50)).unwrap(),
            Some(Incoming::Text(say))
        );
    }

    fn event(kind: UserEventKind) -> UserEvent {
        UserEvent {
            kind,
            tag: 0,
            t: 0.0,
        }
    }

    #[test]
    fn the_click_that_answered_is_not_a_takeover() {
        let asked = Arc::new(AtomicBool::new(true));
        let click = event(UserEventKind::MouseDown);
        let mut drain = ignore_answer_clicks(move || vec![click], asked.clone());
        assert!(drain().is_empty(), "the answer's click");
        assert_eq!(drain(), vec![click], "later input is the user's");
    }

    #[test]
    fn esc_pressed_while_the_box_was_up_still_counts() {
        let asked = Arc::new(AtomicBool::new(true));
        let esc = event(UserEventKind::KeyDown { escape: true });
        let click = event(UserEventKind::MouseDown);
        let mut drain = ignore_answer_clicks(move || vec![click, esc, esc], asked);
        assert_eq!(drain(), vec![esc, esc]);
    }

    #[cfg(windows)]
    #[test]
    fn the_box_title_shows_the_seconds_left() {
        assert_eq!(box_title(3, 60), "glide: allow this step? 60 s left #3");
        assert_eq!(box_title(3, 9), "glide: allow this step? 9 s left #3");
    }
}
