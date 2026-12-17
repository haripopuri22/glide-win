//! `--private APP` when APP isn't running: glide starts it, as a person
//! would from the Start menu, and waits for its window. Freefall's
//! `find_target` only finds a window that is already there.

use std::time::{Duration, Instant};

/// How long a starting app gets to show its window.
pub const WINDOW_WAIT: Duration = Duration::from_secs(15);
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// The app's window, opening the app first if none is on screen. `find`
/// looks for its window; `open` starts it and says whether Windows could.
pub fn find_or_open<T>(
    name: &str,
    find: impl Fn(&str) -> Result<T, String>,
    open: impl Fn(&str) -> bool,
    wait: Duration,
) -> Result<T, String> {
    let not_running = match find(name) {
        Ok(found) => return Ok(found),
        Err(e) => e,
    };
    if !open(name) {
        return Err(format!(
            "{not_running}; glide could not start {name:?} either (is that the program's name?)"
        ));
    }
    let deadline = Instant::now() + wait;
    loop {
        std::thread::sleep(LOOK_EVERY.min(wait));
        match find(name) {
            Ok(found) => return Ok(found),
            Err(_) if Instant::now() < deadline => {}
            Err(_) => {
                return Err(format!(
                    "glide started {name:?}, but no window of it showed within {} s",
                    wait.as_secs()
                ));
            }
        }
    }
}

/// Start `name` the way the Run box does (PATH and registered App Paths),
/// with no Windows error dialog when there is no such program.
#[cfg(windows)]
pub fn open(name: &str) -> bool {
    let plain = !name.contains(['"', '\0']) && !name.trim().is_empty();
    let with_exe = format!("{name}.exe");
    let tries = if name.to_ascii_lowercase().ends_with(".exe") {
        vec![name]
    } else {
        vec![name, with_exe.as_str()]
    };
    plain && tries.into_iter().any(shell_open)
}

#[cfg(windows)]
fn shell_open(file: &str) -> bool {
    use windows::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    let file = HSTRING::from(file);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` and the strings it points to outlive the call.
    unsafe { ShellExecuteExW(&mut info) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const NOT_RUNNING: &str = "no visible window of an app named \"notes\"; start it first";

    #[test]
    fn a_running_app_is_not_opened_again() {
        let opened = Cell::new(false);
        let found = find_or_open(
            "notes",
            |_| Ok(7),
            |_| opened.replace(true) || true,
            WINDOW_WAIT,
        );
        assert_eq!(found, Ok(7));
        assert!(!opened.get());
    }

    #[test]
    fn an_app_that_is_not_running_is_opened_and_its_window_found() {
        let opened = Cell::new(false);
        let found = find_or_open(
            "notes",
            |_| {
                if opened.get() {
                    Ok(7)
                } else {
                    Err(NOT_RUNNING.into())
                }
            },
            |_| {
                opened.set(true);
                true
            },
            WINDOW_WAIT,
        );
        assert_eq!(found, Ok(7));
    }

    #[test]
    fn a_name_windows_cannot_start_says_so() {
        let found: Result<i32, _> =
            find_or_open("notes", |_| Err(NOT_RUNNING.into()), |_| false, WINDOW_WAIT);
        assert!(found.unwrap_err().contains("could not start \"notes\""));
    }

    #[test]
    fn an_app_without_a_window_gives_up_in_time() {
        let started = Instant::now();
        let found: Result<i32, _> = find_or_open(
            "notes",
            |_| Err(NOT_RUNNING.into()),
            |_| true,
            Duration::from_millis(300),
        );
        assert!(found.unwrap_err().contains("no window of it showed"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
