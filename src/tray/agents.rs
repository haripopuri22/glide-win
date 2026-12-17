//! The app session the tray keeps connected while other agents may work
//! through glide: a `glide app` child process (dry-run, full screen; agents
//! change the mode through Freefall's tools), its output in
//! `logs\agents.log`. It ends on Esc twice, when its frames stop, or when
//! the brain ends; the tray stops it by a kill.

use std::fs::{self, File};
use std::io;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};

pub struct AgentSession {
    child: Child,
}

impl AgentSession {
    pub fn start(brain_url: &str) -> io::Result<Self> {
        let log = log_file();
        if let Some(folder) = log.parent() {
            fs::create_dir_all(folder)?;
        }
        let output = File::create(&log)?;
        let errors = output.try_clone()?;
        let mut command = Command::new(super::glide_exe());
        command
            .args(arguments(brain_url))
            .stdin(Stdio::null())
            .stdout(output)
            .stderr(errors);
        without_console_window(&mut command);
        Ok(Self {
            child: command.spawn()?,
        })
    }

    /// How it ended, once it has.
    pub fn ended(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }
}

impl Drop for AgentSession {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn arguments(brain_url: &str) -> [String; 5] {
    ["app", "--brain", brain_url, "--mode", "dry-run"].map(String::from)
}

/// `%LOCALAPPDATA%\glide\logs\agents.log`.
pub fn log_file() -> PathBuf {
    crate::data_folder().join("logs").join("agents.log")
}

fn without_console_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_starts_in_dry_run_against_the_brain() {
        assert_eq!(
            arguments("ws://127.0.0.1:5/v1/session"),
            [
                "app",
                "--brain",
                "ws://127.0.0.1:5/v1/session",
                "--mode",
                "dry-run"
            ]
        );
    }
}
