//! Full-screen Drive types into whatever window is in front, so glide
//! checks that window just before any keys go out. It never types into:
//! - glide's own windows (the popover a task was typed in);
//! - a terminal or shell, where typed text runs as commands, or an editor
//!   with one built in;
//! - a launcher that runs what is typed: Explorer (the Run dialog, its
//!   address bar, the desktop), Start search and Task Manager's "Run new
//!   task". File Explorer's own search box goes with them;
//! - a window whose program it cannot tell (it fails closed).
//!
//! Clicks still go through, so the model can move to the app it means. In a
//! batch that clicks and then types, the check runs after the clicks, so a
//! window they bring forward is the one checked.

use std::time::Duration;

use freefall_client_core::backend::Input;
use freefall_client_core::plan::PlannedEvent;
use freefall_client_core::privacy::TargetBinding;
use freefall_client_core::protocol::Mode;

pub const REFUSED: &str = "bad_command: glide does not type into a terminal, a launcher (Run, \
     Start search, File Explorer), an unknown window or glide itself; click or open the app to \
     type in first";

/// How long a click gets to bring its window forward before typing.
const SETTLE: Duration = Duration::from_millis(150);

/// glide itself, programs whose windows run what is typed into them,
/// editors with a built-in terminal, and remote shells.
const TERMINALS: &[&str] = &[
    "glide",
    "glide-tray",
    "cmd",
    "powershell",
    "powershell_ise",
    "pwsh",
    "windowsterminal",
    "wt",
    "openconsole",
    "conhost",
    "bash",
    "sh",
    "zsh",
    "wsl",
    "wslhost",
    "ubuntu",
    "debian",
    "mintty",
    "git-bash",
    "alacritty",
    "wezterm-gui",
    "wezterm",
    "kitty",
    "tabby",
    "hyper",
    "putty",
    "mobaxterm",
    "ssh",
    "python",
    "pythonw",
    "py",
    "node",
    "nu",
    "code",
    "code - insiders",
    "cursor",
    "windsurf",
    "devenv",
    "idea64",
    "pycharm64",
    "webstorm64",
    "rider64",
    "clion64",
    "goland64",
    "rustrover64",
    "datagrip64",
    "phpstorm64",
    "fleet",
    "zed",
    // Launchers: what is typed into them runs.
    "explorer",
    "searchhost",
    "searchapp",
    "startmenuexperiencehost",
    "taskmgr",
];

pub fn is_terminal(image_path: &str) -> bool {
    let file = image_path.rsplit(['\\', '/']).next().unwrap_or(image_path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    TERMINALS.iter().any(|t| t.eq_ignore_ascii_case(stem))
}

fn is_typing(event: &PlannedEvent) -> bool {
    matches!(
        event,
        PlannedEvent::KeyDown { .. } | PlannedEvent::Unicode { .. }
    )
}

/// The input backend, refusing keys in full-screen Drive while
/// `typing_refused` says the window in front must not get them.
pub struct SafeTyping<F> {
    inner: Box<dyn Input>,
    typing_refused: F,
}

impl<F: Fn() -> bool> SafeTyping<F> {
    pub fn new(inner: Box<dyn Input>, typing_refused: F) -> Self {
        Self {
            inner,
            typing_refused,
        }
    }
}

impl<F: Fn() -> bool> Input for SafeTyping<F> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn post(
        &mut self,
        events: &[PlannedEvent],
        mode: Mode,
        target: Option<TargetBinding>,
    ) -> Result<&'static str, String> {
        let first_key = events.iter().position(is_typing);
        let (Mode::Drive, None, Some(split)) = (mode, target, first_key) else {
            return self.inner.post(events, mode, target);
        };
        let (before, keys) = events.split_at(split);
        if !before.is_empty() {
            self.inner.post(before, mode, target)?;
            std::thread::sleep(SETTLE);
        }
        if (self.typing_refused)() {
            return Err(REFUSED.into());
        }
        self.inner.post(keys, mode, target)
    }

    fn held(&self) -> Vec<String> {
        self.inner.held()
    }

    fn release_all(&mut self) -> Result<Vec<String>, String> {
        self.inner.release_all()
    }

    fn let_go(&mut self) -> Result<Vec<String>, String> {
        self.inner.let_go()
    }
}

/// The window in front now (0 when none).
#[cfg(windows)]
fn window_in_front() -> isize {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: no arguments; a null window means none is in front.
    unsafe { GetForegroundWindow() }.0 as isize
}

