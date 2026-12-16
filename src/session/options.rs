//! A task's options: Freefall's client options, plus Drive mode, which glide
//! runs only with the user's consent (`--mode drive --drive-consent`).
//! Freefall's own parser refuses Drive in every case, so it never sees it.

use freefall_client_core::protocol::Mode;
use freefall_client_core::runner::{self, Args};

pub struct TaskOptions {
    pub client: Args,
    pub drive_consent: bool,
}

const CONSENT: &str = "--drive-consent";
/// Options of Freefall's client that take a value.
const WITH_VALUE: [&str; 5] = ["--brain", "--text", "--mode", "--private", "--seconds"];

pub const NEEDS_CONSENT: &str = "drive mode moves your mouse and types on your keyboard; \
     add --drive-consent to allow it for this task";

pub const NEEDS_APP: &str =
    "drive mode needs --private APP, so glide's keys and clicks reach only that app";

pub fn parse(args: &[String]) -> Result<TaskOptions, String> {
    let (rest, drive, drive_consent) = take_drive(args);
    let mut client = runner::parse_args(&rest)?;
    match (drive, drive_consent) {
        (true, false) => return Err(NEEDS_CONSENT.into()),
        (false, true) => return Err(format!("{CONSENT} goes with --mode drive")),
        (true, true) if client.fake => {
            return Err("drive mode runs on this computer only, not with --fake".into());
        }
        // Keys go to the window in front, which at the start is the terminal
        // glide runs in; Private mode refuses input outside the named app.
        (true, true) if client.private.is_none() => return Err(NEEDS_APP.into()),
        (true, true) => client.mode = Mode::Drive,
        (false, false) => {}
    }
    Ok(TaskOptions {
        client,
        drive_consent,
    })
}

/// Whether these options ask for Drive mode, rightly or not.
pub fn asks_for_drive(args: &[String]) -> bool {
    let (_, drive, drive_consent) = take_drive(args);
    drive || drive_consent
}

/// The options without Drive (`--mode drive` stands in as Background until
/// Freefall's parser has checked the rest), and whether Drive and consent
/// were given.
fn take_drive(args: &[String]) -> (Vec<String>, bool, bool) {
    let (mut rest, mut drive, mut consent) = (Vec::new(), false, false);
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == CONSENT {
            consent = true;
            continue;
        }
        rest.push(word.clone());
        if !WITH_VALUE.contains(&word.as_str()) {
            continue;
        }
        let Some(value) = words.next() else { break };
        // The last --mode wins, as in Freefall's parser.
        if word == "--mode" {
            drive = value == "drive";
        }
        if word == "--mode" && drive {
            rest.push("background".into());
        } else {
            rest.push(value.clone());
        }
    }
    (rest, drive, consent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(all: &[&str]) -> Vec<String> {
        all.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn drive_runs_only_with_consent() {
        let options = parse(&words(&[
            "--text",
            "hi",
            "--mode",
            "drive",
            CONSENT,
            "--private",
            "notepad",
        ]))
        .unwrap();
        assert_eq!(options.client.mode, Mode::Drive);
        assert!(options.drive_consent);
        let refused = parse(&words(&["--text", "hi", "--mode", "drive"]));
        assert_eq!(refused.err().as_deref(), Some(NEEDS_CONSENT));
    }

    #[test]
    fn drive_needs_one_app() {
        let refused = parse(&words(&["--text", "hi", "--mode", "drive", CONSENT]));
        assert_eq!(refused.err().as_deref(), Some(NEEDS_APP));
    }

    #[test]
    fn the_last_mode_wins() {
        let options = parse(&words(&[
            "--text", "hi", "--mode", "drive", "--mode", "dry-run",
        ]))
        .unwrap();
        assert_eq!(options.client.mode, Mode::DryRun);
        let options = parse(&words(&[
            "--text",
            "hi",
            "--mode",
            "dry-run",
            "--mode",
            "drive",
            CONSENT,
            "--private",
            "x",
        ]))
        .unwrap();
        assert_eq!(options.client.mode, Mode::Drive);
    }

    #[test]
    fn consent_alone_or_with_fake_is_refused() {
        assert!(parse(&words(&["--text", "hi", CONSENT])).is_err());
        assert!(parse(&words(&["--fake", "--mode", "drive", CONSENT])).is_err());
    }

    #[test]
    fn other_modes_pass_through_unchanged() {
        let options = parse(&words(&["--text", "hi", "--mode", "guide"])).unwrap();
        assert_eq!(options.client.mode, Mode::Guide);
        assert!(!options.drive_consent);
        assert!(parse(&words(&["--mode", "nonsense"])).is_err());
    }

    #[test]
    fn a_task_text_is_never_read_as_an_option() {
        let options = parse(&words(&["--text", CONSENT])).unwrap();
        assert_eq!(options.client.text.as_deref(), Some(CONSENT));
        assert!(!asks_for_drive(&words(&["--text", "--mode", "drive"])));
        assert!(asks_for_drive(&words(&["--mode", "drive"])));
    }
}
