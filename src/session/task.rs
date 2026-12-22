//! One task in a started session: typed text, or a recording the brain
//! transcribes and runs as what it heard.
//!
//! The flow follows Freefall's `runner::run_with_output` and
//! `wait_for_task` (MIT, see NOTICE). The client does not send audio yet,
//! so glide shares the session's connection and sends the brain's audio
//! frames and `input.audio.end` itself, between the client's own messages.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use freefall_client_core::media::{self, MediaKind};
use freefall_client_core::protocol::{BrainEvent, CommandResult, encode, ev};
use freefall_client_core::transport::{Incoming, Transport};
use freefall_client_core::{Client, Received};

use super::frame_clock::FrameClock;

/// Audio goes out in pieces of this many bytes: half a second each.
const PIECE: usize = 24_000;
/// Event ids glide sends start here, far from the client's own (1, 2, ...).
const FIRST_EVENT_ID: u64 = 1 << 48;
const TIMED_OUT: &str = "timed out before the task ended";

/// One connection used by both the client and glide.
pub struct Shared<T>(Arc<Mutex<T>>);

impl<T> Shared<T> {
    pub fn new(transport: T) -> Self {
        Self(Arc::new(Mutex::new(transport)))
    }

    fn with<R>(&self, use_it: impl FnOnce(&mut T) -> Result<R, String>) -> Result<R, String> {
        let mut transport = self.0.lock().map_err(|_| "the connection failed")?;
        use_it(&mut transport)
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: Transport> Transport for Shared<T> {
    fn send_text(&mut self, text: String) -> Result<(), String> {
        self.with(|t| t.send_text(text))
    }

    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.with(|t| t.send_binary(bytes))
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Incoming>, String> {
        self.with(|t| t.recv(timeout))
    }

    fn close_reason(&self) -> Option<String> {
        self.0.lock().ok()?.close_reason()
    }
}

/// Send a recording (24 kHz mono PCM16) and mark its end, which asks the
/// brain to transcribe it.
pub fn send_speech(
    connection: &mut impl Transport,
    session: &str,
    now: f64,
    pcm: &[u8],
) -> Result<(), String> {
    for (seq, piece) in pcm.chunks(PIECE).enumerate() {
        connection.send_binary(media::encode(MediaKind::AudioIn, now, seq as u32, piece))?;
    }
    let no_data: HashMap<String, String> = HashMap::new();
    connection.send_text(encode(
        ev::INPUT_AUDIO_END,
        Some(session),
        now,
        FIRST_EVENT_ID + 1,
        &no_data,
    ))
}

/// The memory the tray wrote to standard input, read when glide starts.
static MEMORY_FROM_TRAY: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// If the tray said it wrote the user's memory to standard input, read it
/// now, so the tray's write never waits, and take the flag out of this
/// process's environment, so no app a task opens inherits it (a glide run
/// from there would wait on its console). Call first in `main`, while no
/// other thread runs.
pub fn take_memory_from_tray() {
    if std::env::var_os(MEMORY_ON_STDIN).is_none() {
        return;
    }
    // SAFETY: called at the start of main, before any other thread exists.
    unsafe { std::env::remove_var(MEMORY_ON_STDIN) };
    let mut memory = String::new();
    if std::io::Read::read_to_string(&mut std::io::stdin(), &mut memory).is_ok() {
        let _ = MEMORY_FROM_TRAY.set(memory);
    }
}

fn memory_from_tray() -> Option<&'static str> {
    MEMORY_FROM_TRAY
        .get()
        .map(String::as_str)
        .filter(|memory| !memory.trim().is_empty())
}

/// Set by the tray when it writes the user's recent tasks to this
/// process's standard input, for the brain to know what a follow-up
/// refers to (Freefall's `memory.set`). The memory itself is never in the
/// environment, which every app a task opens would inherit.
pub const MEMORY_ON_STDIN: &str = "GLIDE_MEMORY_ON_STDIN";
/// The longest memory the brain accepts (Freefall's MAX_MEMORY_CHARS).
const MEMORY_CHARS: usize = 2000;

/// Give the brain the user's memory before the task: it is in the
/// planner's prompt, fenced as untrusted, and never in its run log.
pub fn send_memory(
    connection: &mut impl Transport,
    session: &str,
    now: f64,
    memory: &str,
) -> Result<(), String> {
    let memory: String = memory.chars().take(MEMORY_CHARS).collect();
    let data = HashMap::from([("text", memory)]);
    connection.send_text(encode(
        "memory.set",
        Some(session),
        now,
        FIRST_EVENT_ID,
        &data,
    ))
}

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ask<'a> {
    Text(&'a str),
    /// 24 kHz mono PCM16, for the brain to transcribe.
    Speech(&'a [u8]),
}

/// Send the ask in a started session, then answer the brain until its task
/// ends. Prints how the task went, as the client does, and for speech first
/// what the brain heard.
pub fn run_task<T: Transport>(
    client: &mut Client<Shared<T>>,
    connection: &mut Shared<T>,
    session: &str,
    ask: Ask,
    budget: Duration,
    mut output: impl FnMut(String),
) -> Result<(), String> {
    // Best effort: the task runs without it if it cannot be sent.
    let memory_sent = memory_from_tray()
        .is_some_and(|memory| send_memory(connection, session, client.now(), memory).is_ok());
    match ask {
        Ask::Text(text) => client.send_text(text)?,
        Ask::Speech(pcm) => send_speech(connection, session, client.now(), pcm)?,
    }
    let spoken = match ask {
        Ask::Text(_) => None,
        Ask::Speech(_) => Some(Spoken {
            memory_refusal_forgiven: !memory_sent,
        }),
    };
    let start = Instant::now();
    let mut printed = Printed::for_task();
    let outcome = wait_for_task(
        client,
        budget,
        spoken,
        || start.elapsed(),
        &mut printed,
        &mut output,
    );
    printed.print_new(client, &mut output);
    report_end(client, &mut output);
    outcome
}

/// A spoken task, before the brain says what it heard.
#[derive(Debug, Clone, Copy)]
struct Spoken {
    /// The brain may refuse the memory sent before the recording
    /// (`bad_event`); that one refusal does not end the wait.
    memory_refusal_forgiven: bool,
}

impl Spoken {
    /// An error before the recording became a task: does it end the wait?
    fn ends_wait(&mut self, code: &str) -> bool {
        if code == "bad_event" && !self.memory_refusal_forgiven {
            self.memory_refusal_forgiven = true;
            return false;
        }
        true
    }
}

/// Brain errors that refuse the request itself: the model has no key, or
/// a scripted demo model was asked to act outside dry run.
const REFUSED_REQUEST: [&str; 2] = ["missing_key", "dry_run_only"];

/// The client's `wait_for_task`, and for speech also: the first update says
/// what the brain heard, and an error before it ends the wait, as the
/// recording did not become a task (no speech, a missing key, busy). For
/// typed text only an error that refuses the request itself ends it (as
/// Freefall's runner does): no task will ever come; others are logged.
fn wait_for_task<T: Transport>(
    client: &mut Client<T>,
    budget: Duration,
    mut spoken: Option<Spoken>,
    mut elapsed: impl FnMut() -> Duration,
    printed: &mut Printed,
    output: &mut impl FnMut(String),
) -> Result<(), String> {
    let mut frames = FrameClock::new(Duration::from_secs(1));
    frames.tried(Duration::ZERO);
    let mut ran = client.results.len();
    let mut heard = false;
    loop {
        printed.print_new(client, output);
        let remaining = budget.saturating_sub(elapsed());
        if remaining.is_zero() {
            return Err(TIMED_OUT.into());
        }
        client.poll_user()?;
        if client.stopped() {
            return Ok(());
        }
        let event = client.pump(remaining.min(Duration::from_millis(100)))?;
        if acted_since(client, &mut ran) {
            frames.acted(elapsed());
        }
        if client.stopped() {
            return Ok(());
        }
        match event {
            Some(BrainEvent::Error(e))
                if !heard && spoken.as_mut().is_some_and(|s| s.ends_wait(&e.code)) =>
            {
                return Err(e.message);
            }
            Some(BrainEvent::Error(e)) if REFUSED_REQUEST.contains(&e.code.as_str()) => {
                return Err(e.message);
            }
            Some(BrainEvent::TaskUpdated(task)) => {
                if !heard && spoken.is_some() {
                    output(format!("heard: {}", task.title));
                }
                heard = true;
                match task.state.as_str() {
                    "done" => return Ok(()),
                    "stopped" => return Err("task stopped".into()),
                    _ => {}
                }
            }
            _ => {}
        }
        let now = elapsed();
        if now >= budget {
            return Err(TIMED_OUT.into());
        }
        if frames.due(now) {
            client.capture_once()?;
            frames.tried(elapsed());
        }
    }
}

/// Whether commands ran since `ran` results: those after a `wait` run in a
/// later pump than the one that brought them. Moves `ran` up to now.
fn acted_since<T: Transport>(client: &Client<T>, ran: &mut usize) -> bool {
    let now = client.results.len();
    std::mem::replace(ran, now) < now
}

/// Stay the brain's app, as Freefall's Mac app does, until `keep_going`
/// says stop, the user presses Esc twice or the brain closes the session:
/// answer what the brain sends (tasks and commands other agents start
/// through Freefall's MCP server) and send a fresh frame every
/// `frame_every`, so what they observe is current. What happens is printed
/// as it happens, since a session can run for hours.
pub fn stay_connected<T: Transport>(
    client: &mut Client<T>,
    frame_every: Duration,
    keep_going: impl FnMut() -> bool,
    mut output: impl FnMut(String),
) -> Result<(), String> {
    let mut printed = Printed {
        with_log: true,
        with_commands: std::env::var_os(TRACE_ENV).is_some(),
        ..Printed::default()
    };
    let outcome = answer_while(client, frame_every, keep_going, &mut printed, &mut output);
    printed.print_new(client, &mut output);
    report_end(client, &mut output);
    match outcome {
        Err(e) => match closed_by_brain(&e) {
            Some(line) => {
                output(line);
                Ok(())
            }
            None => Err(e),
        },
        ok => ok,
    }
}

/// The line for an app session the brain ended; None for any other error.
/// The brain's own reason is left out: it may be any program's text.
fn closed_by_brain(error: &str) -> Option<String> {
    let rest = error.strip_prefix(BRAIN_CLOSED)?;
    (rest.is_empty() || rest.starts_with(": ")).then(|| format!("the {BRAIN_CLOSED}"))
}

/// How the client reports the brain ending the connection.
const BRAIN_CLOSED: &str = "brain closed the session";
/// An app session ends after this long without a frame: the target app's
/// windows are gone, or capture stopped for safety.
const NO_FRAME_FOR: Duration = Duration::from_secs(30);

fn answer_while<T: Transport>(
    client: &mut Client<T>,
    frame_every: Duration,
    mut keep_going: impl FnMut() -> bool,
    printed: &mut Printed,
    output: &mut impl FnMut(String),
) -> Result<(), String> {
    let start = Instant::now();
    let mut frames = FrameClock::new(frame_every);
    frames.tried(Duration::ZERO);
    let mut ran = client.results.len();
    let mut last_frame = Instant::now();
    let mut last_error: Option<String> = None;
    while keep_going() {
        client.poll_user()?;
        if client.stopped() {
            return Ok(());
        }
        client.pump(Duration::from_millis(100))?;
        if acted_since(client, &mut ran) {
            frames.acted(start.elapsed());
        }
        printed.print_new(client, output);
        if client.stopped() {
            return Ok(());
        }
        if !frames.due(start.elapsed()) {
            continue;
        }
        frames.tried(start.elapsed());
        // A failed grab (a monitor change, a locked screen) is passing:
        // said once, then tried again.
        match client.capture_once() {
            Ok(true) => {
                last_frame = Instant::now();
                last_error = None;
            }
            Ok(false) => {}
            Err(e) if last_error.as_ref() != Some(&e) => {
                output(format!("no frame: {e}"));
                last_error = Some(e);
            }
            Err(_) => {}
        }
        if last_frame.elapsed() >= NO_FRAME_FOR {
            return Err(format!(
                "no frame for {} s: the shared app's windows are gone, or capture stopped",
                NO_FRAME_FOR.as_secs()
            ));
        }
    }
    Ok(())
}

/// How many of the client's results, sayings and log lines are printed.
#[derive(Default)]
struct Printed {
    results: usize,
    said: usize,
    log: usize,
    received: usize,
    /// When the latest printed result finished, in the client's seconds.
    last_finished: f64,
    with_log: bool,
    with_commands: bool,
    /// Traced commands keep their typed text. Only in a task, one request
    /// long: a session runs for hours and other agents' typing goes through it.
    with_typed_text: bool,
    /// Each result with its step's time. Only in a task, one request long:
    /// a session's first step after an idle hour did not wait on the brain.
    with_step_times: bool,
}

/// A `type` line with its text left out, its length kept; any other line as is.
fn without_typed_text(line: &str) -> String {
    let Some(text_at) = line.find('"').filter(|_| line.starts_with("type")) else {
        return line.to_string();
    };
    let chars = line[text_at..].trim_matches('"').chars().count();
    format!("{}\"...\" ({chars} characters)", &line[..text_at])
}

/// `GLIDE_TRACE=1` also prints each command the brain sent, before its result.
const TRACE_ENV: &str = "GLIDE_TRACE";

impl Printed {
    fn for_task() -> Self {
        Self {
            with_commands: std::env::var_os(TRACE_ENV).is_some(),
            with_typed_text: true,
            with_step_times: true,
            ..Self::default()
        }
    }

    fn print_new<T: Transport>(&mut self, client: &Client<T>, output: &mut impl FnMut(String)) {
        for command in &client.received[self.received..] {
            if self.with_commands {
                let line = if self.with_typed_text {
                    command.line.clone()
                } else {
                    without_typed_text(&command.line)
                };
                output(format!("{}: {line}", command.cmd_id));
            }
            if let Some(summary) = done_summary(&command.line) {
                output(format!("done: {summary}"));
            }
        }
        for result in &client.results[self.results..] {
            let error = result.error.as_deref().unwrap_or_default();
            let step = self.step_time(&client.received, result);
            output(format!("{} ok={} {error}{step}", result.cmd_id, result.ok));
        }
        for said in &client.said[self.said..] {
            // One line: the tray reads a reply from a single "say:" line.
            let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
            output(format!("say: {said}"));
        }
        if self.with_log {
            for line in &client.log[self.log..] {
                output(line.clone());
            }
        }
        self.results = client.results.len();
        self.said = client.said.len();
        self.log = client.log.len();
        self.received = client.received.len();
    }

    /// The step that ended in `result`, as its line ends; empty outside a task.
    fn step_time(&mut self, received: &[Received], result: &CommandResult) -> String {
        let previous = std::mem::replace(&mut self.last_finished, result.at);
        if !self.with_step_times {
            return String::new();
        }
        let arrived = arrival(received, &result.cmd_id).unwrap_or(previous);
        StepTime::of(arrived, result.at, previous).to_string()
    }
}

/// When the brain's command `cmd_id` arrived; the latest, should an id repeat.
fn arrival(received: &[Received], cmd_id: &str) -> Option<f64> {
    received
        .iter()
        .rev()
        .find(|c| c.cmd_id == cmd_id)
        .map(|c| c.at)
}

/// Where one step's time went: waiting for the brain to send it (its
/// model, its checks, a frame to see the last step by), then running here.
#[derive(Debug, PartialEq)]
struct StepTime {
    brain: f64,
    here: f64,
}

impl StepTime {
    /// A command that `arrived` and `finished` (the client's seconds),
    /// after the step before it finished at `previous`. One sent in a batch
    /// arrived before then: it waited on that step, not on the brain.
    fn of(arrived: f64, finished: f64, previous: f64) -> Self {
        let began = arrived.max(previous);
        Self {
            brain: (arrived - previous).max(0.0),
            here: (finished - began).max(0.0),
        }
    }
}

impl std::fmt::Display for StepTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, " (brain {:.1} s, here {:.1} s)", self.brain, self.here)
    }
}

