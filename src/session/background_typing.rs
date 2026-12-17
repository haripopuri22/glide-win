//! Multitask: Background typing that lands while the user works elsewhere.
//!
//! In Background mode glide acts in one app through window messages, never
//! the user's mouse or keyboard, so both can work at once. Freefall posts
//! keys to the app's focused control, but an app that isn't in front has
//! none (Windows reports no focus), so the keys go to its main window and
//! are lost: typing into Notepad behind another app did nothing.
//!
//! glide sends them to the control the task last clicked instead: the
//! app's child window under that point. It also gives the common text
//! shortcuts their edit messages, which need no held Ctrl: Ctrl+A, C, V, X
//! and Z. Other shortcuts are refused with a hint, as Freefall does.

use freefall_client_core::backend::Input;
use freefall_client_core::plan::PlannedEvent;
use freefall_client_core::privacy::TargetBinding;
use freefall_client_core::protocol::Mode;

/// A message for the control: what Windows would send it for these keys.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Char(u16),
    KeyDown(u16),
    KeyUp(u16),
    Edit(EditCommand),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EditCommand {
    SelectAll,
    Copy,
    Paste,
    Cut,
    Undo,
}

pub const OTHER_SHORTCUT: &str = "bad_command: in background mode only ctrl+a, ctrl+c, ctrl+v, \
     ctrl+x and ctrl+z work; use the app's menus or buttons by clicking for anything else";

const MODIFIERS: &[&str] = &[
    "ctrl", "control", "shift", "alt", "option", "cmd", "command", "win", "meta", "super",
];

fn is_modifier(key: &str) -> bool {
    MODIFIERS.contains(&key.to_ascii_lowercase().as_str())
}

fn is_ctrl(key: &str) -> bool {
    matches!(key.to_ascii_lowercase().as_str(), "ctrl" | "control")
}

fn edit_command(key: &str) -> Option<EditCommand> {
    match key.to_ascii_lowercase().as_str() {
        "a" => Some(EditCommand::SelectAll),
        "c" => Some(EditCommand::Copy),
        "v" => Some(EditCommand::Paste),
        "x" => Some(EditCommand::Cut),
        "z" => Some(EditCommand::Undo),
        _ => None,
    }
}

/// The messages for a batch of key events. `virtual_key` names a key's
/// code, or the character it types when that depends on the layout.
pub fn messages(
    events: &[PlannedEvent],
    virtual_key: impl Fn(&str) -> Result<Result<u16, char>, String>,
) -> Result<Vec<Message>, String> {
    let mut out = Vec::new();
    let mut held: Vec<String> = Vec::new();
    for event in events {
        match event {
            PlannedEvent::Unicode { text } => out.extend(text.encode_utf16().map(Message::Char)),
            PlannedEvent::KeyDown { key } if is_modifier(key) => held.push(key.to_lowercase()),
            PlannedEvent::KeyUp { key } if is_modifier(key) => {
                held.retain(|k| !k.eq_ignore_ascii_case(key));
            }
            PlannedEvent::KeyDown { key } if !held.is_empty() => {
                let only_ctrl = held.iter().all(|k| is_ctrl(k));
                match edit_command(key).filter(|_| only_ctrl) {
                    Some(command) => out.push(Message::Edit(command)),
                    None => return Err(OTHER_SHORTCUT.into()),
                }
            }
            PlannedEvent::KeyUp { .. } if !held.is_empty() => {}
            PlannedEvent::KeyDown { key } => match virtual_key(key)? {
                Ok(code) => out.push(Message::KeyDown(code)),
                Err(ch) => out.extend(ch.to_string().encode_utf16().map(Message::Char)),
            },
            PlannedEvent::KeyUp { key } => {
                if let Ok(code) = virtual_key(key)? {
                    out.push(Message::KeyUp(code));
                }
            }
            PlannedEvent::Sleep { .. } => {}
            _ => return Err("bad_command: keys and pointer mixed in one typing batch".into()),
        }
    }
    Ok(out)
}

fn is_typing(event: &PlannedEvent) -> bool {
    matches!(
        event,
        PlannedEvent::KeyDown { .. } | PlannedEvent::KeyUp { .. } | PlannedEvent::Unicode { .. }
    )
}

/// Where the task last pressed the mouse, after these events.
fn last_click(events: &[PlannedEvent], before: Option<(f64, f64)>) -> Option<(f64, f64)> {
    let mut at = None;
    let mut clicked = before;
    for event in events {
        match event {
            PlannedEvent::MouseMove { x, y } => at = Some((*x, *y)),
            PlannedEvent::MouseDown { .. } => clicked = at.or(clicked),
            _ => {}
        }
    }
    clicked
}

