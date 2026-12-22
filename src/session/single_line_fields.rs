//! A native single-line text box is a `textfield` to the brain.
//!
//! Upstream's Windows client lists every UI Automation Edit as `field`:
//! one-line boxes, multi-line editors and, through `editable_documents`,
//! whole documents alike. The Mac tells them apart (AXTextField or
//! AXTextArea), and the brain's safety gate lets only a one-line field skip
//! its decision for a plain `type #N` or `press #N`.
//!
//! An element is listed as `textfield` only when a native Win32 Edit window
//! of the target, visible, neither multi-line nor a password box, sits at
//! its very rectangle and its UI Automation id is that window's control
//! number, as UI Automation names a Win32 control. A web page's input is no
//! Edit window, so it stays a `field`. Acting on a `textfield` goes to
//! upstream as the `field` it read, since upstream finds the element it acts
//! on by its role.
//!
//! `type #N "text"` into a `textfield` leaves exactly that text in it, as on
//! the Mac, where focusing a one-line field selects what it holds. Upstream
//! adds the text to what is there, so a second search typed into the same
//! box read "applebread", and the model retried until its turns ran out.
//! Focusing one (`press #N`, `focus #N`) selects what it holds too, so a
//! plain `type` or a paste after it replaces the text: a Win32 Edit leaves
//! its caret at the start and may not take Ctrl+A.

use freefall_client_core::backend::{Accessibility, AxAction};
use freefall_client_core::privacy::{AxNode, TargetBinding};
use freefall_client_core::protocol::AxElement;

use super::editable_documents::{frame_rect, same_rect};

const FIELD: &str = "field";
pub const TEXTFIELD: &str = "textfield";

/// A visible single-line Win32 Edit window of the target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NativeEdit {
    /// Screen rectangle `[x, y, w, h]`.
    pub rect: [f64; 4],
    /// Its control number (`GetDlgCtrlID`).
    pub control_id: i32,
    /// Its window handle, to set its text.
    pub window: isize,
}

/// The target's native one-line Edit windows, and what is done to them.
pub trait NativeEdits {
    /// The target's visible, writable, one-line Edits, password boxes left out.
    fn find(&mut self, target: TargetBinding) -> Vec<NativeEdit>;
    /// Set the text of the target's Edit `window`, if it still is one.
    fn set_text(&mut self, target: TargetBinding, window: isize, text: &str) -> Result<(), String>;
    /// Select all the text of the target's Edit `window`, if it still is
    /// one, as focusing it on the Mac does.
    fn select_all(&mut self, target: TargetBinding, window: isize);
}

/// How upstream refuses to focus in Background mode.
const BACKGROUND_FOCUS: &str = "background_focus";

/// A listed edit: its frame rectangle, control number and window.
type Listed = ([i64; 4], String, isize);

pub struct SingleLineFields {
    inner: Box<dyn Accessibility>,
    edits: Box<dyn NativeEdits>,
    /// The edits the last tree listed as textfields.
    listed: Vec<Listed>,
}

impl SingleLineFields {
    pub fn new(inner: Box<dyn Accessibility>, edits: Box<dyn NativeEdits>) -> Self {
        Self {
            inner,
            edits,
            listed: Vec::new(),
        }
    }

    /// The window of the listed edit `element` is, if it is one.
    fn window_of(&self, element: &AxElement) -> Option<isize> {
        let rect = [element.x, element.y, element.w, element.h];
        self.listed
            .iter()
            .find(|(at, id, _)| same_rect(*at, rect) && element.id.as_deref() == Some(id.as_str()))
            .map(|(_, _, window)| *window)
    }
}

impl Accessibility for SingleLineFields {
    fn tree(
        &mut self,
        target: TargetBinding,
        region: [f64; 4],
        frame: [u32; 2],
    ) -> Result<Vec<AxNode>, String> {
        let mut nodes = self.inner.tree(target, region, frame)?;
        self.listed.clear();
        if has_field(&nodes) {
            self.listed = self
                .edits
                .find(target)
                .into_iter()
                .map(|e| {
                    (
                        frame_rect(e.rect, region, frame),
                        e.control_id.to_string(),
                        e.window,
                    )
                })
                .collect();
            let edits: Vec<([i64; 4], String)> = self
                .listed
                .iter()
                .map(|(rect, id, _)| (*rect, id.clone()))
                .collect();
            mark(&mut nodes, &edits);
        }
        Ok(nodes)
    }

