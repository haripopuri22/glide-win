//! Live mode: a spoken conversation with a real-time model that sees the
//! screen, as in Freefall for Mac. The microphone streams to the brain, the
//! agent's voice comes back and plays, and the session keeps sending frames
//! and running the agent's commands until Live ends or Esc twice.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use freefall_client_core::Client;
use freefall_client_core::media::{self, MediaKind};
use freefall_client_core::transport::Transport;
use serde_json::Value;

use super::task::stay_connected;
use crate::voice::Microphone;
use crate::voice::player::{Player, Voice};

/// How often the session sends a fresh frame: Live models take one a second.
const FRAME_EVERY: Duration = Duration::from_secs(1);

/// What the user chose for this conversation.
pub struct LiveChoice {
    /// The Live model, as `vendor:model`; None is the brain's default.
    pub model: Option<String>,
    /// With headphones the microphone stays open while the agent speaks, so
    /// the user can talk over it. On speakers it would hear itself.
    pub headphones: bool,
    /// A recording to say instead of the microphone (24 kHz mono PCM16),
    /// for tests: streamed as it would be spoken, then silence.
    pub speech: Option<Vec<u8>>,
}

/// How the conversation is going, from the brain's `live.*` events.
#[derive(Default)]
struct Conversation {
    /// Lines for the user, in order, not shown yet.
    lines: Vec<String>,
    /// Why Live ended; None while it runs.
    ended: Option<String>,
    /// What the brain has heard the user say, as it last sent it: Gemini
    /// never marks it final, so it is shown when the agent answers.
    heard: String,
    /// How much of `heard` is shown already.
    heard_shown: usize,
}

/// Talk with the agent over `client`'s session; `connection` is the same
/// session's transport, which the microphone writes to from its thread.
pub fn converse<T, C>(
    client: &mut Client<T>,
    connection: C,
    choice: &LiveChoice,
    mut show: impl FnMut(String),
    output: impl FnMut(String),
) -> Result<(), String>
where
    T: Transport,
    C: Transport + Send + 'static,
{
    let player = Player::start()?;
    let conversation = Rc::new(RefCell::new(Conversation::default()));
    let voice = player.voice();
    client.set_voice_sink(Box::new(move |pcm| voice.play(pcm)));
    let heard = Rc::clone(&conversation);
    let voice = player.voice();
    client.set_live_sink(Box::new(move |kind, data| {
        if heard.borrow_mut().note(kind, data) == Heard::UserSpokeOver {
            voice.hush();
        }
    }));
    client.live_start(choice.model.as_deref(), true)?;
    let send = audio_up(connection, player.voice(), choice.headphones);
    // Whichever sends the user's voice, it stops when dropped.
    let ears: Box<dyn std::any::Any> = match &choice.speech {
        Some(pcm) => Box::new(Replay::start(pcm.clone(), send)),
        None => Box::new(Microphone::start(send)?),
    };
    let watched = Rc::clone(&conversation);
    let outcome = stay_connected(
        client,
        FRAME_EVERY,
        || {
            let mut conversation = watched.borrow_mut();
            for line in conversation.lines.drain(..) {
                show(line);
            }
            conversation.ended.is_none()
        },
        output,
    );
    drop(ears);
    let _ = client.live_stop();
    let ended = conversation.borrow_mut().ended.take();
    match (outcome, ended) {
        (Err(e), _) => Err(e),
        (Ok(()), Some(why)) if why != ENDED => Err(why),
        (Ok(()), _) => Ok(()),
    }
}

const ENDED: &str = "Live ended";

/// What one `live.*` event asks of the speakers.
#[derive(Debug, PartialEq)]
enum Heard {
    Nothing,
    /// The user spoke over the agent: what it was saying stops.
    UserSpokeOver,
}

impl Conversation {
    fn note(&mut self, kind: &str, data: &Value) -> Heard {
        match kind {
            "live.state" => self.state(data),
            "live.transcript" if data["role"] == "user" => self.user_said(data),
            "live.transcript" if data["final"] == true => self.agent_said(data),
            "live.activity" if data["who"] == "agent" && data["interrupted"] == true => {
                return Heard::UserSpokeOver;
            }
            _ => {}
        }
        Heard::Nothing
    }

    fn state(&mut self, data: &Value) {
        let model = data["provider"].as_str().unwrap_or("the Live model");
        if data["on"] == true {
            self.lines
                .push(format!("Live is on with {model}: talk. Esc twice ends it."));
            return;
        }
        self.ended = Some(match data["error"].as_str() {
            Some(error) => format!("Live ended: {error}"),
            None => ENDED.to_string(),
        });
    }

    /// The brain resends all the user said lately, growing, and again
    /// from the start once it is final.
    fn user_said(&mut self, data: &Value) {
        let text = data["text"].as_str().unwrap_or_default();
        if !text.starts_with(&self.heard[..self.heard_shown]) {
            self.heard_shown = 0;
        }
        self.heard = text.to_string();
        if data["final"] == true {
            self.show_heard();
        }
    }