/// What the brain said it did, from a received `done "summary"` line: for
/// a question, the answer. The client runs `done` without showing it.
fn done_summary(line: &str) -> Option<&str> {
    let quoted = line.trim().strip_prefix("done ")?.trim();
    let text = quoted.strip_prefix('"')?.strip_suffix('"')?;
    (!text.trim().is_empty()).then_some(text)
}

/// A stop by the user, and the keys let go.
fn report_end<T: Transport>(client: &mut Client<T>, output: &mut impl FnMut(String)) {
    let released = client.release_input();
    if client.stopped() {
        output("stopped: Esc pressed twice".into());
    }
    if !released.is_empty() {
        output(format!("released: {}", released.join(", ")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::ClientConfig;
    use freefall_client_core::fakes;
    use freefall_client_core::runner::FAKE_TARGET;
    use freefall_client_core::transport::{MemTransport, mem_pair};
    use serde_json::{Value, json};

    /// A started session on the fake backends, and the brain's end of it.
    fn session() -> (
        Client<Shared<MemTransport>>,
        Shared<MemTransport>,
        MemTransport,
    ) {
        let (transport, mut brain) = mem_pair();
        let connection = Shared::new(transport);
        let (backends, _) = fakes::backends(Some(FAKE_TARGET));
        let mut client = Client::new(ClientConfig::new("test"), connection.clone(), backends);
        let created = json!({"session": "s_1", "brain": "test"});
        brain
            .send_text(encode(ev::SESSION_CREATED, Some("s_1"), 0.0, 1, &created))
            .unwrap();
        client.start(Duration::from_secs(1)).unwrap();
        (client, connection, brain)
    }

    fn sent(brain: &mut MemTransport) -> Vec<Incoming> {
        let mut all = Vec::new();
        while let Ok(Some(message)) = brain.recv(Duration::from_millis(10)) {
            all.push(message);
        }
        all
    }

    fn brain_says(brain: &mut MemTransport, kind: &str, data: Value) {
        brain
            .send_text(encode(kind, Some("s_1"), 0.0, 9, &data))
            .unwrap();
    }

    #[test]
    fn staying_sends_fresh_frames_until_told_to_stop() {
        let (mut client, _connection, mut brain) = session();
        sent(&mut brain);
        let mut turns = 0;
        let keep_going = || {
            turns += 1;
            turns <= 3
        };
        stay_connected(&mut client, Duration::ZERO, keep_going, |_| {}).unwrap();
        let frames = sent(&mut brain)
            .iter()
            .filter(|m| matches!(m, Incoming::Binary(_)))
            .count();
        assert_eq!(frames, 3);
    }

    #[test]
    fn staying_prints_each_result_as_it_comes() {
        let (mut client, _connection, mut brain) = session();
        client.capture_once().unwrap();
        brain_says(
            &mut brain,
            ev::COMMANDS,
            json!({"frame_seq": 1, "cmds": [{"cmd_id": "c1", "line": "click 10 20"}]}),
        );
        let mut lines = Vec::new();
        let mut turns = 0;
        let keep_going = || {
            turns += 1;
            turns <= 2
        };
        stay_connected(&mut client, Duration::from_secs(60), keep_going, |line| {
            lines.push(line)
        })
        .unwrap();
        assert_eq!(lines.iter().filter(|l| l.starts_with("c1 ok=")).count(), 1);
        assert!(!lines.iter().any(|l| l.contains("(brain ")), "{lines:?}");
    }

    #[test]
    fn a_close_with_a_reason_ends_the_app_session_too_unquoted() {
        assert_eq!(
            closed_by_brain("brain closed the session: brain stopping").as_deref(),
            Some("the brain closed the session")
        );
        assert_eq!(
            closed_by_brain("brain closed the session").as_deref(),
            Some("the brain closed the session")
        );
        assert_eq!(closed_by_brain("brain closed the sessions"), None);
        assert_eq!(closed_by_brain("connection aborted"), None);
    }

    #[test]
    fn staying_ends_when_the_brain_closes() {
        let (mut client, _connection, brain) = session();
        drop(brain);
        let mut lines = Vec::new();
        let outcome = stay_connected(
            &mut client,
            Duration::from_secs(60),
            || true,
            |line| lines.push(line),
        );
        assert_eq!(outcome, Ok(()));
        assert_eq!(
            lines.last().map(String::as_str),
            Some("the brain closed the session")
        );
    }

    #[test]
    fn one_refused_memory_does_not_end_a_spoken_task() {
        let mut after_memory = Spoken {
            memory_refusal_forgiven: false,
        };
        assert!(!after_memory.ends_wait("bad_event"));
        assert!(after_memory.ends_wait("bad_event"));
        let mut without_memory = Spoken {
            memory_refusal_forgiven: true,
        };
        assert!(without_memory.ends_wait("bad_event"));
        assert!(without_memory.ends_wait("audio"));
    }

    #[test]
    fn the_memory_goes_to_the_session_capped_at_what_the_brain_takes() {
        let (_client, mut connection, mut brain) = session();
        sent(&mut brain);
        let long = "x".repeat(MEMORY_CHARS + 50);
        send_memory(&mut connection, "s_1", 2.0, &long).unwrap();
        let messages = sent(&mut brain);
        let Some(Incoming::Text(memory)) = messages.last() else {
            panic!("no memory: {messages:?}");
        };
        let memory: Value = serde_json::from_str(memory).unwrap();
        assert_eq!(memory["type"], "memory.set");
        assert_eq!(memory["session"], "s_1");
        assert_eq!(memory["data"]["text"].as_str().unwrap().len(), MEMORY_CHARS);
    }

    #[test]
    fn the_recording_goes_out_in_pieces_then_its_end() {
        let (_client, mut connection, mut brain) = session();
        sent(&mut brain);
        let pcm = vec![7u8; PIECE + 10];
        send_speech(&mut connection, "s_1", 1.5, &pcm).unwrap();
        let messages = sent(&mut brain);
        let audio: Vec<_> = messages
            .iter()
            .filter_map(|m| match m {
                Incoming::Binary(frame) => Some(media::decode(frame).unwrap()),
                _ => None,
            })
            .map(|(kind, ts, seq, payload)| (kind, ts, seq, payload.len()))
            .collect();
        assert_eq!(
            audio,
            [
                (MediaKind::AudioIn, 1.5, 0, PIECE),
                (MediaKind::AudioIn, 1.5, 1, 10)
            ]
        );
        let Some(Incoming::Text(end)) = messages.last() else {
            panic!("no end: {messages:?}");
        };
        let end: Value = serde_json::from_str(end).unwrap();
        assert_eq!(end["type"], "input.audio.end");
        assert_eq!(end["session"], "s_1");
    }

    #[test]
    fn what_the_brain_heard_comes_first_then_the_task_ends() {
        let (mut client, mut connection, mut brain) = session();
        brain_says(
            &mut brain,
            ev::TASK_UPDATED,
            json!({"task_id": 1, "state": "running", "title": "open notepad"}),
        );
        brain_says(
            &mut brain,
            ev::TASK_UPDATED,
            json!({"task_id": 1, "state": "done", "title": "open notepad"}),
        );
        let mut lines = Vec::new();
        let outcome = run_task(
            &mut client,
            &mut connection,
            "s_1",
            Ask::Speech(&[0; 4]),
            Duration::from_secs(5),
            |l| lines.push(l),
        );
        assert_eq!(outcome, Ok(()));
        assert_eq!(
            lines.first().map(String::as_str),
            Some("heard: open notepad")
        );
    }

    #[test]
    fn the_done_summary_is_shown_as_the_answer() {
        assert_eq!(
            done_summary(r#"done "The device name is PC-7.""#),
            Some("The device name is PC-7.")
        );
        assert_eq!(done_summary(r#"say "hi""#), None);
        assert_eq!(done_summary(r#"done """#), None);
    }

    #[test]
    fn a_step_waits_on_the_brain_then_runs_here() {
        let step = StepTime::of(3.0, 3.5, 1.0);
        assert_eq!(
            step,
            StepTime {
                brain: 2.0,
                here: 0.5
            }
        );
    }

    #[test]
    fn a_step_sent_in_a_batch_waited_on_the_step_before_not_the_brain() {
        let step = StepTime::of(3.0, 4.5, 4.0);
        assert_eq!(
            step,
            StepTime {
                brain: 0.0,
                here: 0.5
            }
        );
    }

    #[test]
    fn a_step_line_ends_with_its_time() {
        let step = StepTime::of(0.0, 0.26, 0.0).to_string();
        assert_eq!(step, " (brain 0.0 s, here 0.3 s)");
    }

    #[test]
    fn a_typed_task_is_sent_as_text_and_echoes_nothing() {
        let (mut client, mut connection, mut brain) = session();
        sent(&mut brain);
        brain_says(
            &mut brain,
            ev::TASK_UPDATED,
            json!({"task_id": 1, "state": "done", "title": "open notepad"}),
        );
        let mut lines = Vec::new();
        let outcome = run_task(
            &mut client,
            &mut connection,
            "s_1",
            Ask::Text("open notepad"),
            Duration::from_secs(5),
            |l| lines.push(l),
        );
        assert_eq!(outcome, Ok(()));
        assert!(lines.iter().all(|l| !l.starts_with("heard:")), "{lines:?}");
    }

    #[test]
    fn a_typed_task_waits_past_an_early_error_as_the_client_does() {
        let (mut client, mut connection, mut brain) = session();
        brain_says(
            &mut brain,
            "error",
            json!({"code": "frame", "message": "late frame"}),
        );
        brain_says(
            &mut brain,
            ev::TASK_UPDATED,
            json!({"task_id": 1, "state": "done", "title": "open notepad"}),
        );
        let outcome = run_task(
            &mut client,
            &mut connection,
            "s_1",
            Ask::Text("open notepad"),
            Duration::from_secs(5),
            |_| {},
        );
        assert_eq!(outcome, Ok(()));
    }

    #[test]
    fn a_typed_task_the_brain_refuses_ends_with_its_words() {
        let (mut client, mut connection, mut brain) = session();
        brain_says(
            &mut brain,
            "error",
            json!({"code": "dry_run_only", "message": "The demo model only runs in dry run."}),
        );
        let outcome = run_task(
            &mut client,
            &mut connection,
            "s_1",
            Ask::Text("open notepad"),
            Duration::from_secs(5),
            |_| {},
        );
        assert_eq!(outcome, Err("The demo model only runs in dry run.".into()));
    }

    #[test]
    fn a_refusal_after_a_task_update_still_ends_the_wait() {
        let (mut client, mut connection, mut brain) = session();
        brain_says(
            &mut brain,
            ev::TASK_UPDATED,
            json!({"task_id": 1, "state": "pending", "title": "open notepad"}),
        );
        brain_says(
            &mut brain,
            "error",
            json!({"code": "dry_run_only", "message": "The demo model only runs in dry run."}),
        );
        let outcome = run_task(
            &mut client,
            &mut connection,
            "s_1",
            Ask::Text("open notepad"),
            Duration::from_secs(5),
            |_| {},
        );
        assert_eq!(outcome, Err("The demo model only runs in dry run.".into()));
    }

    #[test]
    fn a_missing_key_ends_the_wait_too() {
        let (mut client, mut connection, mut brain) = session();
        brain_says(
            &mut brain,
            "error",
            json!({"code": "missing_key", "message": "No key for the model"}),
        );
        let outcome = run_task(
            &mut client,
            &mut connection,
            "s_1",
            Ask::Speech(&[0; 4]),
            Duration::from_secs(5),
            |_| {},
        );
        assert_eq!(outcome, Err("No key for the model".into()));
    }

    #[test]
    fn no_speech_ends_the_wait_with_the_brains_words() {
        let (mut client, mut connection, mut brain) = session();
        brain_says(
            &mut brain,
            "error",
            json!({"code": "audio", "message": "No speech heard"}),
        );
        let outcome = run_task(
            &mut client,
            &mut connection,
            "s_1",
            Ask::Speech(&[0; 4]),
            Duration::from_secs(5),
            |_| {},
        );
        assert_eq!(outcome, Err("No speech heard".into()));
    }

    #[test]
    fn a_traced_session_leaves_typed_text_out() {
        assert_eq!(
            without_typed_text(r#"type #3 "bread""#),
            r#"type #3 "..." (5 characters)"#
        );
        assert_eq!(
            without_typed_text(r#"type "hi""#),
            r#"type "..." (2 characters)"#
        );
        assert_eq!(without_typed_text("click 258 98"), "click 258 98");
    }
}
