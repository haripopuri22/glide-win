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
use super::threaded::MediaSender;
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
    /// What the user said in earlier stretches of speech, not shown yet:
    /// Gemini never marks it final, so it is shown when the agent answers.
    said: String,
    /// The stretch of speech going on. The brain resends all of it with
    /// each word, and starts afresh when the user starts speaking again.
    saying: String,
}

/// Talk with the agent over `client`'s session; `media` sends the user's
/// voice up the same session from the microphone's thread.
pub fn converse<T: Transport>(
    client: &mut Client<T>,
    media: MediaSender,
    choice: &LiveChoice,
    mut show: impl FnMut(String),
    output: impl FnMut(String),
) -> Result<(), String> {
    // No speakers: the conversation goes on in text.
    let player = match Player::start() {
        Ok(player) => Some(player),
        Err(why) => {
            show(format!("no voice ({why}): glide answers in text only"));
            None
        }
    };
    let voice = player.as_ref().map(Player::voice);
    let conversation = Rc::new(RefCell::new(Conversation::default()));
    if let Some(voice) = voice.clone() {
        client.set_voice_sink(Box::new(move |pcm| voice.play(pcm)));
    }
    let heard = Rc::clone(&conversation);
    let hushed = voice.clone();
    client.set_live_sink(Box::new(move |kind, data| {
        let spoken_over = heard.borrow_mut().note(kind, data) == Heard::UserSpokeOver;
        if let (true, Some(voice)) = (spoken_over, &hushed) {
            voice.hush();
        }
    }));
    client.live_start(choice.model.as_deref(), player.is_some())?;
    let send = audio_up(media, voice, choice.headphones);
    // Whichever sends the user's voice, it stops when dropped.
    let ears: Box<dyn std::any::Any> = match &choice.speech {
        Some(pcm) => Box::new(Replay::start(pcm.clone(), send)),
        None => Box::new(Microphone::start(send)?),
    };
    let outcome = stay_connected(
        client,
        FRAME_EVERY,
        || {
            show_new_lines(&conversation, &mut show);
            conversation.borrow().ended.is_none()
        },
        output,
    );
    drop(ears);
    let _ = client.live_stop();
    // What arrived with the last message: Esc twice or the brain closing
    // ends the session before the loop shows it.
    show_new_lines(&conversation, &mut show);
    let ended = conversation.borrow_mut().ended.take();
    match (outcome, ended) {
        (Err(e), _) => Err(e),
        (Ok(()), Some(why)) if why != ENDED => Err(why),
        (Ok(()), _) => Ok(()),
    }
}

fn show_new_lines(conversation: &RefCell<Conversation>, show: &mut impl FnMut(String)) {
    for line in conversation.borrow_mut().lines.drain(..) {
        show(line);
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
            "live.activity" if data["who"] == "user" && data["active"] == true => {
                self.started_speaking();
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

    fn user_said(&mut self, data: &Value) {
        self.saying = data["text"].as_str().unwrap_or_default().to_string();
        if data["final"] == true {
            self.show_heard();
        }
    }

    /// A new stretch of speech: the last one is kept until it is shown.
    fn started_speaking(&mut self) {
        let last = std::mem::take(&mut self.saying);
        self.said = format!("{} {}", self.said.trim(), last.trim());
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
        self.started_speaking();
        let new = std::mem::take(&mut self.said);
        let new = new.trim();
        if !new.is_empty() {
            self.lines.push(format!("you: {new}"));
        }
    }
}

/// Sends audio up `connection` as media frames. On speakers, what is heard
/// while the agent speaks goes as silence: it is the agent's own voice.
fn audio_up(
    media: MediaSender,
    voice: Option<Voice>,
    headphones: bool,
) -> impl FnMut(&[u8]) + Send + 'static {
    let started = Instant::now();
    let mut seq = 0u32;
    let mut silence = Vec::new();
    move |pcm| {
        seq = seq.wrapping_add(1);
        let echo = !headphones && voice.as_ref().is_some_and(Voice::sounding);
        let audio = if echo {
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
        let _ = media.send(frame);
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
    fn speech_in_two_stretches_shows_as_one_line() {
        let user = |text: &str| {
            (
                "live.transcript",
                json!({"role": "user", "text": text, "final": false}),
            )
        };
        let started = ("live.activity", json!({"who": "user", "active": true}));
        let conversation = noted(&[
            started.clone(),
            user("What does"),
            user("What does it say?"),
            started.clone(),
            user(" Answer"),
            user(" Answer briefly."),
            (
                "live.transcript",
                json!({"role": "agent", "text": "No search yet.", "final": true}),
            ),
            started,
            user("Thanks"),
            (
                "live.transcript",
                json!({"role": "agent", "text": "Welcome.", "final": true}),
            ),
        ]);
        assert_eq!(
            conversation.lines,
            [
                "you: What does it say? Answer briefly.",
                "glide: No search yet.",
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
