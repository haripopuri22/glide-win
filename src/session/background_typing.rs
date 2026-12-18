//! Multitask: Background typing that lands while the user works elsewhere.
//!
//! In Background mode glide acts in one app through window messages, never
//! the user's mouse or keyboard, so both can work at once. Freefall posts
//! keys to the app's focused control, but an app that isn't in front has
//! none (Windows reports no focus), so the keys go to its main window and
//! are lost: typing into Notepad behind another app did nothing.
//!
//! glide sends them to the control the task last clicked instead: the
//! app's child window under that point. Before any click, text (not other
//! keys) goes to the app's only text field, when it has exactly one and the
//! task has not acted on an element. Clicks go the same way: to the
//! app's control at the point, even when the user's own window covers it
//! (Freefall's click goes to whatever window is on top there, and refuses
//! when that isn't the app). It also gives the common text
//! shortcuts their edit messages, which need no held Ctrl: Ctrl+A, C, V, X
//! and Z. Other shortcuts are refused with a hint, as Freefall does.

use freefall_client_core::backend::{Accessibility, AxAction, Input};
use freefall_client_core::lines::Button;
use freefall_client_core::plan::PlannedEvent;
use freefall_client_core::privacy::{AxNode, TargetBinding};
use freefall_client_core::protocol::AxElement;
use freefall_client_core::protocol::Mode;
use std::sync::{Arc, Mutex};

/// A message for the control: what Windows would send it for these keys.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Char(u16),
    KeyDown(u16),
    KeyUp(u16),
    Edit(EditCommand),
    /// A button pressed or released at the batch's point (true: down).
    Button {
        right: bool,
        down: bool,
    },
    /// A wheel turn at the batch's point, in the plan's notches.
    Wheel {
        horizontal: bool,
        notches: i16,
    },
}

/// The point and wheel turns of a plain scroll batch: one point, then
/// scrolls. None for anything else.
pub fn scroll(events: &[PlannedEvent]) -> Option<((f64, f64), Vec<Message>)> {
    let mut at = None;
    let mut turns = Vec::new();
    for event in super::long_scroll::in_steps(events) {
        match event {
            PlannedEvent::MouseMove { x, y } if turns.is_empty() => at = Some((x, y)),
            PlannedEvent::Scroll { dx, dy } => {
                for (horizontal, notches) in [(false, dy), (true, dx)] {
                    if notches != 0 {
                        let notches = i16::try_from(notches).ok()?;
                        turns.push(Message::Wheel {
                            horizontal,
                            notches,
                        });
                    }
                }
            }
            PlannedEvent::Sleep { .. } => {}
            _ => return None,
        }
    }
    (!turns.is_empty()).then_some((at?, turns))
}

