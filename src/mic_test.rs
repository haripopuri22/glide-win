//! `glide mic`: record from the microphone for a few seconds and say what
//! it heard, to check the microphone before holding the talk keys.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::voice::Recording;

/// Below this peak the microphone is likely muted or not the one in use.
const QUIET: f32 = 0.01;

pub fn run(seconds: u64, out: Option<PathBuf>) -> i32 {
    match record(Duration::from_secs(seconds)) {
        Ok(recording) => {
            report(&recording);
            match out.map(|path| std::fs::write(&path, recording.to_wav()).map(|()| path)) {
                Some(Ok(path)) => println!("saved to {}", path.display()),
                Some(Err(e)) => {
                    eprintln!("cannot save the recording: {e}");
                    return 1;
                }
                None => {}
            }
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

fn report(recording: &Recording) {
    let peak = recording.peak();
    println!(
        "recorded {:.1} s, peak level {:.0}%",
        recording.duration().as_secs_f32(),
        peak * 100.0
    );
    if peak < QUIET {
        println!("that is near silence: check that the microphone is on and is Windows' default");
    }
}

#[cfg(windows)]
pub fn record(length: Duration) -> Result<Recording, String> {
    use crate::voice::Microphone;
    let recording = Arc::new(Mutex::new(Recording::new()));
    let sink = Arc::clone(&recording);
    let microphone = Microphone::start(move |pcm| {
        if let Ok(mut recording) = sink.lock() {
            recording.push(pcm);
        }
    })?;
    println!("recording {} s: say something", length.as_secs());
    std::thread::sleep(length);
    microphone.stop()?;
    Arc::try_unwrap(recording)
        .ok()
        .and_then(|recording| recording.into_inner().ok())
        .ok_or_else(|| "the recording is still in use".to_string())
}

#[cfg(not(windows))]
fn record(_: Duration) -> Result<Recording, String> {
    let _ = (Arc::new(Mutex::new(())), PathBuf::new());
    Err("the microphone is read on Windows only".into())
}
