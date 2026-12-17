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

use crate::brain::announced_port;
use crate::run_brain::{announce_file, find_python, no_python_message, python_candidates};

const NO_BRAIN: &str = "glide mcp: no glide brain is running, so Freefall's MCP server \
     sees the screen itself, in dry-run only. Start glide (the tray), then restart this.";

pub fn run(python: Option<PathBuf>) -> i32 {
    let Some(python) = python.or_else(|| find_python(&python_candidates(), |path| path.is_file()))
    else {
        eprintln!("{}", no_python_message());
        return 1;
    };
    let port = announced_port(&announce_file()).filter(|port| is_listening(*port));
    if port.is_none() {
        eprintln!("{NO_BRAIN}");
    }
    // stdin and stdout are the MCP connection: the server inherits both.
    match mcp_server(&python, port).status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            eprintln!("cannot start Freefall's MCP server: {e}");
            1
        }
    }
}

/// An announced brain that was killed leaves its file behind: only a port
/// something still listens on counts.
fn is_listening(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok()
}

/// `python -I -B -m freefall.cli mcp`, pointed at the brain on `port`.
fn mcp_server(python: &Path, port: Option<u16>) -> Command {
    let mut command = Command::new(python);
    command.args(["-I", "-B", "-m", "freefall.cli", "mcp"]);
    if let Some(port) = port {
        command.env("FREEFALL_PORT", port.to_string());
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn the_server_is_pointed_at_glides_brain() {
        let command = mcp_server(Path::new("python.exe"), Some(5123));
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

    #[test]
    fn without_a_brain_the_port_is_left_alone() {
        let command = mcp_server(Path::new("python.exe"), None);
        assert_eq!(command.get_envs().count(), 0);
    }
}
