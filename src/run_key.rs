//! `glide key`: save a model key in Windows Credential Manager, forget it,
//! or list which are saved. The key is read from standard input, never
//! from the command line, so it stays out of the shell's history.

use std::io::{self, BufRead, Write};

use crate::cli::{KEY_USAGE, KeyAction};
use crate::keys::{Vault, known_name};

pub fn run(action: &KeyAction) -> i32 {
    match action {
        KeyAction::List => list(),
        KeyAction::Set(name) => with_known(name, set),
        KeyAction::Forget(name) => with_known(name, forget),
    }
}

fn with_known(typed: &str, act: fn(&'static str) -> i32) -> i32 {
    match known_name(typed) {
        Some(name) => act(name),
        None => {
            eprintln!(
                "glide knows no key named {typed:?}: one of {}\n{KEY_USAGE}",
                crate::doctor::key_names().join(", ")
            );
            2
        }
    }
}

fn list() -> i32 {
    let vault = Vault::glide();
    for name in crate::doctor::key_names() {
        let state = if vault.read(name).is_some() {
            "saved in glide"
        } else {
            "not saved"
        };
        println!("{name}: {state}");
    }
    0
}

fn set(name: &'static str) -> i32 {
    let key = match read_hidden(&format!("Paste your {name} and press Enter: ")) {
        Ok(key) => key,
        Err(e) => {
            eprintln!("could not read the key: {e}");
            return 1;
        }
    };
    match Vault::glide().save(name, &key) {
        Ok(()) => {
            println!(
                "{name} is saved in Windows Credential Manager. \
                 Quit glide from its tray menu and start it again to use it."
            );
            0
        }
        Err(e) => {
            eprintln!("{name} was not saved: {e}");
            1
        }
    }
}

fn forget(name: &'static str) -> i32 {
    match Vault::glide().forget(name) {
        Ok(true) => {
            println!("{name} is no longer saved in glide.");
            0
        }
        Ok(false) => {
            println!("{name} was not saved in glide.");
            0
        }
        Err(e) => {
            eprintln!("{name} was not forgotten: {e}");
            1
        }
    }
}

/// A line from standard input; typed at a console, it is not shown.
fn read_hidden(prompt: &str) -> io::Result<String> {
    eprint!("{prompt}");
    io::stderr().flush()?;
    let echo = console::hide_typing();
    let mut line = String::new();
    let read = io::stdin().lock().read_line(&mut line);
    console::restore(echo);
    eprintln!();
    read.map(|_| line.trim().to_string())
}

#[cfg(windows)]
mod console {
    use std::sync::atomic::{AtomicU32, Ordering};

    use windows::Win32::Foundation::FALSE;
    use windows::Win32::System::Console::{
        CONSOLE_MODE, ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE,
        SetConsoleCtrlHandler, SetConsoleMode,
    };
    use windows::core::BOOL;

    /// The mode to put back should Ctrl+C end glide at the prompt: the
    /// console is shared with the shell, which would type blind after.
    static SAVED_MODE: AtomicU32 = AtomicU32::new(0);

    /// The console's mode before echo went off; None when input is not a
    /// console (a pipe), which shows nothing anyway.
    pub fn hide_typing() -> Option<CONSOLE_MODE> {
        // SAFETY: this process's own standard input handle and mode; the
        // handler is a plain function that lives as long as the process.
        unsafe {
            let input = GetStdHandle(STD_INPUT_HANDLE).ok()?;
            let mut mode = CONSOLE_MODE::default();
            GetConsoleMode(input, &mut mode).ok()?;
            SAVED_MODE.store(mode.0, Ordering::SeqCst);
            SetConsoleCtrlHandler(Some(restore_on_ctrl), true).ok()?;
            SetConsoleMode(input, mode & !ENABLE_ECHO_INPUT).ok()?;
            Some(mode)
        }
    }

    pub fn restore(mode: Option<CONSOLE_MODE>) {
        let Some(mode) = mode else {
            return;
        };
        put_back(mode);
        // SAFETY: removing the handler added above.
        let _ = unsafe { SetConsoleCtrlHandler(Some(restore_on_ctrl), false) };
    }

    fn put_back(mode: CONSOLE_MODE) {
        // SAFETY: as above, putting back the mode read before.
        unsafe {
            if let Ok(input) = GetStdHandle(STD_INPUT_HANDLE) {
                let _ = SetConsoleMode(input, mode);
            }
        }
    }

    /// Ctrl+C or Ctrl+Break at the prompt: echo back on, then the usual end.
    unsafe extern "system" fn restore_on_ctrl(_: u32) -> BOOL {
        put_back(CONSOLE_MODE(SAVED_MODE.load(Ordering::SeqCst)));
        FALSE
    }
}

#[cfg(not(windows))]
mod console {
    pub fn hide_typing() -> Option<()> {
        None
    }

    pub fn restore(_: Option<()>) {}
}
