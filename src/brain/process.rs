use std::fmt;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::announce::Announcement;
use super::launch::{Endpoint, Launch};
use crate::session::owner::{BRAIN_TOKEN_ENV, OwnerToken, TOKEN_ENV};

const POLL_EVERY: Duration = Duration::from_millis(50);
const LOG_TAIL_LINES: usize = 20;

/// A brain this app started. It is stopped when this value is dropped, so
/// the brain never outlives the app.
pub struct BrainProcess {
    child: Child,
    endpoint: Endpoint,
    /// Ends the brain and what it started when glide ends, however it ends.
    group: Group,
    /// Dropped after the brain is stopped (fields drop after `drop`).
    announcement: Option<Announcement>,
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
    /// Start the brain and wait until it serves its endpoint.
    /// With `owner`, the brain serves only sessions that prove it, and
    /// grants them Drive (see `session::owner`).
    pub fn start(
        launch: &Launch,
        timeout: Duration,
        owner: Option<&OwnerToken>,
    ) -> Result<Self, StartError> {
        let mut child = spawn(launch, owner)?;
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
            group,
            announcement: None,
        };
        brain.wait_until_listening(&launch.log_file, timeout)?;
        Ok(brain)
    }

    /// Tell other glide commands, through `file`, that this brain runs,
    /// until it ends.
    pub fn announce(&mut self, file: &Path, owner: Option<&OwnerToken>) -> io::Result<()> {
        self.announcement = Some(Announcement::publish(file, self.endpoint.port, owner)?);
        Ok(())
    }

    pub fn endpoint(&self) -> Endpoint {
        self.endpoint
    }

    /// Block until the brain ends by itself.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        self.child.wait()
    }

    /// How the brain ended, if it has; None while it runs.
    pub fn exit_status(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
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
            if serving(&self.group, self.endpoint) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(StartError::TimedOut(timeout));
            }
            thread::sleep(POLL_EVERY);
        }
    }
}

/// The brain's limit on a model reply, in tokens. Upstream's 600 is too
/// tight for reasoning models on a long task (GPT-6 Luna stops with
/// `max_output_tokens` on several-app tasks); a user's own setting wins.
const MAX_TOKENS_ENV: &str = "FREEFALL_MAX_TOKENS";
const MAX_TOKENS: &str = "2000";

impl Drop for BrainProcess {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Read by the patched brain's safety gate: "off" lets a plain Enter run.
const RETURN_ASKS_ENV: &str = "GLIDE_RETURN_ASKS";

fn spawn(launch: &Launch, owner: Option<&OwnerToken>) -> Result<Child, StartError> {
    if let Some(folder) = launch.log_file.parent() {
        std::fs::create_dir_all(folder).map_err(StartError::Log)?;
    }
    let mut log = File::create(&launch.log_file).map_err(StartError::Log)?;
    // A first line of its own, so a reader of the log can tell it began
    // again (the tray's task log does).
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    writeln!(log, "glide: brain started ({started})").map_err(StartError::Log)?;
    let log_for_errors = log.try_clone().map_err(StartError::Log)?;
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.arguments)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_for_errors);
    // Only the brain gets the token, as Freefall's own variable, which it
    // takes out of its environment; glide's never reaches the brain's own
    // child programs (a provider's CLI, say).
    command.env_remove(TOKEN_ENV);
    if let Some(owner) = owner {
        command.env(BRAIN_TOKEN_ENV, owner.secret());
    }
    if std::env::var_os(MAX_TOKENS_ENV).is_none() {
        command.env(MAX_TOKENS_ENV, MAX_TOKENS);
    }
    // Keys saved in glide go to the brain alone, never to a file or log.
    command.envs(crate::keys::for_brain());
    // The user turned off "Ask before Enter in text boxes" (a brain patch,
    // return-asks-setting.patch, reads it).
    let settings = crate::settings::Settings::load(&crate::settings::settings_file());
    // Always set, so a stray one in this environment never overrules it.
    command.env(
        RETURN_ASKS_ENV,
        if settings.enter_asks_off { "off" } else { "on" },
    );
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

/// True when the brain, or a process it started, listens on the endpoint.
/// The port was free when glide chose it, but another program can take it
/// while the brain starts; that program is never taken for the brain.
#[cfg(windows)]
fn serving(group: &Group, endpoint: Endpoint) -> bool {
    super::listeners::listener_owners(endpoint.port)
        .is_ok_and(|owners| owners.into_iter().any(|pid| group.contains(pid)))
}

#[cfg(not(windows))]
fn serving(_: &Group, endpoint: Endpoint) -> bool {
    use std::net::TcpStream;
    const CONNECT_TIMEOUT: Duration = Duration::from_millis(200);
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

    /// Listens on the port for 30 s, like a brain that has started.
    fn listening_brain(port: u16, test: &str) -> Launch {
        let script = format!(
            "$l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, {port}); $l.Start(); Start-Sleep 30"
        );
        launch(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", &script],
            port,
            test,
        )
    }

    /// PowerShell can take over 20 s to start on a busy CI machine.
    const STARTS_LISTENING: Duration = Duration::from_secs(60);

    #[test]
    fn starts_once_the_brain_itself_listens() {
        let port = free_loopback_port().unwrap();
        let launch = listening_brain(port, "listens");
        let brain = BrainProcess::start(&launch, STARTS_LISTENING, None).unwrap();
        assert_eq!(brain.endpoint().port, port);
    }

    #[test]
    fn another_program_on_the_port_is_not_the_brain() {
        let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = other.local_addr().unwrap().port();
        let launch = still_starting(port, "taken");
        let error = BrainProcess::start(&launch, Duration::from_millis(500), None)
            .err()
            .unwrap();
        assert!(matches!(error, StartError::TimedOut(_)), "{error}");
    }

    #[test]
    fn a_brain_that_stops_while_starting_says_why() {
        let port = free_loopback_port().unwrap();
        let script = "echo no module named freefall 1>&2 & exit /b 3";
        let launch = launch("cmd.exe", &["/D", "/C", script], port, "exits");
        let error = BrainProcess::start(&launch, Duration::from_secs(5), None)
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
        let error = BrainProcess::start(&launch, Duration::from_millis(300), None)
            .err()
            .unwrap();
        assert!(matches!(error, StartError::TimedOut(_)), "{error}");
    }

    #[test]
    fn a_running_brain_has_no_exit_status_until_it_ends() {
        let port = free_loopback_port().unwrap();
        let mut brain =
            BrainProcess::start(&listening_brain(port, "ends"), STARTS_LISTENING, None).unwrap();
        assert_eq!(brain.exit_status(), None);
        brain.child.kill().unwrap();
        brain.child.wait().unwrap();
        assert!(brain.exit_status().is_some());
    }

    #[test]
    fn a_missing_python_cannot_be_started() {
        let launch = launch(r"C:\no\such\python.exe", &[], 1, "missing");
        let error = BrainProcess::start(&launch, Duration::from_secs(1), None)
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