/// Whether the window in front must not get keys: none, glide's own, a
/// terminal, or one of an unknown program. The window the task started
/// from is fine: "type this here" by voice means the app in front.
#[cfg(windows)]
pub fn typing_refused() -> bool {
    use freefall_windows::win::probe;
    let front = window_in_front();
    if front == 0 {
        return true;
    }
    match probe::image_path(probe::pid_of(probe::hwnd(front))) {
        Some(path) => is_terminal(&path),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::lines::Button;

    struct Recorder(std::rc::Rc<std::cell::Cell<usize>>);

    impl Input for Recorder {
        fn name(&self) -> &'static str {
            "recorder"
        }
        fn post(
            &mut self,
            _: &[PlannedEvent],
            _: Mode,
            _: Option<TargetBinding>,
        ) -> Result<&'static str, String> {
            self.0.set(self.0.get() + 1);
            Ok("posted")
        }
        fn held(&self) -> Vec<String> {
            vec![]
        }
        fn release_all(&mut self) -> Result<Vec<String>, String> {
            Ok(vec![])
        }
        fn let_go(&mut self) -> Result<Vec<String>, String> {
            Ok(vec![])
        }
    }

    fn guarded(
        terminal: bool,
    ) -> (
        SafeTyping<impl Fn() -> bool>,
        std::rc::Rc<std::cell::Cell<usize>>,
    ) {
        let posted = std::rc::Rc::new(std::cell::Cell::new(0));
        (
            SafeTyping::new(Box::new(Recorder(posted.clone())), move || terminal),
            posted,
        )
    }

    fn typing() -> Vec<PlannedEvent> {
        vec![PlannedEvent::Unicode { text: "dir".into() }]
    }

    fn click() -> Vec<PlannedEvent> {
        vec![
            PlannedEvent::MouseMove { x: 1.0, y: 1.0 },
            PlannedEvent::MouseDown {
                button: Button::Left,
            },
            PlannedEvent::MouseUp {
                button: Button::Left,
            },
        ]
    }

    #[test]
    fn keys_never_reach_a_terminal_in_front() {
        let (mut input, posted) = guarded(true);
        assert_eq!(
            input.post(&typing(), Mode::Drive, None),
            Err(REFUSED.into())
        );
        assert_eq!(posted.get(), 0);
    }

    #[test]
    fn clicks_still_go_through_so_the_model_can_move_on() {
        let (mut input, posted) = guarded(true);
        assert!(input.post(&click(), Mode::Drive, None).is_ok());
        assert_eq!(posted.get(), 1);
    }

    #[test]
    fn typing_elsewhere_goes_through() {
        let (mut input, posted) = guarded(false);
        assert!(input.post(&typing(), Mode::Drive, None).is_ok());
        assert_eq!(posted.get(), 1);
    }

    #[test]
    fn a_click_then_typing_is_checked_after_the_click() {
        let checked_after_click = std::rc::Rc::new(std::cell::Cell::new(false));
        let posted = std::rc::Rc::new(std::cell::Cell::new(0));
        let (seen, count) = (checked_after_click.clone(), posted.clone());
        let mut input = SafeTyping::new(Box::new(Recorder(posted.clone())), move || {
            seen.set(count.get() == 1);
            true
        });
        let mut batch = click();
        batch.extend(typing());
        assert_eq!(input.post(&batch, Mode::Drive, None), Err(REFUSED.into()));
        assert!(
            checked_after_click.get(),
            "checked once the click was posted"
        );
        assert_eq!(posted.get(), 1, "the click went, the keys did not");
    }

    #[test]
    fn terminals_are_known_by_their_program() {
        assert!(is_terminal(
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"
        ));
        assert!(is_terminal(
            r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal\WindowsTerminal.exe"
        ));
        assert!(is_terminal("CMD.EXE"));
        assert!(is_terminal(
            r"C:\Users\me\AppData\Local\Programs\Microsoft VS Code\Code.exe"
        ));
        assert!(!is_terminal(r"C:\Windows\System32\notepad.exe"));
    }

    #[test]
    fn launchers_that_run_what_is_typed_are_refused_too() {
        assert!(is_terminal(r"C:\Windows\explorer.exe"));
        assert!(is_terminal(
            r"C:\Windows\SystemApps\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SearchHost.exe"
        ));
        assert!(is_terminal(r"C:\Windows\System32\Taskmgr.exe"));
    }
}