    fn act(
        &mut self,
        target: TargetBinding,
        element: &AxElement,
        action: &AxAction,
    ) -> Result<&'static str, String> {
        if element.role != TEXTFIELD {
            return self.inner.act(target, element, action);
        }
        let as_read = AxElement {
            role: FIELD.into(),
            ..element.clone()
        };
        match (action, self.window_of(element)) {
            (AxAction::Insert(text), Some(window)) => {
                // Focused first, as `type #N` promises, so a key pressed next
                // goes to it. Only Background's refusal is passed over (it
                // would take the foreground); the text is set all the same.
                if let Err(why) = self.inner.act(target, &as_read, &AxAction::Focus)
                    && !why.starts_with(BACKGROUND_FOCUS)
                {
                    return Err(why);
                }
                self.edits.set_text(target, window, text)?;
                Ok("ax-value")
            }
            (AxAction::Focus | AxAction::Press, Some(window)) => {
                // Selected after Background's refusal too: the selection
                // needs no foreground, and the refusal still goes back.
                let focused = self.inner.act(target, &as_read, action);
                let select = match &focused {
                    Ok(_) => true,
                    Err(why) => why.starts_with(BACKGROUND_FOCUS),
                };
                if select {
                    self.edits.select_all(target, window);
                }
                focused
            }
            _ => self.inner.act(target, &as_read, action),
        }
    }
}

fn has_field(nodes: &[AxNode]) -> bool {
    nodes
        .iter()
        .any(|n| n.role == FIELD || has_field(&n.children))
}

/// List each field that is one of `edits` (frame rectangle, control number)
/// as a textfield.
fn mark(nodes: &mut [AxNode], edits: &[([i64; 4], String)]) {
    for node in nodes {
        if node.role == FIELD && !node.secure && is_native_edit(node, edits) {
            node.role = TEXTFIELD.into();
        }
        mark(&mut node.children, edits);
    }
}

fn is_native_edit(node: &AxNode, edits: &[([i64; 4], String)]) -> bool {
    edits
        .iter()
        .any(|(rect, id)| same_rect(*rect, node.rect) && node.id.as_deref() == Some(id.as_str()))
}

#[cfg(windows)]
pub use windows_impl::{Win32Edits, select_all_in_focused_edit};

