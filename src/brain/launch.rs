use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use crate::model::BrainModels;

/// Where a brain serves app sessions: always this computer's loopback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Endpoint {
    pub port: u16,
}

impl Endpoint {
    pub fn socket_addr(&self) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, self.port))
    }

    /// What the client connects to.
    pub fn session_url(&self) -> String {
        format!("ws://{}/v1/session", self.socket_addr())
    }
}

/// A brain to start: the program, its arguments, where it will listen and
/// where its output goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Launch {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub endpoint: Endpoint,
    pub log_file: PathBuf,
}

impl Launch {
    /// `python -I -B -m freefall.cli serve` on the endpoint, as Freefall's
    /// own Windows package starts it. `-I` keeps user site-packages,
    /// PYTHONPATH and PYTHONUSERBASE from loading code into the brain; `-B`
    /// writes no bytecode next to the installed files.
    pub fn freefall_serve(
        python: &Path,
        endpoint: Endpoint,
        models: &BrainModels,
        log_file: &Path,
    ) -> Self {
        let host = Ipv4Addr::LOCALHOST.to_string();
        let port = endpoint.port.to_string();
        let arguments = [
            "-I",
            "-B",
            // Unbuffered: lines reach the log as printed (-I ignores
            // PYTHONUNBUFFERED); the tray copies a failed task's reasons.
            "-u",
            "-m",
            "freefall.cli",
            "serve",
            "--host",
            &host,
            "--port",
            &port,
        ];
        let mut arguments = arguments.map(String::from).to_vec();
        arguments.extend(models.arguments());
        Self {
            program: python.to_path_buf(),
            arguments,
            endpoint,
            log_file: log_file.to_path_buf(),
        }
    }
}

/// The Python that ships with the app: `brain\python\python.exe` next to it,
/// the layout of Freefall's Windows package.
pub fn bundled_python(app_dir: &Path) -> PathBuf {
    app_dir.join("brain").join("python").join("python.exe")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_url_is_on_loopback() {
        assert_eq!(
            Endpoint { port: 49152 }.session_url(),
            "ws://127.0.0.1:49152/v1/session"
        );
    }

    #[test]
    fn serve_runs_isolated_on_the_chosen_port() {
        let launch = Launch::freefall_serve(
            Path::new(r"C:\glide\brain\python\python.exe"),
            Endpoint { port: 50000 },
            &BrainModels {
                planner: Some("fake:demo".into()),
                decider: Some("local".into()),
            },
            Path::new(r"C:\logs\brain.log"),
        );
        assert_eq!(
            launch.arguments,
            [
                "-I",
                "-B",
                "-u",
                "-m",
                "freefall.cli",
                "serve",
                "--host",
                "127.0.0.1",
                "--port",
                "50000",
                "--provider",
                "fake:demo",
                "--decider",
                "local"
            ]
        );
        assert_eq!(
            launch.program,
            Path::new(r"C:\glide\brain\python\python.exe")
        );
    }

    #[test]
    fn the_bundled_python_sits_under_brain() {
        assert_eq!(
            bundled_python(Path::new(r"C:\Program Files\glide")),
            Path::new(r"C:\Program Files\glide\brain\python\python.exe")
        );
    }
}