    fn agent_said(&mut self, data: &Value) {
        self.show_heard();
        let text = data["text"].as_str().unwrap_or_default().trim();
        if !text.is_empty() {
            self.lines.push(format!("glide: {text}"));
        }
    }

    /// What the user said since it was last shown, if anything.
    fn show_heard(&mut self) {
        let new = self.heard[self.heard_shown..].trim();
        if !new.is_empty() {
            self.lines.push(format!("you: {new}"));
        }
        self.heard_shown = self.heard.len();
    }
}

/// Sends audio up `connection` as media frames. On speakers, what is heard
/// while the agent speaks goes as silence: it is the agent's own voice.
fn audio_up<C: Transport + Send + 'static>(
    mut connection: C,
    voice: Voice,
    headphones: bool,
) -> impl FnMut(&[u8]) + Send + 'static {
    let started = Instant::now();
    let mut seq = 0u32;
    let mut silence = Vec::new();
    move |pcm| {
        seq = seq.wrapping_add(1);
        let audio = if !headphones && voice.sounding() {
            silence.resize(pcm.len(), 0);
            &silence[..]
        } else {
            pcm
        };
        let frame = media::encode(
            MediaKind::AudioIn,
            started.elapsed().as_secs_f64(),
            seq,
            audio,
        );
        let _ = connection.send_binary(frame);
    }
}

/// A recording said in real time, in 20 ms pieces, then silence until
/// dropped, as a microphone would send it.
struct Replay {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

/// 20 ms of 24 kHz PCM16.
const PIECE_BYTES: usize = 24_000 * 2 / 50;
const PIECE: Duration = Duration::from_millis(20);

impl Replay {
    fn start(pcm: Vec<u8>, mut send: impl FnMut(&[u8]) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            let silence = vec![0u8; PIECE_BYTES];
            let mut pieces = pcm.chunks(PIECE_BYTES);
            while !stopped.load(Ordering::SeqCst) {
                send(pieces.next().unwrap_or(&silence));
                thread::sleep(PIECE);
            }
        });
        Self {
            stop,
            worker: Some(worker),
        }
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn noted(events: &[(&str, Value)]) -> Conversation {
        let mut conversation = Conversation::default();
        for (kind, data) in events {
            conversation.note(kind, data);
        }
        conversation
    }

    #[test]
    fn the_user_speaking_over_the_agent_hushes_it() {
        let mut conversation = Conversation::default();
        let over = json!({"who": "agent", "active": false, "interrupted": true});
        assert_eq!(
            conversation.note("live.activity", &over),
            Heard::UserSpokeOver
        );
        let user = json!({"who": "user", "active": true});
        assert_eq!(conversation.note("live.activity", &user), Heard::Nothing);
    }

    #[test]
    fn final_transcripts_become_lines() {
        let conversation = noted(&[
            (
                "live.state",
                json!({"on": true, "provider": "gemini-live:gemini-live-1"}),
            ),
            (
                "live.transcript",
                json!({"role": "user", "text": "What is on my screen?", "final": false}),
            ),
            (
                "live.transcript",
                json!({"role": "user", "text": "What is on my screen? ", "final": true}),
            ),
            (
                "live.transcript",
                json!({"role": "agent", "text": "Notepad, empty.", "final": true}),
            ),
        ]);
        assert_eq!(
            conversation.lines,
            [
                "Live is on with gemini-live:gemini-live-1: talk. Esc twice ends it.",
                "you: What is on my screen?",
                "glide: Notepad, empty.",
            ]
        );
        assert!(conversation.ended.is_none());
    }

    #[test]
    fn each_thing_the_user_said_is_shown_once() {
        let conversation = noted(&[
            (
                "live.transcript",
                json!({"role": "user", "text": "Read it", "final": false}),
            ),
            (
                "live.transcript",
                json!({"role": "agent", "text": "Apples.", "final": true}),
            ),
            (
                "live.transcript",
                json!({"role": "user", "text": "Read it and the title", "final": false}),
            ),
            (
                "live.transcript",
                json!({"role": "agent", "text": "Shopping.", "final": true}),
            ),
            (
                "live.transcript",
                json!({"role": "user", "text": "Thanks", "final": true}),
            ),
            (
                "live.transcript",
                json!({"role": "agent", "text": "Welcome.", "final": true}),
            ),
        ]);
        assert_eq!(
            conversation.lines,
            [
                "you: Read it",
                "glide: Apples.",
                "you: and the title",
                "glide: Shopping.",
                "you: Thanks",
                "glide: Welcome.",
            ]
        );
    }

    #[test]
    fn live_ending_says_why() {
        let refused = noted(&[(
            "live.state",
            json!({"on": false, "error": "no Gemini API key"}),
        )]);
        assert_eq!(
            refused.ended.as_deref(),
            Some("Live ended: no Gemini API key")
        );
        let stopped = noted(&[("live.state", json!({"on": false}))]);
        assert_eq!(stopped.ended.as_deref(), Some(ENDED));
    }
}
