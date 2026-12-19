//! An editable document is a text field to the brain.
//!
//! Windows 11 Notepad (and other rich text editors) show their text area to
//! UI Automation as a Document, where the old Notepad showed an Edit.
//! Upstream's client lists every Document as `document`, which the brain
//! never takes for a text field, because a web page is one too. So after a
//! click in Notepad's text area the brain cannot name what has keyboard
//! focus, and asks the user before typing any text with a space.
//!
//! A Document whose ValuePattern can be written is one the user types into:
//! the element table lists it as `field`. Acting on it goes to upstream as
//! the `document` it read, since upstream finds the element it acts on by
//! its role.

use freefall_client_core::backend::{Accessibility, AxAction};
use freefall_client_core::privacy::{AxNode, TargetBinding};
use freefall_client_core::protocol::AxElement;

const DOCUMENT: &str = "document";
const FIELD: &str = "field";

/// Screen rectangles `[x, y, w, h]` of the writable documents of a process.
pub type FindWritable = Box<dyn FnMut(TargetBinding) -> Vec<[f64; 4]>>;

pub struct EditableDocuments {
    inner: Box<dyn Accessibility>,
    find_writable: FindWritable,
    /// Frame rectangles of the documents last listed as fields.
    relabelled: Vec<[i64; 4]>,
}

impl EditableDocuments {
    pub fn new(inner: Box<dyn Accessibility>, find_writable: FindWritable) -> Self {
        Self {
            inner,
            find_writable,
            relabelled: Vec::new(),
        }
    }
}

impl Accessibility for EditableDocuments {
    fn tree(
        &mut self,
        target: TargetBinding,
        region: [f64; 4],
        frame: [u32; 2],
    ) -> Result<Vec<AxNode>, String> {
        let mut nodes = self.inner.tree(target, region, frame)?;
        self.relabelled.clear();
        if has_document(&nodes) {
            let writable: Vec<[i64; 4]> = (self.find_writable)(target)
                .into_iter()
                .map(|screen| frame_rect(screen, region, frame))
                .collect();
            relabel(&mut nodes, &writable, &mut self.relabelled);
        }
        Ok(nodes)
    }

    fn act(
        &mut self,
        target: TargetBinding,
        element: &AxElement,
        action: &AxAction,
    ) -> Result<&'static str, String> {
        let at = [element.x, element.y, element.w, element.h];
        if element.role == FIELD && self.relabelled.iter().any(|r| same_rect(*r, at)) {
            let as_read = AxElement {
                role: DOCUMENT.into(),
                ..element.clone()
            };
            return self.inner.act(target, &as_read, action);
        }
        self.inner.act(target, element, action)
    }
}

/// The frame pixels of a screen rectangle, as upstream maps element rects.
pub(crate) fn frame_rect(screen: [f64; 4], region: [f64; 4], frame: [u32; 2]) -> [i64; 4] {
    let sx = f64::from(frame[0]) / region[2];
    let sy = f64::from(frame[1]) / region[3];
    [
        ((screen[0] - region[0]) * sx).round() as i64,
        ((screen[1] - region[1]) * sy).round() as i64,
        (screen[2] * sx).round() as i64,
        (screen[3] * sy).round() as i64,
    ]
}

fn has_document(nodes: &[AxNode]) -> bool {
    nodes
        .iter()
        .any(|n| n.role == DOCUMENT || has_document(&n.children))
}

/// List each document at a writable rectangle as a field, and note where.
fn relabel(nodes: &mut [AxNode], writable: &[[i64; 4]], relabelled: &mut Vec<[i64; 4]>) {
    for node in nodes {
        if node.role == DOCUMENT
            && !node.secure
            && writable.iter().any(|w| same_rect(*w, node.rect))
        {
            node.role = FIELD.into();
            relabelled.push(node.rect);
        }
        relabel(&mut node.children, writable, relabelled);
    }
}

/// Upstream's own tolerance for one element seen twice.
pub(crate) fn same_rect(a: [i64; 4], b: [i64; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1)
}

#[cfg(windows)]
pub use windows_impl::{writable, writable_documents};

