//! A task running as a `glide` child process, its output streamed line by
//! line. The child has its own Esc-twice hooks, and stopping it is a kill.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum TaskEvent {
    Line(String),
    /// The exit code, or None when it was killed.
    Finished(Option<i32>),
}

pub struct TaskProcess {
    child: Arc<Mutex<Child>>,
}

impl TaskProcess {
    /// Start `program` and send every line it prints, then how it ended, to
    /// `events`, from other threads. `input`, if any, is written to its
    /// standard input, which is then closed.
    pub fn start(
        program: &Path,
        arguments: &[String],
        environment: &[(&str, &str)],
        input: Option<&str>,
        events: impl Fn(TaskEvent) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let mut command = Command::new(program);
        command
            .args(arguments)
            .envs(environment.iter().copied())
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        without_console_window(&mut command);
        let mut child = command.spawn()?;
        if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
            // From a thread of its own, so a child that reads late (or never)
            // cannot hold up the caller; dropping the pipe closes it.
            let text = text.to_string();
            thread::spawn(move || {
                let _ = stdin.write_all(text.as_bytes());
            });
        }
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let child = Arc::new(Mutex::new(child));
        let events = Arc::new(events);
        let error_reader = stderr.map(|pipe| forward_lines(pipe, Arc::clone(&events)));
        let waiter_child = Arc::clone(&child);
        thread::spawn(move || {
            if let Some(pipe) = stdout {
                send_lines(pipe, events.as_ref());
            }
            if let Some(reader) = error_reader {
                let _ = reader.join();
            }
            events(TaskEvent::Finished(exit_code(&waiter_child)));
        });
        Ok(Self { child })
    }

    pub fn stop(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }
}

impl Drop for TaskProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Wait for the child without holding the lock, so `stop` is never blocked.
fn exit_code(child: &Mutex<Child>) -> Option<i32> {
    loop {
        // The guard is a temporary of this statement: unlocked before the sleep.
        let polled = child.lock().ok()?.try_wait();
        match polled {
            Ok(Some(status)) => return status.code(),
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(_) => return None,
        }
    }
}

fn forward_lines(
    pipe: impl Read + Send + 'static,
    events: Arc<impl Fn(TaskEvent) + Send + Sync + 'static>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || send_lines(pipe, events.as_ref()))
}

fn send_lines(pipe: impl Read, events: &impl Fn(TaskEvent)) {
    // Bytes, not `lines()`: a line in another code page must not stop the
    // reading, or the child blocks on a full pipe.
    let mut reader = BufReader::new(pipe);
    let mut line = Vec::new();
    while reader
        .read_until(b'\n', &mut line)
        .is_ok_and(|read| read > 0)
    {
        let text = String::from_utf8_lossy(&line);
        events(TaskEvent::Line(
            text.trim_end_matches(['\r', '\n']).to_string(),
        ));
        line.clear();
    }
}

#[cfg(windows)]
fn without_console_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn without_console_window(_: &mut Command) {}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn run(
        program: &str,
        arguments: &[&str],
    ) -> (TaskProcess, std::sync::mpsc::Receiver<TaskEvent>) {
        let (sender, receiver) = channel();
        let sender = Mutex::new(sender);
        let arguments: Vec<String> = arguments.iter().map(|a| a.to_string()).collect();
        let task = TaskProcess::start(Path::new(program), &arguments, &[], None, move |event| {
            let _ = sender.lock().unwrap().send(event);
        })
        .unwrap();
        (task, receiver)
    }

    fn until_finished(receiver: &std::sync::mpsc::Receiver<TaskEvent>) -> Vec<TaskEvent> {
        let mut events = Vec::new();
        while let Ok(event) = receiver.recv_timeout(Duration::from_secs(10)) {
            let finished = matches!(event, TaskEvent::Finished(_));
            events.push(event);
            if finished {
                break;
            }
        }
        events
    }

    #[test]
    fn output_from_both_pipes_arrives_then_the_exit_code() {
        let script = "echo planned 1 & echo warning 1>&2 & exit /b 2";
        let (_task, receiver) = run("cmd.exe", &["/D", "/C", script]);
        let events = until_finished(&receiver);
        let printed: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                TaskEvent::Line(line) => Some(line.trim()),
                TaskEvent::Finished(_) => None,
            })
            .collect();
        assert_eq!(printed.len(), 2, "{events:?}");
        assert!(printed.contains(&"planned 1"), "{events:?}");
        assert!(printed.contains(&"warning"), "{events:?}");
        assert_eq!(events.last(), Some(&TaskEvent::Finished(Some(2))));
    }

    #[test]
    fn a_line_that_is_not_utf8_does_not_stop_the_reading() {
        let lines = std::sync::Mutex::new(Vec::new());
        send_lines(&b"caf\xe9\r\nnext\n"[..], &|event| {
            if let TaskEvent::Line(line) = event {
                lines.lock().unwrap().push(line);
            }
        });
        assert_eq!(*lines.lock().unwrap(), ["caf\u{fffd}", "next"]);
    }

    #[test]
    fn a_stopped_task_finishes() {
        let (task, receiver) = run("ping.exe", &["-n", "30", "127.0.0.1"]);
        task.stop();
        let events = until_finished(&receiver);
        assert!(
            matches!(events.last(), Some(TaskEvent::Finished(_))),
            "{events:?}"
        );
    }
}