/// The point and button messages of a plain click batch: one point, then
/// presses and releases (a click, a double click, a right click). None for
/// anything else (drags, scrolls, keys), which goes the usual way.
pub fn click(events: &[PlannedEvent]) -> Option<((f64, f64), Vec<Message>)> {
    let mut at = None;
    let mut buttons = Vec::new();
    for event in events {
        match event {
            PlannedEvent::MouseMove { x, y } if buttons.is_empty() => at = Some((*x, *y)),
            PlannedEvent::MouseDown { button } | PlannedEvent::MouseUp { button } => {
                let right = match button {
                    Button::Left => false,
                    Button::Right => true,
                    _ => return None,
                };
                let down = matches!(event, PlannedEvent::MouseDown { .. });
                buttons.push(Message::Button { right, down });
            }
            PlannedEvent::Sleep { .. } => {}
            _ => return None,
        }
    }
    let presses = buttons
        .iter()
        .filter(|b| matches!(b, Message::Button { down: true, .. }))
        .count();
    (presses > 0 && presses * 2 == buttons.len()).then_some((at?, buttons))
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

/// A batch's keys and pauses, when it holds nothing else but pointer moves.
/// In Background the pointer never moves, so a move in a typing batch
/// changes nothing: the keys still go to the control last clicked, which is
/// the focus glide reports.
fn typing_only(events: &[PlannedEvent]) -> Option<Vec<PlannedEvent>> {
    let keys: Vec<PlannedEvent> = events
        .iter()
        .filter(|e| !matches!(e, PlannedEvent::MouseMove { .. }))
        .cloned()
        .collect();
    let only_keys = keys
        .iter()
        .all(|e| is_typing(e) || matches!(e, PlannedEvent::Sleep { .. }));
    (only_keys && keys.iter().any(is_typing)).then_some(keys)
}

/// The messages for a batch of keys, with this keyboard's layout.
fn key_messages(events: &[PlannedEvent]) -> Result<Vec<Message>, String> {
    messages(events, |key| {
        Ok(match freefall_windows::keys::virtual_key(key)? {
            freefall_windows::keys::Vk::Code(code) => Ok(code),
            freefall_windows::keys::Vk::NeedsLayout(ch) => Err(ch),
        })
    })
}

/// Only characters and edit commands: nothing a key press could press or
/// move elsewhere.
fn only_text(messages: &[Message]) -> bool {
    messages
        .iter()
        .all(|m| matches!(m, Message::Char(_) | Message::Edit(_)))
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
    /// `expected`, when given, is the control the keys were checked for:
    /// nothing is sent if another control is at the point by now.
    fn send(
        &mut self,
        target: TargetBinding,
        at: (f64, f64),
        expected: Option<isize>,
        messages: &[Message],
    ) -> Result<(), String>;

    /// The plain text field at this point (its control), when the target
    /// keeps no keyboard focus on another control.
    fn field_at(&mut self, target: TargetBinding, at: (f64, f64)) -> Option<FieldNow>;
}

/// Where keys go: a point, and the control checked there, if any.
type KeysGo = ((f64, f64), Option<isize>);

/// The text field at a point as it is now: its control, and whether the
/// app's own keyboard focus is on it (then any key belongs there).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldNow {
    pub control: isize,
    pub has_focus: bool,
}

/// Where Background's typing goes: the control the task last clicked, or
/// before any click the app's only text field. The focus report looks the
/// field up (once a frame, after the element table) and the keys go only
/// to the field it reported, so the gate always judges where the keys go.
/// Each app the task works in keeps its own.
#[derive(Clone, Default)]
pub struct TypingPoint(Arc<Mutex<Apps>>);

/// A text field found for typing: a point in it, and its control (a
/// window handle), so the keys reach that very control and no other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Field {
    pub at: (f64, f64),
    pub control: isize,
}

/// Said for keys other than text before a click: only text and the edit
/// shortcuts go to the app's only field unasked, since a Return or Tab key
/// may belong elsewhere. (Text holding a newline or tab is still text: as a
/// character posted to the field it cannot press a dialog's button.)
const CLICK_FIRST: &str = "bad_command: in background mode, before any click only text and ctrl+a/c/v/x/z go to the app's text field; click the control first to press other keys";

/// Said when the field the gate judged is gone by the time its keys come.
const FIELD_GONE: &str = "focus_changed: the text field reported for these keys is gone (a dialog took the focus, or the window moved); nothing was typed";

#[derive(Default)]
struct Places {
    clicked: Option<(f64, f64)>,
    reported_field: Option<Field>,
    /// The task pressed or focused an element since its last click: the
    /// focus may be there now, so the field is not used until a click.
    acted_on_element: bool,
}

#[derive(Default)]
struct Apps(std::collections::HashMap<u32, Places>);

impl Apps {
    fn of(&mut self, app: u32) -> &mut Places {
        self.0.entry(app).or_default()
    }
}

impl TypingPoint {
    /// For the focus report: the point the next keys go to in `app` (its
    /// process id). Before a click, `find_field` looks the field up afresh,
    /// with no lock held, and the answer is kept for the keys.
    pub fn report(
        &self,
        app: u32,
        find_field: impl FnOnce() -> Option<Field>,
    ) -> Option<(f64, f64)> {
        {
            let mut places = self.lock();
            let places = places.of(app);
            if places.clicked.is_some() || places.acted_on_element {
                return places.clicked;
            }
        }
        let field = find_field();
        self.lock().of(app).reported_field = field;
        field.map(|f| f.at)
    }