/// Sends messages to the target's control at a screen point.
pub trait Control {
    fn send(
        &mut self,
        target: TargetBinding,
        at: (f64, f64),
        messages: &[Message],
    ) -> Result<(), String>;
}

/// The input backend, typing in Background into the control last clicked.
pub struct BackgroundTyping<C> {
    inner: Box<dyn Input>,
    control: C,
    clicked: Option<(f64, f64)>,
}

impl<C: Control> BackgroundTyping<C> {
    pub fn new(inner: Box<dyn Input>, control: C) -> Self {
        Self {
            inner,
            control,
            clicked: None,
        }
    }

    fn type_into_clicked(
        &mut self,
        events: &[PlannedEvent],
        target: TargetBinding,
        at: (f64, f64),
    ) -> Result<&'static str, String> {
        let messages = messages(events, |key| {
            Ok(match freefall_windows::keys::virtual_key(key)? {
                freefall_windows::keys::Vk::Code(code) => Ok(code),
                freefall_windows::keys::Vk::NeedsLayout(ch) => Err(ch),
            })
        })?;
        self.control.send(target, at, &messages)?;
        Ok("background-control")
    }
}

impl<C: Control> Input for BackgroundTyping<C> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn post(
        &mut self,
        events: &[PlannedEvent],
        mode: Mode,
        target: Option<TargetBinding>,
    ) -> Result<&'static str, String> {
        let typing_only = !events.is_empty()
            && events
                .iter()
                .all(|e| is_typing(e) || matches!(e, PlannedEvent::Sleep { .. }));
        if let (Mode::Background, Some(target), Some(at), true) =
            (mode, target, self.clicked, typing_only)
        {
            return self.type_into_clicked(events, target, at);
        }
        let posted = self.inner.post(events, mode, target)?;
        self.clicked = last_click(events, self.clicked);
        Ok(posted)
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

/// The real control: the target's deepest child window under the point.
#[cfg(windows)]
pub struct WindowControl;

