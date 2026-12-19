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
}

pub type FindEdits = Box<dyn FnMut(TargetBinding) -> Vec<NativeEdit>>;

pub struct SingleLineFields {
    inner: Box<dyn Accessibility>,
    find_edits: FindEdits,
}

impl SingleLineFields {
    pub fn new(inner: Box<dyn Accessibility>, find_edits: FindEdits) -> Self {
        Self { inner, find_edits }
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
        if has_field(&nodes) {
            let edits: Vec<([i64; 4], String)> = (self.find_edits)(target)
                .into_iter()
                .map(|e| (frame_rect(e.rect, region, frame), e.control_id.to_string()))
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
        if element.role == TEXTFIELD {
            let as_read = AxElement {
                role: FIELD.into(),
                ..element.clone()
            };
            return self.inner.act(target, &as_read, action);
        }
        self.inner.act(target, element, action)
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
pub use windows_impl::single_line_edits;

#[cfg(windows)]
mod windows_impl {
    use super::NativeEdit;
    use freefall_client_core::privacy::TargetBinding;
    use freefall_windows::win::probe;
    use freefall_windows::winlist;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, GWL_STYLE, GetClassNameW, GetDlgCtrlID, GetWindowLongW, GetWindowRect,
        IsWindowVisible,
    };
    use windows::core::BOOL;

    const ES_MULTILINE: u32 = 0x0004;
    const ES_PASSWORD: u32 = 0x0020;

    /// The target's visible single-line Edit windows, read from its own
    /// windows only. Nothing on failure: its fields stay fields.
    pub fn single_line_edits(target: TargetBinding) -> Vec<NativeEdit> {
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
            if !IsWindowVisible(window).as_bool() || !is_edit_class(window) {
                return None;
            }
            let style = GetWindowLongW(window, GWL_STYLE) as u32;
            if style & (ES_MULTILINE | ES_PASSWORD) != 0 {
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
            })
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

    /// The roles upstream was asked to act on.
    struct Records(std::rc::Rc<std::cell::RefCell<Vec<String>>>);

    impl Accessibility for Records {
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
            self.0.borrow_mut().push(element.role.clone());
            Ok("ax")
        }
    }

    #[test]
    fn a_textfield_is_acted_on_as_the_field_upstream_read() {
        let target = TargetBinding {
            pid: 7,
            start_time: 1,
        };
        let one = NativeEdit {
            rect: [10.0, 20.0, 200.0, 24.0],
            control_id: 1,
        };
        let acted = std::rc::Rc::default();
        let upstream = Box::new(Records(std::rc::Rc::clone(&acted)));
        let mut fields = SingleLineFields::new(upstream, Box::new(move |_| vec![one]));
        let nodes = fields
            .tree(target, [0.0, 0.0, 800.0, 600.0], [800, 600])
            .unwrap();
        assert_eq!(nodes[0].role, TEXTFIELD);
        let element = AxElement {
            role: TEXTFIELD.into(),
            ..AxElement::default()
        };
        fields.act(target, &element, &AxAction::Press).unwrap();
        assert_eq!(*acted.borrow(), [FIELD]);
    }
}
