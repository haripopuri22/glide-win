//! `glide --brain URL --text TEXT ...`: a typed task, run in glide's own
//! session (the same one spoken tasks use). A `--fake` run, or a connection
//! check without `--text`, goes to Freefall's Windows client unchanged.

use freefall_client_core::protocol::Mode;
use freefall_client_core::runner::{self, Args};

use crate::session::options::{self, TaskOptions};

pub fn run(args: &[String]) -> i32 {
    match options::parse(args) {
        Ok(options) if is_typed_task(&options.client) => typed_task(&options),
        Ok(options) if options.client.mode == Mode::Drive => {
            eprintln!("drive mode needs a task: --text TEXT, or glide talk");
            2
        }
        Err(message) if options::asks_for_drive(args) => {
            eprintln!("{message}");
            2
        }
        // The client prints its own usage and errors.
        _ => freefall_windows::main(),
    }
}

fn is_typed_task(options: &Args) -> bool {
    options.text.is_some() && !options.fake && cfg!(windows)
}

#[cfg(windows)]
fn typed_task(options: &TaskOptions) -> i32 {
    let text = options.client.text.as_deref().unwrap_or_default();
    // As the client: never submit a task it would abandon at once.
    if options.client.seconds == 0 {
        eprintln!("--seconds must give the task some time");
        return 1;
    }
    let ask = crate::session::Ask::Text(text);
    runner::exit_code(crate::session::desktop::run(options, ask, |line| {
        println!("{}", crate::timed(&line))
    }))
}

#[cfg(not(windows))]
fn typed_task(_: &TaskOptions) -> i32 {
    freefall_windows::main()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(words: &[&str]) -> Args {
        runner::parse_args(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn only_a_real_typed_task_runs_in_glides_session() {
        assert_eq!(
            is_typed_task(&options(&["--text", "open notepad"])),
            cfg!(windows)
        );
        assert!(!is_typed_task(&options(&[
            "--text",
            "open notepad",
            "--fake"
        ])));
        assert!(!is_typed_task(&options(&[
            "--brain",
            "ws://127.0.0.1:1/v1/session"
        ])));
    }
}