#[cfg(windows)]
impl Control for WindowControl {
    fn send(
        &mut self,
        target: TargetBinding,
        at: (f64, f64),
        messages: &[Message],
    ) -> Result<(), String> {
        use freefall_windows::win::probe;
        use freefall_windows::winlist;
        use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
        use windows::Win32::Graphics::Gdi::ScreenToClient;
        use windows::Win32::UI::WindowsAndMessaging::{
            CWP_SKIPINVISIBLE, CWP_SKIPTRANSPARENT, ChildWindowFromPointEx, PostMessageW, WM_CHAR,
            WM_COPY, WM_CUT, WM_KEYDOWN, WM_KEYUP, WM_PASTE, WM_UNDO,
        };

        const EM_SETSEL: u32 = 0x00B1;
        let windows = probe::windows();
        let (x, y) = at;
        let top = winlist::paint_order(&windows, target)
            .into_iter()
            .rev()
            .find(|(_, [left, top, width, height])| {
                x >= *left && y >= *top && x < left + width && y < top + height
            })
            .map(|(h, _)| probe::hwnd(h))
            .ok_or("off_target_window: the clicked point is not in the app")?;
        // SAFETY: plain queries and posts to windows of the bound app.
        unsafe {
            let mut control: HWND = top;
            loop {
                let mut point = POINT {
                    x: x as i32,
                    y: y as i32,
                };
                let _ = ScreenToClient(control, &mut point);
                let child =
                    ChildWindowFromPointEx(control, point, CWP_SKIPINVISIBLE | CWP_SKIPTRANSPARENT);
                if child.0.is_null() || child == control {
                    break;
                }
                control = child;
            }
            if probe::pid_of(control) != target.pid {
                return Err("off_target_window".into());
            }
            let post = |msg: u32, w: usize, l: isize| {
                PostMessageW(Some(control), msg, WPARAM(w), LPARAM(l))
                    .map_err(|e| format!("post: {}", e.message()))
            };
            for message in messages {
                match message {
                    Message::Char(unit) => post(WM_CHAR, *unit as usize, 1)?,
                    Message::KeyDown(vk) => post(WM_KEYDOWN, *vk as usize, 1)?,
                    Message::KeyUp(vk) => post(WM_KEYUP, *vk as usize, 0xC000_0001u32 as isize)?,
                    Message::Edit(EditCommand::SelectAll) => post(EM_SETSEL, 0, -1)?,
                    Message::Edit(EditCommand::Copy) => post(WM_COPY, 0, 0)?,
                    Message::Edit(EditCommand::Paste) => post(WM_PASTE, 0, 0)?,
                    Message::Edit(EditCommand::Cut) => post(WM_CUT, 0, 0)?,
                    Message::Edit(EditCommand::Undo) => post(WM_UNDO, 0, 0)?,
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::lines::Button;

    fn keys(key: &str) -> Result<Result<u16, char>, String> {
        Ok(match key {
            "return" => Ok(0x0D),
            "a" => Ok(0x41),
            "." => Err('.'),
            _ => Ok(0x20),
        })
    }

    fn down(key: &str) -> PlannedEvent {
        PlannedEvent::KeyDown { key: key.into() }
    }

    fn up(key: &str) -> PlannedEvent {
        PlannedEvent::KeyUp { key: key.into() }
    }

    #[test]
    fn text_becomes_characters_and_keys_become_key_messages() {
        let events = [
            PlannedEvent::Unicode { text: "hi".into() },
            down("return"),
            up("return"),
            down("."),
        ];
        assert_eq!(
            messages(&events, keys).unwrap(),
            [
                Message::Char('h' as u16),
                Message::Char('i' as u16),
                Message::KeyDown(0x0D),
                Message::KeyUp(0x0D),
                Message::Char('.' as u16),
            ]
        );
    }

    #[test]
    fn text_shortcuts_become_edit_commands_without_holding_ctrl() {
        let events = [down("ctrl"), down("a"), up("a"), up("ctrl")];
        assert_eq!(
            messages(&events, keys).unwrap(),
            [Message::Edit(EditCommand::SelectAll)]
        );
    }

    #[test]
    fn other_shortcuts_are_refused_with_a_hint() {
        let events = [down("ctrl"), down("n")];
        assert_eq!(messages(&events, keys), Err(OTHER_SHORTCUT.into()));
        let events = [down("ctrl"), down("shift"), down("a")];
        assert_eq!(messages(&events, keys), Err(OTHER_SHORTCUT.into()));
    }

    type Sends = Vec<((f64, f64), Vec<Message>)>;

    #[derive(Default)]
    struct Sent(std::rc::Rc<std::cell::RefCell<Sends>>);

    impl Control for Sent {
        fn send(&mut self, _: TargetBinding, at: (f64, f64), m: &[Message]) -> Result<(), String> {
            self.0.borrow_mut().push((at, m.to_vec()));
            Ok(())
        }
    }

    struct Passed(std::rc::Rc<std::cell::Cell<usize>>);

    impl Input for Passed {
        fn name(&self) -> &'static str {
            "inner"
        }
        fn post(
            &mut self,
            _: &[PlannedEvent],
            _: Mode,
            _: Option<TargetBinding>,
        ) -> Result<&'static str, String> {
            self.0.set(self.0.get() + 1);
            Ok("inner")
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

    fn target() -> TargetBinding {
        TargetBinding {
            pid: 7,
            start_time: 1,
        }
    }

    fn click_at(x: f64, y: f64) -> Vec<PlannedEvent> {
        vec![
            PlannedEvent::MouseMove { x, y },
            PlannedEvent::MouseDown {
                button: Button::Left,
            },
            PlannedEvent::MouseUp {
                button: Button::Left,
            },
        ]
    }

    #[test]
    fn typing_after_a_click_goes_to_the_clicked_control() {
        let sent = Sent::default();
        let log = sent.0.clone();
        let passed = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut input = BackgroundTyping::new(Box::new(Passed(passed.clone())), sent);
        input
            .post(&click_at(40.0, 50.0), Mode::Background, Some(target()))
            .unwrap();
        let typed = [PlannedEvent::Unicode { text: "ok".into() }];
        assert_eq!(
            input.post(&typed, Mode::Background, Some(target())),
            Ok("background-control")
        );
        assert_eq!(passed.get(), 1, "the click went the usual way");
        assert_eq!(log.borrow()[0].0, (40.0, 50.0));
    }

    #[test]
    fn without_a_click_or_outside_background_nothing_changes() {
        let passed = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut input = BackgroundTyping::new(Box::new(Passed(passed.clone())), Sent::default());
        let typed = [PlannedEvent::Unicode { text: "ok".into() }];
        input
            .post(&typed, Mode::Background, Some(target()))
            .unwrap();
        input.post(&click_at(1.0, 1.0), Mode::Drive, None).unwrap();
        input.post(&typed, Mode::Drive, None).unwrap();
        assert_eq!(passed.get(), 3);
    }
}
