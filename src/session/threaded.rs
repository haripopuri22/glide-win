//! The connection to the brain on a thread of its own. The brain pings
//! every 20 s and drops a session whose pong is 20 s late; the websocket
//! answers a ping only while it is read. glide's task thread stops reading
//! while a step runs or a confirm box waits for an answer (up to 60 s), and
//! the session ended with "connection aborted" (os error 10053) mid-task.
//! Here the connection is read all the time, so pings are always answered;
//! the task thread gets what arrived through a channel.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use freefall_client_core::transport::{Incoming, Transport};

/// How long the connection thread waits for the brain before it looks for
/// something to send.
const POLL: Duration = Duration::from_millis(20);

enum Outgoing {
    Text(String),
    Binary(Vec<u8>),
}

pub struct Threaded {
    outgoing: Sender<Outgoing>,
    incoming: Receiver<Result<Incoming, String>>,
    /// The brain's reason for closing, read on the connection thread.
    close_reason: Arc<Mutex<Option<String>>>,
}

impl Threaded {
    pub fn new<T: Transport + Send + 'static>(mut inner: T) -> Self {
        let (outgoing, to_send) = channel::<Outgoing>();
        let (arrived, incoming) = channel();
        let close_reason = Arc::new(Mutex::new(None));
        let reason = Arc::clone(&close_reason);
        std::thread::spawn(move || {
            loop {
                loop {
                    let sent = match to_send.try_recv() {
                        Ok(Outgoing::Text(text)) => inner.send_text(text),
                        Ok(Outgoing::Binary(bytes)) => inner.send_binary(bytes),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        // The session is over.
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                    };
                    if let Err(e) = sent {
                        let _ = arrived.send(Err(e));
                        return;
                    }
                }
                match inner.recv(POLL) {
                    Ok(None) => {}
                    Ok(Some(message)) => {
                        let closed = message == Incoming::Closed;
                        if closed && let Ok(mut reason) = reason.lock() {
                            *reason = inner.close_reason();
                        }
                        if arrived.send(Ok(message)).is_err() || closed {
                            return;
                        }
                    }
                    Err(e) => {
                        let _ = arrived.send(Err(e));
                        return;
                    }
                }
            }
        });
        Self {
            outgoing,
            incoming,
            close_reason,
        }
    }

    /// Media frames (Live's microphone) straight to the connection thread,
    /// from any thread, never waiting on the task thread's reads.
    pub fn media_sender(&self) -> MediaSender {
        MediaSender(self.outgoing.clone())
    }

    fn send(&mut self, message: Outgoing) -> Result<(), String> {
        self.outgoing
            .send(message)
            .map_err(|_| "the connection to the brain is closed".to_string())
    }
}

/// See `Threaded::media_sender`.
#[derive(Clone)]
pub struct MediaSender(Sender<Outgoing>);

impl MediaSender {
    pub fn send(&self, frame: Vec<u8>) -> Result<(), String> {
        self.0
            .send(Outgoing::Binary(frame))
            .map_err(|_| "the connection to the brain is closed".to_string())
    }
}

impl Transport for Threaded {
    fn send_text(&mut self, text: String) -> Result<(), String> {
        self.send(Outgoing::Text(text))
    }

    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.send(Outgoing::Binary(bytes))
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Incoming>, String> {
        match self.incoming.recv_timeout(timeout) {
            Ok(arrived) => arrived.map(Some),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Ok(Some(Incoming::Closed)),
        }
    }

    fn close_reason(&self) -> Option<String> {
        self.close_reason.lock().ok()?.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::transport::mem_pair;

    #[test]
    fn messages_pass_both_ways_while_the_task_thread_is_away() {
        let (near, mut far) = mem_pair();
        let mut threaded = Threaded::new(near);
        threaded.send_text("hello".into()).unwrap();
        far.send_text("welcome".into()).unwrap();
        // The task thread is busy; the connection thread keeps going.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            far.recv(Duration::from_secs(1)).unwrap(),
            Some(Incoming::Text("hello".into()))
        );
        assert_eq!(
            threaded.recv(Duration::from_secs(1)).unwrap(),
            Some(Incoming::Text("welcome".into()))
        );
        assert_eq!(threaded.recv(Duration::from_millis(30)).unwrap(), None);
    }

    struct ClosesWithAReason;

    impl Transport for ClosesWithAReason {
        fn send_text(&mut self, _: String) -> Result<(), String> {
            Ok(())
        }
        fn send_binary(&mut self, _: Vec<u8>) -> Result<(), String> {
            Ok(())
        }
        fn recv(&mut self, _: Duration) -> Result<Option<Incoming>, String> {
            Ok(Some(Incoming::Closed))
        }
        fn close_reason(&self) -> Option<String> {
            Some("this brain serves only the app that started it".into())
        }
    }

    #[test]
    fn the_brain_s_reason_for_closing_comes_through() {
        let mut threaded = Threaded::new(ClosesWithAReason);
        assert_eq!(
            threaded.recv(Duration::from_secs(1)).unwrap(),
            Some(Incoming::Closed)
        );
        assert_eq!(
            threaded.close_reason().as_deref(),
            Some("this brain serves only the app that started it")
        );
    }
}