    /// For the keys: the point clicked, or else the field last reported,
    /// when `field_at` still finds that very control at its point with
    /// nothing else holding the focus; for text only, unless the app's focus
    /// is on the field itself. An error otherwise: the gate judged that
    /// field, so the keys go nowhere else. None when neither (the keys go
    /// the usual way).
    fn for_keys(
        &self,
        app: u32,
        text_only: bool,
        field_at: impl FnOnce((f64, f64)) -> Option<FieldNow>,
    ) -> Result<Option<KeysGo>, String> {
        let (clicked, field) = {
            let mut places = self.lock();
            let places = places.of(app);
            let field = places.reported_field.filter(|_| !places.acted_on_element);
            (places.clicked, field)
        };
        let field = match (clicked, field) {
            (Some(at), _) => return Ok(Some((at, None))),
            (None, None) => return Ok(None),
            (None, Some(field)) => field,
        };
        match field_at(field.at) {
            Some(now) if now.control != field.control => Err(FIELD_GONE.into()),
            None => Err(FIELD_GONE.into()),
            Some(now) if text_only || now.has_focus => Ok(Some((field.at, Some(field.control)))),
            Some(_) => Err(CLICK_FIRST.into()),
        }
    }

    /// The task pressed or focused an element of `app`.
    fn element_acted(&self, app: u32) {
        let mut places = self.lock();
        let places = places.of(app);
        places.acted_on_element = true;
        places.reported_field = None;
    }

    fn clicked(&self, app: u32) -> Option<(f64, f64)> {
        self.lock().of(app).clicked
    }

    fn set_clicked(&self, app: u32, at: Option<(f64, f64)>) {
        let mut places = self.lock();
        let places = places.of(app);
        if at.is_some() && at != places.clicked {
            places.acted_on_element = false;
        }
        places.clicked = at;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Apps> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The accessibility backend, telling the typing point when the task acts
/// on an element (press, focus, insert): the focus may have moved there.
pub struct ElementActions {
    inner: Box<dyn Accessibility>,
    point: TypingPoint,
}

impl ElementActions {
    pub fn new(inner: Box<dyn Accessibility>, point: TypingPoint) -> Self {
        Self { inner, point }
    }
}

impl Accessibility for ElementActions {
    fn tree(
        &mut self,
        target: TargetBinding,
        region: [f64; 4],
        frame: [u32; 2],
    ) -> Result<Vec<AxNode>, String> {
        self.inner.tree(target, region, frame)
    }

    fn act(
        &mut self,
        target: TargetBinding,
        element: &AxElement,
        action: &AxAction,
    ) -> Result<&'static str, String> {
        let acted = self.inner.act(target, element, action);
        if acted.is_ok() {
            self.point.element_acted(target.pid);
        }
        acted
    }
}

/// The input backend, typing in Background into the control last clicked.
pub struct BackgroundTyping<C> {
    inner: Box<dyn Input>,
    control: C,
    point: TypingPoint,
}

impl<C: Control> BackgroundTyping<C> {
    pub fn new(inner: Box<dyn Input>, control: C) -> Self {
        Self {
            inner,
            control,
            point: TypingPoint::default(),
        }
    }