#[cfg(windows)]
mod windows_impl {
    use super::{NativeEdit, NativeEdits};
    use freefall_client_core::privacy::TargetBinding;
    use freefall_windows::win::probe;
    use freefall_windows::winlist;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, GUITHREADINFO, GWL_STYLE, GetClassNameW, GetDlgCtrlID, GetGUIThreadInfo,
        GetWindowLongW, GetWindowRect, IsWindowVisible, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
        WM_SETTEXT,
    };
    use windows::core::BOOL;

    const ES_MULTILINE: u32 = 0x0004;
    const ES_PASSWORD: u32 = 0x0020;
    const ES_READONLY: u32 = 0x0800;
    const EM_GETPASSWORDCHAR: u32 = 0x00D2;

    /// The target's Edit windows, through Win32.
    pub struct Win32Edits;

    impl NativeEdits for Win32Edits {
        fn find(&mut self, target: TargetBinding) -> Vec<NativeEdit> {
            single_line_edits(target)
        }

        fn set_text(
            &mut self,
            target: TargetBinding,
            window: isize,
            text: &str,
        ) -> Result<(), String> {
            let window = HWND(window as *mut _);
            if !is_targets_plain_edit(window, target) {
                return Err("type_failed: the field is no longer a plain one-line box".into());
            }
            set_edit_text(window, text)
        }

        fn select_all(&mut self, target: TargetBinding, window: isize) {
            let window = HWND(window as *mut _);
            // EM_SETSEL 0, -1. Nothing is lost if it is not taken: the
            // field keeps its focus and its text.
            if is_targets_plain_edit(window, target) {
                let _ = send(window, EM_SETSEL, 0, -1);
            }
        }
    }

    /// Still the target's plain one-line Edit: the app may have closed it,
    /// with its handle given to another window, or made it a password box
    /// or read-only since it was listed.
    fn is_targets_plain_edit(window: HWND, target: TargetBinding) -> bool {
        probe::owner_of(window).0 == target.pid && is_plain_edit(window)
    }

    const EM_SETSEL: u32 = 0x00B1;

    /// Select all the text of the plain one-line Edit with keyboard focus
    /// in the foreground window, if it is one and the target's
    /// (`SelectAllKey`). First a short wait, so the keys just posted have
    /// reached the box.
    pub fn select_all_in_focused_edit(target: Option<TargetBinding>) {
        std::thread::sleep(KEYS_LAND);
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` is sized as the call asks and outlives it.
        if unsafe { GetGUIThreadInfo(0, &mut info) }.is_err() || info.hwndFocus.is_invalid() {
            return;
        }
        let focus = info.hwndFocus;
        let the_targets = target.is_none_or(|t| probe::owner_of(focus).0 == t.pid);
        if the_targets && is_plain_edit(focus) {
            let _ = send(focus, EM_SETSEL, 0, -1);
        }
    }

    /// How long posted keys take to reach the focused window.
    const KEYS_LAND: std::time::Duration = std::time::Duration::from_millis(50);

    /// Send `message`, giving up on a hung window. The result if it was handled.
    fn send(window: HWND, message: u32, wparam: usize, lparam: isize) -> Option<usize> {
        let mut result = 0usize;
        // SAFETY: plain values, or a pointer the caller keeps alive for the
        // call, which returns once the window handled it or the timeout passed.
        let sent = unsafe {
            SendMessageTimeoutW(
                window,
                message,
                WPARAM(wparam),
                LPARAM(lparam),
                SMTO_ABORTIFHUNG,
                SEND_TIMEOUT_MS,
                Some(&mut result),
            )
        };
        (sent.0 != 0).then_some(result)
    }

    const SEND_TIMEOUT_MS: u32 = 2_000;

    /// The target's visible single-line Edit windows, read from its own
    /// windows only. Nothing on failure: its fields stay fields.
    fn single_line_edits(target: TargetBinding) -> Vec<NativeEdit> {
        let mut found: Vec<NativeEdit> = Vec::new();
        for (hwnd, _) in winlist::paint_order(&probe::windows(), target) {
            let (pid, root) = probe::owner_of(probe::hwnd(hwnd));
            if pid != target.pid {
                continue;
            }
            // SAFETY: `collect` runs during the call only, with `found`
            // alive for all of it.
            unsafe {
                let _ = EnumChildWindows(
                    Some(probe::hwnd(root)),
                    Some(collect),
                    LPARAM(&raw mut found as isize),
                );
            }
        }
        found
    }

    unsafe extern "system" fn collect(child: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the Vec `single_line_edits` passed.
        let found = unsafe { &mut *(found.0 as *mut Vec<NativeEdit>) };
        if let Some(edit) = single_line_edit(child) {
            found.push(edit);
        }
        BOOL(1)
    }

    fn single_line_edit(window: HWND) -> Option<NativeEdit> {
        // SAFETY: plain reads of a window handle Windows just gave us.
        unsafe {
            if !is_plain_edit(window) {
                return None;
            }
            let control_id = GetDlgCtrlID(window);
            let mut r = RECT::default();
            if control_id == 0 || GetWindowRect(window, &mut r).is_err() {
                return None;
            }
            Some(NativeEdit {
                rect: [
                    f64::from(r.left),
                    f64::from(r.top),
                    f64::from(r.right - r.left),
                    f64::from(r.bottom - r.top),
                ],
                control_id,
                window: window.0 as isize,
            })
        }
    }

    /// A visible, writable, one-line Edit that hides nothing: no password
    /// box, by style or by its password character, and not read-only.
    fn is_plain_edit(window: HWND) -> bool {
        // SAFETY: plain reads of a window handle; the message only asks.
        unsafe {
            if !IsWindowVisible(window).as_bool() || !is_edit_class(window) {
                return false;
            }
            let style = GetWindowLongW(window, GWL_STYLE) as u32;
            if style & (ES_MULTILINE | ES_PASSWORD | ES_READONLY) != 0 {
                return false;
            }
        }
        send(window, EM_GETPASSWORDCHAR, 0, 0) == Some(0)
    }

    /// Set an Edit window's text, as the user's typing would end up: the
    /// app hears it change (EN_CHANGE). Windows carries the text across
    /// processes for WM_SETTEXT.
    fn set_edit_text(window: HWND, text: &str) -> Result<(), String> {
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        match send(window, WM_SETTEXT, 0, wide.as_ptr() as isize) {
            Some(taken) if taken != 0 => Ok(()),
            _ => Err("type_failed: the field did not take the text".into()),
        }
    }

    fn is_edit_class(window: HWND) -> bool {
        let mut class = [0u16; 8];
        // SAFETY: the buffer outlives the call.
        let len = unsafe { GetClassNameW(window, &mut class) };
        usize::try_from(len)
            .ok()
            .and_then(|len| class.get(..len))
            .is_some_and(|name| String::from_utf16_lossy(name).eq_ignore_ascii_case("Edit"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT: [i64; 4] = [10, 20, 200, 24];

    fn field(id: Option<&str>, rect: [i64; 4]) -> AxNode {
        AxNode {
            role: FIELD.into(),
            title: Some("Search for".into()),
            id: id.map(str::to_string),
            enabled: true,
            rect,
            ..AxNode::default()
        }
    }

    fn edits() -> Vec<([i64; 4], String)> {
        vec![(RECT, "1".into())]
    }

    fn marked(mut node: AxNode) -> String {
        let mut nodes = vec![AxNode {
            role: "window".into(),
            children: vec![node.clone()],
            ..AxNode::default()
        }];
        mark(&mut nodes, &edits());
        node = nodes.remove(0).children.remove(0);
        node.role
    }

    #[test]
    fn a_field_on_a_native_edit_with_its_number_is_a_textfield() {
        assert_eq!(marked(field(Some("1"), RECT)), TEXTFIELD);
        assert_eq!(marked(field(Some("1"), [11, 19, 201, 23])), TEXTFIELD);
    }

    #[test]
    fn any_other_field_stays_a_field() {
        assert_eq!(
            marked(field(Some("2"), RECT)),
            FIELD,
            "another control number"
        );
        assert_eq!(marked(field(None, RECT)), FIELD, "no id");
        assert_eq!(
            marked(field(Some("1"), [10, 20, 200, 120])),
            FIELD,
            "another rect"
        );
        let secure = AxNode {
            secure: true,
            ..field(Some("1"), RECT)
        };
        assert_eq!(marked(secure), FIELD);
        let document = AxNode {
            role: "document".into(),
            ..field(Some("1"), RECT)
        };
        assert_eq!(marked(document), "document");
    }

    use std::cell::RefCell;
    use std::rc::Rc;

    const TARGET: TargetBinding = TargetBinding {
        pid: 7,
        start_time: 1,
    };
    const WINDOW: isize = 42;

    /// What upstream and the Edit windows were asked to do, in order.
    type Done = Rc<RefCell<Vec<String>>>;

    /// Upstream: records the role it acts on, or refuses as `refusal` says.
    struct Upstream {
        done: Done,
        refusal: Option<&'static str>,
    }

    impl Accessibility for Upstream {
        fn tree(
            &mut self,
            _: TargetBinding,
            _: [f64; 4],
            _: [u32; 2],
        ) -> Result<Vec<AxNode>, String> {
            Ok(vec![field(Some("1"), RECT)])
        }

        fn act(
            &mut self,
            _: TargetBinding,
            element: &AxElement,
            _: &AxAction,
        ) -> Result<&'static str, String> {
            if let Some(refusal) = self.refusal {
                return Err(refusal.into());
            }
            self.done
                .borrow_mut()
                .push(format!("upstream {}", element.role));
            Ok("ax-focus")
        }
    }

    /// One Edit at `RECT`, control number 1.
    struct OneEdit(Done);

    impl NativeEdits for OneEdit {
        fn find(&mut self, _: TargetBinding) -> Vec<NativeEdit> {
            vec![NativeEdit {
                rect: [10.0, 20.0, 200.0, 24.0],
                control_id: 1,
                window: WINDOW,
            }]
        }

        fn set_text(&mut self, _: TargetBinding, window: isize, text: &str) -> Result<(), String> {
            self.0.borrow_mut().push(format!("set {window} {text}"));
            Ok(())
        }

        fn select_all(&mut self, _: TargetBinding, window: isize) {
            self.0.borrow_mut().push(format!("select {window}"));
        }
    }

    /// The fields over one Edit, its tree read, and what they did.
    fn listed(refusal: Option<&'static str>) -> (SingleLineFields, Done) {
        let done = Done::default();
        let upstream = Upstream {
            done: Rc::clone(&done),
            refusal,
        };
        let mut fields =
            SingleLineFields::new(Box::new(upstream), Box::new(OneEdit(Rc::clone(&done))));
        let nodes = fields
            .tree(TARGET, [0.0, 0.0, 800.0, 600.0], [800, 600])
            .unwrap();
        assert_eq!(nodes[0].role, TEXTFIELD);
        (fields, done)
    }

    fn the_textfield() -> AxElement {
        AxElement {
            role: TEXTFIELD.into(),
            id: Some("1".into()),
            x: 10,
            y: 20,
            w: 200,
            h: 24,
            ..AxElement::default()
        }
    }

    #[test]
    fn a_textfield_is_acted_on_as_the_field_upstream_read() {
        let (mut fields, done) = listed(None);
        let elsewhere = AxElement {
            x: 300,
            ..the_textfield()
        };
        fields.act(TARGET, &elsewhere, &AxAction::Press).unwrap();
        assert_eq!(*done.borrow(), ["upstream field"]);
    }

    #[test]
    fn typing_into_a_textfield_leaves_exactly_that_text() {
        let (mut fields, done) = listed(None);
        let via = fields
            .act(TARGET, &the_textfield(), &AxAction::Insert("bread".into()))
            .unwrap();
        assert_eq!(via, "ax-value");
        assert_eq!(
            *done.borrow(),
            ["upstream field", "set 42 bread"],
            "focused first"
        );
    }

    #[test]
    fn an_element_not_listed_is_typed_into_by_upstream() {
        let (mut fields, done) = listed(None);
        let elsewhere = AxElement {
            x: 300,
            ..the_textfield()
        };
        fields
            .act(TARGET, &elsewhere, &AxAction::Insert("x".into()))
            .unwrap();
        assert_eq!(*done.borrow(), ["upstream field"]);
    }

    #[test]
    fn focusing_a_textfield_selects_what_it_holds() {
        for action in [AxAction::Focus, AxAction::Press] {
            let (mut fields, done) = listed(None);
            assert_eq!(
                fields.act(TARGET, &the_textfield(), &action),
                Ok("ax-focus")
            );
            assert_eq!(*done.borrow(), ["upstream field", "select 42"]);
        }
    }

    #[test]
    fn a_textfield_background_cannot_focus_is_selected_all_the_same() {
        let refusal = "background_focus: would steal the foreground";
        let (mut fields, done) = listed(Some(refusal));
        assert_eq!(
            fields.act(TARGET, &the_textfield(), &AxAction::Focus),
            Err(refusal.into())
        );
        assert_eq!(*done.borrow(), ["select 42"]);
    }

    #[test]
    fn nothing_is_selected_when_focusing_fails() {
        let (mut fields, done) = listed(Some("stale_target: gone"));
        assert!(
            fields
                .act(TARGET, &the_textfield(), &AxAction::Focus)
                .is_err()
        );
        assert!(done.borrow().is_empty());
    }

    #[test]
    fn only_backgrounds_refusal_to_focus_is_passed_over() {
        let typed = |refusal| {
            let (mut fields, _) = listed(Some(refusal));
            fields.act(TARGET, &the_textfield(), &AxAction::Insert("x".into()))
        };
        assert_eq!(
            typed("background_focus: would steal the foreground"),
            Ok("ax-value")
        );
        assert_eq!(
            typed("stale_target: gone"),
            Err("stale_target: gone".into())
        );
    }
}
