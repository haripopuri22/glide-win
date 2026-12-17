//! `glide app`: glide stays connected as the brain's app, the way Freefall's
//! Mac app does, so other agents (Claude Code through Freefall's MCP
//! server) can see the screen and run tasks and commands through it, in the
//! mode and scope given here. It ends on Esc twice or when the brain closes.

use freefall_client_core::runner::{self, Args};

use crate::cli::APP_USAGE;

/// `client` holds the Freefall client's options (`--brain`, `--mode`, ...).
pub fn run(client: &[String]) -> i32 {
    match options(client).and_then(|options| stay(&options)) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

fn options(client: &[String]) -> Result<Args, String> {
    let options = runner::parse_args(client).map_err(|_| APP_USAGE.to_string())?;
    if options.text.is_some() {
        return Err("glide app takes no task: other agents send them".into());
    }
    if options.fake {
        return Err("glide app runs on this computer only, not with --fake".into());
    }
    Ok(options)
}

#[cfg(windows)]
fn stay(options: &Args) -> Result<(), String> {
    crate::session::desktop::stay(options, |line| println!("{line}"))
}

#[cfg(not(windows))]
fn stay(_: &Args) -> Result<(), String> {
    Err("glide app runs on Windows only".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(all: &[&str]) -> Vec<String> {
        all.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn takes_the_clients_options_but_no_task() {
        let given = options(&words(&["--mode", "guide", "--private", "notepad"])).unwrap();
        assert_eq!(given.private.as_deref(), Some("notepad"));
        assert!(options(&words(&["--text", "hi"])).is_err());
        assert!(options(&words(&["--fake"])).is_err());
        assert_eq!(options(&words(&["--loud"])), Err(APP_USAGE.to_string()));
    }
}