#[cfg(windows)]
mod windows_impl {
    use freefall_client_core::privacy::TargetBinding;
    use freefall_windows::win::probe;
    use freefall_windows::winlist;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationValuePattern,
        TreeScope_Descendants, UIA_ControlTypePropertyId, UIA_DocumentControlTypeId,
        UIA_ValuePatternId,
    };

    /// The element's ValuePattern can be written: one the user types into.
    pub fn writable(element: &IUIAutomationElement) -> bool {
        // SAFETY: plain property reads of a live element.
        unsafe {
            element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .and_then(|v| v.CurrentIsReadOnly())
                .is_ok_and(|read_only| !read_only.as_bool())
        }
    }

    /// Screen rectangles of the target's documents whose ValuePattern is
    /// writable, read from the target's own windows only, as upstream reads
    /// its table. Nothing on failure: the documents stay documents.
    pub fn writable_documents(target: TargetBinding) -> Vec<[f64; 4]> {
        read(target).unwrap_or_default()
    }

    fn read(target: TargetBinding) -> windows::core::Result<Vec<[f64; 4]>> {
        // SAFETY: COM calls on this thread, where upstream's UIA backend
        // already runs; each window is the target's, checked below.
        unsafe {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let documents = uia.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_DocumentControlTypeId.0),
            )?;
            let mut found = Vec::new();
            for (hwnd, _) in winlist::paint_order(&probe::windows(), target) {
                let (pid, root) = probe::owner_of(probe::hwnd(hwnd));
                if pid != target.pid {
                    continue;
                }
                let Ok(window) = uia.ElementFromHandle(probe::hwnd(root)) else {
                    continue;
                };
                let Ok(all) = window.FindAll(TreeScope_Descendants, &documents) else {
                    continue;
                };
                for i in 0..all.Length().unwrap_or(0) {
                    let Ok(document) = all.GetElement(i) else {
                        continue;
                    };
                    if writable(&document)
                        && let Ok(r) = document.CurrentBoundingRectangle()
                    {
                        found.push([
                            f64::from(r.left),
                            f64::from(r.top),
                            f64::from(r.right - r.left),
                            f64::from(r.bottom - r.top),
                        ]);
                    }
                }
            }
            Ok(found)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(role: &str, rect: [i64; 4]) -> AxNode {
        AxNode {
            role: role.into(),
            title: Some("Text editor".into()),
            label: None,
            placeholder: None,
            id: None,
            value: None,
            enabled: true,
            secure: false,
            owner: None,
            dialog: false,
            rect,
            children: Vec::new(),
        }
    }

    #[test]
    fn a_writable_document_is_listed_as_a_field() {
        let mut window = node("window", [0, 0, 800, 600]);
        window.children = vec![
            node(DOCUMENT, [10, 80, 700, 400]),
            node(DOCUMENT, [10, 500, 50, 50]),
        ];
        let mut nodes = vec![window];
        let mut relabelled = Vec::new();
        relabel(&mut nodes, &[[10, 81, 700, 399]], &mut relabelled);
        let roles: Vec<&str> = nodes[0].children.iter().map(|n| n.role.as_str()).collect();
        assert_eq!(roles, [FIELD, DOCUMENT]);
        assert_eq!(relabelled, [[10, 80, 700, 400]]);
    }

    #[test]
    fn a_screen_rect_maps_to_frame_pixels_as_upstream_does() {
        assert_eq!(
            frame_rect(
                [110.0, 60.0, 200.0, 100.0],
                [100.0, 50.0, 1000.0, 500.0],
                [500, 250]
            ),
            [5, 5, 100, 50]
        );
    }

    struct Recorder(std::rc::Rc<std::cell::RefCell<Vec<String>>>);

    impl Accessibility for Recorder {
        fn tree(
            &mut self,
            _: TargetBinding,
            _: [f64; 4],
            _: [u32; 2],
        ) -> Result<Vec<AxNode>, String> {
            Ok(vec![node(DOCUMENT, [0, 0, 100, 100])])
        }
        fn act(
            &mut self,
            _: TargetBinding,
            e: &AxElement,
            _: &AxAction,
        ) -> Result<&'static str, String> {
            self.0.borrow_mut().push(e.role.clone());
            Ok("ax-focus")
        }
    }

    #[test]
    fn acting_on_a_relabelled_field_reaches_upstream_as_the_document_it_read() {
        let roles = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut ax = EditableDocuments::new(
            Box::new(Recorder(roles.clone())),
            Box::new(|_| vec![[0.0, 0.0, 100.0, 100.0]]),
        );
        let target = TargetBinding {
            pid: 1,
            start_time: 1,
        };
        let listed = ax
            .tree(target, [0.0, 0.0, 100.0, 100.0], [100, 100])
            .unwrap();
        assert_eq!(listed[0].role, FIELD);
        let element = AxElement {
            n: Some(1),
            role: FIELD.into(),
            title: Some("Text editor".into()),
            label: None,
            placeholder: None,
            id: None,
            value: None,
            enabled: None,
            dialog: None,
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        };
        ax.act(target, &element, &AxAction::Focus).unwrap();
        assert_eq!(*roles.borrow(), [DOCUMENT]);
    }
}