    /// Where typing goes next, for the focus report.
    pub fn typing_point(&self) -> TypingPoint {
        self.point.clone()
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
        let typing = typing_only(events);
        if let (Mode::Background, Some(target)) = (mode, target) {
            if let Some((at, buttons)) = click(events) {
                self.control.send(target, at, None, &buttons)?;
                self.point.set_clicked(target.pid, Some(at));
                return Ok("background-control");
            }
            if let Some((at, turns)) = scroll(events) {
                self.control.send(target, at, None, &turns)?;
                return Ok("background-control");
            }
            if let Some(keys) = typing {
                let messages = key_messages(&keys);
                let text_only = messages.as_deref().is_ok_and(only_text);
                let control = &mut self.control;
                let at = self
                    .point
                    .for_keys(target.pid, text_only, |at| control.field_at(target, at))?;
                if let Some((at, expected)) = at {
                    self.control.send(target, at, expected, &messages?)?;
                    return Ok("background-control");
                }
            }
        }
        let posted = self.inner.post(events, mode, target)?;
        if let Some(app) = target.map(|t| t.pid) {
            self.point
                .set_clicked(app, last_click(events, self.point.clicked(app)));
        }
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

/// The bound app's deepest child window under a screen point, with the
/// point in its client coordinates: the control Background input reaches.
#[cfg(windows)]
pub fn control_at(
    target: TargetBinding,
    (x, y): (f64, f64),
) -> Result<
    (
        windows::Win32::Foundation::HWND,
        windows::Win32::Foundation::POINT,
    ),
    String,
> {
    use freefall_windows::win::probe;
    use freefall_windows::winlist;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::WindowsAndMessaging::{
        CWP_SKIPINVISIBLE, CWP_SKIPTRANSPARENT, ChildWindowFromPointEx,
    };

    let top = winlist::paint_order(&probe::windows(), target)
        .into_iter()
        .rev()
        .find(|(_, [left, top, width, height])| {
            x >= *left && y >= *top && x < left + width && y < top + height
        })
        .map(|(h, _)| probe::hwnd(h))
        .ok_or("off_target_window: the clicked point is not in the app")?;
    // SAFETY: plain queries on windows of the bound app.
    unsafe {
        let mut control = top;
        let mut inside: POINT;
        loop {
            let mut point = POINT {
                x: x as i32,
                y: y as i32,
            };
            let _ = ScreenToClient(control, &mut point);
            inside = point;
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
        Ok((control, inside))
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
        expected: Option<isize>,
        messages: &[Message],
    ) -> Result<(), String> {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            PostMessageW, WM_CHAR, WM_COPY, WM_CUT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
            WM_LBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PASTE, WM_RBUTTONDOWN,
            WM_RBUTTONUP, WM_UNDO,
        };

        const EM_SETSEL: u32 = 0x00B1;
        let (x, y) = at;
        let (control, inside) = control_at(target, at)?;
        if expected.is_some_and(|h| h != control.0 as isize) {
            return Err(FIELD_GONE.into());
        }
        // SAFETY: posts to a control of the bound app.
        unsafe {
            let post = |msg: u32, w: usize, l: isize| {
                PostMessageW(Some(control), msg, WPARAM(w), LPARAM(l))
                    .map_err(|e| format!("post: {}", e.message()))
            };
            // Client coordinates of the point in `control`, as mouse messages carry them.
            let at = ((inside.y as u16 as isize) << 16) | (inside.x as u16 as isize);
            for message in messages {
                match message {
                    Message::Button { right, down } => {
                        let (msg, held) = match (right, down) {
                            (false, true) => (WM_LBUTTONDOWN, 0x0001),
                            (false, false) => (WM_LBUTTONUP, 0),
                            (true, true) => (WM_RBUTTONDOWN, 0x0002),
                            (true, false) => (WM_RBUTTONUP, 0),
                        };
                        post(WM_MOUSEMOVE, 0, at)?;
                        post(msg, held, at)?;
                    }
                    Message::Wheel {
                        horizontal,
                        notches,
                    } => {
                        // The signs of upstream's Background wheel messages
                        // (freefall-windows background.rs). Wheel messages
                        // carry screen coordinates.
                        let (msg, sign) = if *horizontal {
                            (WM_MOUSEHWHEEL, -1)
                        } else {
                            (WM_MOUSEWHEEL, 1)
                        };
                        let delta = (sign * i32::from(*notches) * 120).clamp(-32768, 32767) as i16;
                        let screen =
                            (((y as i32) as u16 as isize) << 16) | ((x as i32) as u16 as isize);
                        post(msg, (delta as u16 as usize) << 16, screen)?;
                    }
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

    fn field_at(&mut self, target: TargetBinding, at: (f64, f64)) -> Option<FieldNow> {
        super::focus::field_at(target, at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    const FIELD: Field = Field {
        at: (30.0, 20.0),
        control: 77,
    };

    fn field_at(at: (f64, f64)) -> Field {
        Field { at, control: 77 }
    }

    fn now(control: isize, has_focus: bool) -> FieldNow {
        FieldNow { control, has_focus }
    }

    #[derive(Default)]
    struct Sent(std::rc::Rc<std::cell::RefCell<Sends>>);

    impl Control for Sent {
        fn send(
            &mut self,
            _: TargetBinding,
            at: (f64, f64),
            _: Option<isize>,
            m: &[Message],
        ) -> Result<(), String> {
            self.0.borrow_mut().push((at, m.to_vec()));
            Ok(())
        }

        fn field_at(&mut self, _: TargetBinding, _: (f64, f64)) -> Option<FieldNow> {
            Some(now(FIELD.control, false))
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

    #[test]
    fn a_scroll_at_a_point_is_a_wheel_turn_for_the_control_there() {
        let events = [
            PlannedEvent::MouseMove { x: 40.0, y: 50.0 },
            PlannedEvent::Scroll { dx: 0, dy: -600 },
        ];
        let (at, turns) = scroll(&events).unwrap();
        assert_eq!(at, (40.0, 50.0));
        assert_eq!(
            turns,
            [-273, -273, -54].map(|notches| Message::Wheel {
                horizontal: false,
                notches
            })
        );
        assert!(scroll(&events[1..]).is_none(), "no point, no turn");
        assert!(scroll(&click_at(1.0, 2.0)).is_none());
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
        assert_eq!(passed.get(), 0);
        let typed_ok = vec![Message::Char('o' as u16), Message::Char('k' as u16)];
        assert_eq!(log.borrow()[1], ((40.0, 50.0), typed_ok));
    }

    #[test]
    fn a_pointer_move_in_a_typing_batch_does_not_send_its_keys_elsewhere() {
        let sent = Sent::default();
        let log = sent.0.clone();
        let passed = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut input = BackgroundTyping::new(Box::new(Passed(passed.clone())), sent);
        input
            .post(&click_at(40.0, 50.0), Mode::Background, Some(target()))
            .unwrap();
        let typed = [
            PlannedEvent::MouseMove { x: 90.0, y: 90.0 },
            PlannedEvent::Unicode { text: "a b".into() },
        ];
        assert_eq!(
            input.post(&typed, Mode::Background, Some(target())),
            Ok("background-control")
        );
        assert_eq!(passed.get(), 0);
        assert_eq!(log.borrow()[1].0, (40.0, 50.0));
    }

    #[test]
    fn a_click_goes_to_the_control_at_its_point_even_when_covered() {
        let sent = Sent::default();
        let log = sent.0.clone();
        let passed = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut input = BackgroundTyping::new(Box::new(Passed(passed.clone())), sent);
        input
            .post(&click_at(40.0, 50.0), Mode::Background, Some(target()))
            .unwrap();
        assert_eq!(passed.get(), 0, "not Freefall's on-top click");
        let press = Message::Button {
            right: false,
            down: true,
        };
        let release = Message::Button {
            right: false,
            down: false,
        };
        assert_eq!(log.borrow()[0], ((40.0, 50.0), vec![press, release]));
    }

    #[test]
    fn drags_and_moves_go_the_usual_way() {
        let drag = [
            PlannedEvent::MouseMove { x: 1.0, y: 1.0 },
            PlannedEvent::MouseDown {
                button: Button::Left,
            },
            PlannedEvent::MouseMove { x: 9.0, y: 9.0 },
            PlannedEvent::MouseUp {
                button: Button::Left,
            },
        ];
        assert!(click(&drag).is_none());
        assert!(click(&[PlannedEvent::MouseMove { x: 1.0, y: 1.0 }]).is_none());
    }

    #[test]
    fn typing_before_any_click_goes_to_the_field_the_focus_report_named() {
        let sent = Sent::default();
        let log = sent.0.clone();
        let passed = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut input = BackgroundTyping::new(Box::new(Passed(passed.clone())), sent);
        let typed = [PlannedEvent::Unicode { text: "hi".into() }];
        input
            .post(&typed, Mode::Background, Some(target()))
            .unwrap();
        assert_eq!(passed.get(), 1, "no field reported yet: the usual way");
        let reported = input.typing_point().report(target().pid, || Some(FIELD));
        assert_eq!(reported, Some((30.0, 20.0)));
        assert_eq!(
            input.post(&typed, Mode::Background, Some(target())),
            Ok("background-control")
        );
        assert_eq!(log.borrow()[0].0, (30.0, 20.0));
    }

    #[test]
    fn a_click_wins_over_the_field() {
        let sent = Sent::default();
        let log = sent.0.clone();
        let passed = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut input = BackgroundTyping::new(Box::new(Passed(passed)), sent);
        input.typing_point().report(target().pid, || Some(FIELD));
        input
            .post(&click_at(40.0, 50.0), Mode::Background, Some(target()))
            .unwrap();
        let typed = [PlannedEvent::Unicode { text: "hi".into() }];
        input
            .post(&typed, Mode::Background, Some(target()))
            .unwrap();
        assert_eq!(log.borrow()[1].0, (40.0, 50.0));
        let looked = std::cell::Cell::new(false);
        let reported = input.typing_point().report(target().pid, || {
            looked.set(true);
            None
        });
        assert_eq!(reported, Some((40.0, 50.0)));
        assert!(!looked.get(), "no search once clicked");
    }

    #[test]
    fn the_keys_go_only_to_the_very_field_reported() {
        let point = TypingPoint::default();
        assert_eq!(
            point.for_keys(7, true, |_| None),
            Ok(None),
            "nothing reported"
        );
        point.report(7, || Some(field_at((5.0, 6.0))));
        assert_eq!(
            point.for_keys(7, true, |_| Some(now(77, false))),
            Ok(Some(((5.0, 6.0), Some(77))))
        );
        assert_eq!(
            point.for_keys(7, true, |_| Some(now(78, false))),
            Err(FIELD_GONE.into()),
            "another field there"
        );
        assert_eq!(
            point.for_keys(7, true, |_| None),
            Err(FIELD_GONE.into()),
            "gone"
        );
        point.report(7, || None);
        assert_eq!(
            point.for_keys(7, true, |_| Some(now(77, false))),
            Ok(None),
            "a fresh report replaces it"
        );
    }

    #[test]
    fn before_a_click_only_text_goes_to_the_field() {
        let point = TypingPoint::default();
        point.report(7, || Some(field_at((5.0, 6.0))));
        assert_eq!(
            point.for_keys(7, false, |_| Some(now(77, false))),
            Err(CLICK_FIRST.into()),
            "a Return with the app's focus nowhere"
        );
        assert_eq!(
            point.for_keys(7, false, |_| Some(now(77, true))),
            Ok(Some(((5.0, 6.0), Some(77)))),
            "any key once the app's own focus is on the field"
        );
        point.set_clicked(7, Some((1.0, 1.0)));
        assert_eq!(
            point.for_keys(7, false, |_| None),
            Ok(Some(((1.0, 1.0), None))),
            "after a click, any key"
        );
        assert!(only_text(&[
            Message::Char('a' as u16),
            Message::Edit(EditCommand::SelectAll)
        ]));
        assert!(!only_text(&[Message::KeyDown(0x0D)]), "a Return key");
    }

    #[test]
    fn after_an_element_action_the_field_waits_for_a_click() {
        let point = TypingPoint::default();
        point.report(7, || Some(field_at((5.0, 6.0))));
        point.element_acted(7);
        assert_eq!(
            point.for_keys(7, true, |_| Some(now(77, false))),
            Ok(None),
            "the usual way"
        );
        let looked = std::cell::Cell::new(false);
        point.report(7, || {
            looked.set(true);
            None
        });
        assert!(!looked.get(), "no lookup until a click");
        point.set_clicked(7, Some((1.0, 1.0)));
        assert_eq!(
            point.for_keys(7, true, |_| None),
            Ok(Some(((1.0, 1.0), None)))
        );
    }

    #[test]
    fn each_app_keeps_its_own_place() {
        let point = TypingPoint::default();
        point.set_clicked(7, Some((3.0, 4.0)));
        assert_eq!(
            point.for_keys(8, true, |_| Some(now(77, false))),
            Ok(None),
            "not app 7's click"
        );
        assert_eq!(
            point.report(8, || Some(field_at((1.0, 2.0)))),
            Some((1.0, 2.0))
        );
        assert_eq!(
            point.for_keys(7, true, |_| None),
            Ok(Some(((3.0, 4.0), None))),
            "back in app 7"
        );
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
