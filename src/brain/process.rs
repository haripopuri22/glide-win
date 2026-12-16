use std::fmt;
use std::fs::File;
use std::io;
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::launch::{Endpoint, Launch};

const POLL_EVERY: Duration = Duration::from_millis(50);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(200);
const LOG_TAIL_LINES: usize = 20;

/// A brain this app started. It is stopped when this value is dropped, so
/// the brain never outlives the app.
pub struct BrainProcess {
    child: Child,
    endpoint: Endpoint,
    /// Ends the brain and what it started when glide ends, however it ends.
    _group: Group,
}

#[derive(Debug)]
pub enum StartError {
    Log(io::Error),
    Spawn(io::Error),
    /// The brain could not be tied to glide's lifetime, so it was stopped.
    Contain(io::Error),
    /// The brain ended before it listened; the end of its log says why.
    Exited {
        status: ExitStatus,
        log_tail: String,
    },
    TimedOut(Duration),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Log(e) => write!(f, "cannot write the brain's log: {e}"),
            StartError::Spawn(e) => write!(f, "cannot start the brain: {e}"),
            StartError::Contain(e) => write!(f, "cannot tie the brain to glide: {e}"),
            StartError::Exited { status, log_tail } => {
                write!(f, "the brain stopped while starting ({status})")?;
                if !log_tail.is_empty() {
                    write!(f, ":\n{log_tail}")?;
                }
                Ok(())
            }
            StartError::TimedOut(after) => {
                write!(
                    f,
                    "the brain did not start listening within {} s",
                    after.as_secs()
                )
            }
        }
    }
}

impl std::error::Error for StartError {}

impl BrainProcess {
    /// Start the brain and wait until it accepts connections on its endpoint.
    pub fn start(launch: &Launch, timeout: Duration) -> Result<Self, StartError> {
        let mut child = spawn(launch)?;
        let group = match contain(&child) {
            Ok(group) => group,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(StartError::Contain(e));
            }
        };
        let mut brain = Self {
            child,
            endpoint: launch.endpoint,
            _group: group,
        };
        brain.wait_until_listening(&launch.log_file, timeout)?;
        Ok(brain)
    }

    pub fn endpoint(&self) -> Endpoint {
        self.endpoint
    }

    /// Block until the brain ends by itself.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        self.child.wait()
    }

    fn wait_until_listening(
        &mut self,
        log_file: &Path,
        timeout: Duration,
    ) -> Result<(), StartError> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(Some(status)) = self.child.try_wait() {
                let log_tail = read_tail(log_file, LOG_TAIL_LINES);
                return Err(StartError::Exited { status, log_tail });
            }
            if is_listening(self.endpoint) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(StartError::TimedOut(timeout));
            }
            thread::sleep(POLL_EVERY);
        }
    }
}

impl Drop for BrainProcess {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn spawn(launch: &Launch) -> Result<Child, StartError> {
    if let Some(folder) = launch.log_file.parent() {
        std::fs::create_dir_all(folder).map_err(StartError::Log)?;
    }
    let log = File::create(&launch.log_file).map_err(StartError::Log)?;
    let log_for_errors = log.try_clone().map_err(StartError::Log)?;
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.arguments)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_for_errors);
    without_console_window(&mut command);
    command.spawn().map_err(StartError::Spawn)
}

#[cfg(windows)]
type Group = super::group::ProcessGroup;

#[cfg(windows)]
fn contain(child: &Child) -> io::Result<Group> {
    let group = super::group::ProcessGroup::new()?;
    group.add(child)?;
    Ok(group)
}

#[cfg(not(windows))]
type Group = ();

#[cfg(not(windows))]
fn contain(_: &Child) -> io::Result<Group> {
    Ok(())
}

#[cfg(windows)]
fn without_console_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn without_console_window(_: &mut Command) {}

fn is_listening(endpoint: Endpoint) -> bool {
    TcpStream::connect_timeout(&endpoint.socket_addr(), CONNECT_TIMEOUT).is_ok()
}

/// The last `lines` lines of a text file, or nothing if it cannot be read.
fn read_tail(path: &Path, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::brain::free_loopback_port;
    use std::net::{Ipv4Addr, TcpListener};
    use std::path::PathBuf;

    fn log_file(test: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("glide-tests-{}", std::process::id()))
            .join(format!("{test}.log"))
    }

    fn launch(program: &str, arguments: &[&str], port: u16, test: &str) -> Launch {
        Launch {
            program: PathBuf::from(program),
            arguments: arguments.iter().map(|a| a.to_string()).collect(),
            endpoint: Endpoint { port },
            log_file: log_file(test),
        }
    }

    /// Runs for 30 s and never listens: a brain still starting.
    fn still_starting(port: u16, test: &str) -> Launch {
        launch("ping.exe", &["-n", "30", "127.0.0.1"], port, test)
    }

    #[test]
    fn starts_once_the_endpoint_listens() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let launch = still_starting(port, "listens");
        let brain = BrainProcess::start(&launch, Duration::from_secs(5)).unwrap();
        assert_eq!(brain.endpoint().port, port);
    }

    #[test]
    fn a_brain_that_stops_while_starting_says_why() {
        let port = free_loopback_port().unwrap();
        let script = "echo no module named freefall 1>&2 & exit /b 3";
        let launch = launch("cmd.exe", &["/D", "/C", script], port, "exits");
        let error = BrainProcess::start(&launch, Duration::from_secs(5))
            .err()
            .unwrap();
        let StartError::Exited { status, log_tail } = error else {
            panic!("{error}")
        };
        assert_eq!(status.code(), Some(3));
        assert!(log_tail.contains("no module named freefall"), "{log_tail}");
    }

    #[test]
    fn a_brain_that_never_listens_times_out() {
        let port = free_loopback_port().unwrap();
        let launch = still_starting(port, "silent");
        let error = BrainProcess::start(&launch, Duration::from_millis(300))
            .err()
            .unwrap();
        assert!(matches!(error, StartError::TimedOut(_)), "{error}");
    }

    #[test]
    fn a_missing_python_cannot_be_started() {
        let launch = launch(r"C:\no\such\python.exe", &[], 1, "missing");
        let error = BrainProcess::start(&launch, Duration::from_secs(1))
            .err()
            .unwrap();
        assert!(matches!(error, StartError::Spawn(_)), "{error}");
    }

    #[test]
    fn the_tail_keeps_the_last_lines() {
        let path = log_file("tail");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "1\n2\n3\n4\n").unwrap();
        assert_eq!(read_tail(&path, 2), "3\n4");
        assert_eq!(read_tail(Path::new("no-such-file"), 2), "");
    }
}
