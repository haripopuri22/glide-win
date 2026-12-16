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
    let options = freefall_client_core::runner::parse_args(client)?;
    if options.text.is_some() {
        return Err("glide talk takes speech, not --text".into());
    }
    let recording = match speech {
        Speech::Wav(path) => read_wav(path)?,
        Speech::Record { seconds } => record(*seconds)?,
    };
    if recording.ran_too_long() {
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
fn send(options: &freefall_client_core::runner::Args, recording: &Recording) -> Result<(), String> {
    crate::voice::talk::run(options, recording.pcm(), |line| println!("{line}"))
}

#[cfg(not(windows))]
fn record(_: u64) -> Result<Recording, String> {
    Err("the microphone is read on Windows only".into())
}

#[cfg(not(windows))]
fn send(_: &freefall_client_core::runner::Args, _: &Recording) -> Result<(), String> {
    Err("spoken tasks run on Windows only".into())
}
