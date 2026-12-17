//! `glide mcp`: Freefall's MCP server, bundled with the brain, for Claude
//! Code and other agents:
//!
//! ```text
//! claude mcp add glide -- "C:\Program Files\glide\glide.exe" mcp
//! ```
//!
//! It speaks MCP over stdio and works through the brain glide runs, and so
//! through the app session (`glide app`) connected to it. With no glide
//! brain running, Freefall's server falls back to its own screen capture,
//! in dry-run only.

use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[cfg(windows)]
use crate::brain::ProcessGroup;
use crate::brain::{GLIDE_PORT, announced_port};
use crate::run_brain::{announce_file, find_python, no_python_message, python_candidates};

const NO_BRAIN: &str = "glide mcp: glide's brain is not running yet. Until it is, Freefall's \
     MCP server sees the screen itself, in dry-run only. Start glide (the tray).";

pub fn run(python: Option<PathBuf>) -> i32 {
    let Some(python) = python.or_else(|| find_python(&python_candidates(), |path| path.is_file()))
    else {
        eprintln!("{}", no_python_message());
        return 1;
    };
    // Glide's brain, never another Freefall brain: with none running yet,
    // glide's own port, where the tray's brain will listen when it starts.
    let announced = announced_port(&announce_file()).filter(|port| is_listening(*port));
    if announced.is_none() {
        eprintln!("{NO_BRAIN}");
    }
    match serve(mcp_server(&python, announced.unwrap_or(GLIDE_PORT))) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("cannot start Freefall's MCP server: {e}");
            1
        }
    }
}

/// Run the server until it ends; it ends with glide too, however glide
/// ends. stdin and stdout are the MCP connection: the server inherits both.
fn serve(mut command: Command) -> std::io::Result<i32> {
    let mut child = command.spawn()?;
    #[cfg(windows)]
    let _group = {
        let group = ProcessGroup::new()?;
        if let Err(e) = group.add(&child) {
            let _ = child.kill();
            return Err(e);
        }
        group
    };
    Ok(child.wait()?.code().unwrap_or(1))
}

/// An announced brain that was killed leaves its file behind: only a port
/// something still listens on counts.
fn is_listening(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok()
}

/// `python -I -B -m freefall.cli mcp`, pointed at the brain on `port`.
fn mcp_server(python: &Path, port: u16) -> Command {
    let mut command = Command::new(python);
    command
        .args(["-I", "-B", "-m", "freefall.cli", "mcp"])
        .env("FREEFALL_PORT", port.to_string());
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn the_server_is_pointed_at_glides_brain() {
        let command = mcp_server(Path::new("python.exe"), 5123);
        let arguments: Vec<_> = command.get_args().collect();
        assert_eq!(arguments, ["-I", "-B", "-m", "freefall.cli", "mcp"]);
        let port = command
            .get_envs()
            .find(|(name, _)| *name == OsStr::new("FREEFALL_PORT"))
            .and_then(|(_, value)| value);
        assert_eq!(port, Some(OsStr::new("5123")));
    }

    #[test]
    fn only_a_port_in_use_is_a_running_brain() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(is_listening(port));
        drop(listener);
        assert!(!is_listening(port));
    }
}
