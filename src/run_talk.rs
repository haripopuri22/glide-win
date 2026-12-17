//! `glide talk`: a spoken task. The speech comes from a WAV file or a few
//! seconds of the microphone; the brain transcribes it and runs it.

use std::path::{Path, PathBuf};

use crate::voice::Recording;

#[derive(Debug, Clone, PartialEq)]
pub enum Speech {
    Wav(PathBuf),
    Record { seconds: u64 },
}

/// `client` holds the Freefall client's options (`--brain`, `--mode`, ...).
pub fn run(speech: &Speech, client: &[String]) -> i32 {
    match talk(speech, client) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

fn talk(speech: &Speech, client: &[String]) -> Result<(), String> {
    let options = crate::session::options::parse(client)?;
    let client = &options.client;
    if client.text.is_some() {
        return Err("glide talk takes speech, not --text".into());
    }
    if client.fake {
        return Err("glide talk runs on this computer only, not with --fake".into());
    }
    // As the client: never submit a task it would abandon at once.
    if client.seconds == 0 {
        return Err("--seconds must give the task some time".into());
    }
    let recording = match speech {
        Speech::Wav(path) => read_wav(path)?,
        // The microphone may hand over a few milliseconds past the limit:
        // the recording keeps the first 120 s, which is what was asked.
        Speech::Record { seconds } => record(*seconds)?,
    };
    if recording.ran_too_long() && matches!(speech, Speech::Wav(_)) {
        return Err("that is longer than the brain transcribes at a time (120 s)".into());
    }
    send(&options, &recording)
}

fn read_wav(path: &Path) -> Result<Recording, String> {
    let wav = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Recording::from_wav(&wav)
}

#[cfg(windows)]
fn record(seconds: u64) -> Result<Recording, String> {
    crate::mic_test::record(std::time::Duration::from_secs(seconds))
}

#[cfg(windows)]
fn send(
    options: &crate::session::options::TaskOptions,
    recording: &Recording,
) -> Result<(), String> {
    let ask = crate::session::Ask::Speech(recording.pcm());
    crate::session::desktop::run(options, ask, |line| println!("{}", crate::timed(&line)))
}

#[cfg(not(windows))]
fn record(_: u64) -> Result<Recording, String> {
    Err("the microphone is read on Windows only".into())
}

#[cfg(not(windows))]
fn send(_: &crate::session::options::TaskOptions, _: &Recording) -> Result<(), String> {
    Err("spoken tasks run on Windows only".into())
}
