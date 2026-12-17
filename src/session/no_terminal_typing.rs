//! Full-screen Drive types into whatever window is in front. A task started
//! from a terminal begins with that terminal in front, where typed keys
//! would run as commands. glide never types while a terminal is in front;
//! clicks still go through, so the model can move to the app it means.

use freefall_client_core::backend::Input;
use freefall_client_core::plan::PlannedEvent;
use freefall_client_core::privacy::TargetBinding;
use freefall_client_core::protocol::Mode;

pub const REFUSED: &str =
    "bad_command: glide does not type into a terminal; click or open the app to type in first";

/// Programs whose windows run what is typed into them.
const TERMINALS: &[&str] = &[
    "cmd",
    "powershell",
    "pwsh",
    "windowsterminal",
    "wt",
    "openconsole",
    "conhost",
    "bash",
    "wsl",
    "mintty",
    "alacritty",
    "wezterm-gui",
];

pub fn is_terminal(image_path: &str) -> bool {
    let file = image_path.rsplit(['\\', '/']).next().unwrap_or(image_path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    TERMINALS.iter().any(|t| t.eq_ignore_ascii_case(stem))
}

fn types(events: &[PlannedEvent]) -> bool {
    events.iter().any(|e| {
        matches!(
            e,
            PlannedEvent::KeyDown { .. } | PlannedEvent::Unicode { .. }
        )
    })
}

/// The input backend, refusing keys in full-screen Drive while `in_front`
/// says a terminal is the foreground window.
pub struct NoTerminalTyping<F> {
    inner: Box<dyn Input>,
    terminal_in_front: F,
}

impl<F: Fn() -> bool> NoTerminalTyping<F> {
    pub fn new(inner: Box<dyn Input>, terminal_in_front: F) -> Self {
        Self {
            inner,
            terminal_in_front,
        }
    }
}

impl<F: Fn() -> bool> Input for NoTerminalTyping<F> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn post(
        &mut self,
        events: &[PlannedEvent],
        mode: Mode,
        target: Option<TargetBinding>,
    ) -> Result<&'static str, String> {
        if mode == Mode::Drive && target.is_none() && types(events) && (self.terminal_in_front)() {
            return Err(REFUSED.into());
        }
        self.inner.post(events, mode, target)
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

/// Whether the window in front belongs to a terminal.
#[cfg(windows)]
pub fn terminal_in_front() -> bool {
    use freefall_windows::win::probe;
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: no arguments; a null window means none is in front.
    let front = unsafe { GetForegroundWindow() };
    if front.is_invalid() {
        return false;
    }
    probe::image_path(probe::pid_of(front)).is_some_and(|path| is_terminal(&path))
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
        NoTerminalTyping<impl Fn() -> bool>,
        std::rc::Rc<std::cell::Cell<usize>>,
    ) {
        let posted = std::rc::Rc::new(std::cell::Cell::new(0));
        (
            NoTerminalTyping::new(Box::new(Recorder(posted.clone())), move || terminal),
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
    fn terminals_are_known_by_their_program() {
        assert!(is_terminal(
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"
        ));
        assert!(is_terminal(
            r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal\WindowsTerminal.exe"
        ));
        assert!(is_terminal("CMD.EXE"));
        assert!(!is_terminal(r"C:\Windows\System32\notepad.exe"));
    }
}
