//! `glide live`: talk with a Live model that sees the screen, through the
//! tray's brain. Freefall marks Live mode as a preview, and so does glide.

use crate::brain::{GLIDE_PORT, announced_port};
use crate::cli::LIVE_USAGE;
use crate::run_brain::announce_file;
use crate::session::options::{self, TaskOptions};

/// What `glide live` was asked: the session's options and the Live choice.
pub struct LiveRequest {
    pub options: TaskOptions,
    pub model: Option<String>,
    pub headphones: bool,
    /// `--wav FILE`: say this recording instead of using the microphone.
    pub wav: Option<std::path::PathBuf>,
}

pub fn run(args: &[String]) -> i32 {
    match parse(args, &tray_brain()).and_then(|request| converse(&request)) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

/// The tray's brain, where `glide live` connects unless told otherwise.
fn tray_brain() -> String {
    let port = announced_port(&announce_file()).unwrap_or(GLIDE_PORT);
    format!("ws://127.0.0.1:{port}/v1/session")
}

/// `--model` and `--headphones` are Live's own; the rest are the client's.
pub fn parse(args: &[String], tray_brain: &str) -> Result<LiveRequest, String> {
    let mut model = None;
    let mut headphones = false;
    let mut wav = None;
    let mut client = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--model" => {
                let spec = words.next().ok_or("--model needs a value")?;
                model = Some(spec.clone());
            }
            "--headphones" => headphones = true,
            "--wav" => {
                let file = words.next().ok_or("--wav needs a file")?;
                wav = Some(std::path::PathBuf::from(file));
            }
            "--text" | "--seconds" | "--fake" => {
                return Err(format!("glide live takes no {word}\n{LIVE_USAGE}"));
            }
            "--help" | "-h" => return Err(LIVE_USAGE.into()),
            _ => client.push(word.clone()),
        }
    }
    if !client.iter().any(|word| word == "--brain") {
        client.extend(["--brain".to_string(), tray_brain.to_string()]);
    }
    let options = options::parse(&client).map_err(|e| format!("{e}\n{LIVE_USAGE}"))?;
    Ok(LiveRequest {
        options,
        model,
        headphones,
        wav,
    })
}

#[cfg(windows)]
fn converse(request: &LiveRequest) -> Result<(), String> {
    use crate::session::live::LiveChoice;
    eprintln!(
        "Live mode (preview): your voice and the screen stream to the Live model until it ends."
    );
    if !request.headphones {
        eprintln!(
            "On speakers glide does not listen while it speaks; with headphones, add --headphones to talk over it."
        );
    }
    let speech = request
        .wav
        .as_deref()
        .map(|file| {
            let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
            crate::voice::Recording::from_wav(&bytes).map(|r| r.pcm().to_vec())
        })
        .transpose()?;
    let choice = LiveChoice {
        model: request.model.clone(),
        headphones: request.headphones,
        speech,
    };
    crate::session::desktop::live(
        &request.options,
        &choice,
        |line| println!("{line}"),
        |line| println!("{}", crate::timed(&line)),
    )
}

#[cfg(not(windows))]
fn converse(_: &LiveRequest) -> Result<(), String> {
    Err("glide live runs on Windows only".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::protocol::Mode;

    const TRAY: &str = "ws://127.0.0.1:8771/v1/session";

    fn words(all: &[&str]) -> Vec<String> {
        all.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn the_tray_brain_unless_another_is_named() {
        let plain = parse(&[], TRAY).unwrap();
        assert_eq!(plain.options.client.brain, TRAY);
        assert_eq!(plain.model, None);
        assert!(!plain.headphones);
        let other = parse(&words(&["--brain", "ws://127.0.0.1:9000/v1/session"]), TRAY).unwrap();
        assert_eq!(other.options.client.brain, "ws://127.0.0.1:9000/v1/session");
    }

    #[test]
    fn lives_own_options_and_drive() {
        let asked = parse(
            &words(&[
                "--model",
                "gemini-live:gemini-4-live",
                "--headphones",
                "--mode",
                "drive",
                "--drive-consent",
            ]),
            TRAY,
        )
        .unwrap();
        assert_eq!(asked.model.as_deref(), Some("gemini-live:gemini-4-live"));
        assert!(asked.headphones);
        assert_eq!(asked.options.client.mode, Mode::Drive);
        assert!(asked.options.drive_consent);
    }

    #[test]
    fn no_task_and_no_drive_without_consent() {
        assert!(parse(&words(&["--text", "hi"]), TRAY).is_err());
        assert!(parse(&words(&["--mode", "drive"]), TRAY).is_err());
        assert!(parse(&words(&["--model"]), TRAY).is_err());
    }
}
