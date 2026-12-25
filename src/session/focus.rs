//! What has keyboard focus, as the brain's safety gate names it.
//!
//! The brain asks before a typed space or Return goes to a focus it cannot
//! name: a space presses a focused button. Freefall's Mac app reports the
//! focused element; upstream's Windows client reports none, so with the
//! full screen shared (no element table) every "type hello world" asked.
//! glide reports the focused element's role and name, the same names the
//! element table uses; in Private mode only the bound app's.
//!
//! In Background, glide types into the bound app's control under the task's
//! last click (`background_typing`), not into the focused element, which is
//! the user's while they work elsewhere. There the report is that control,
//! and only when it is itself a text field: a window that draws its own
//! controls (a browser page, a WPF form) cannot say which of them has focus,
//! so it is not reported and the gate asks. Before the task clicks anything,
//! text goes to the app's only text field, when it has exactly one
//! (Notepad's editor) and keeps no keyboard focus elsewhere, and that field
//! is the report; other keys wait for a click.

use freefall_client_core::Focus;

/// Longest name reported: the gate reads the start of a name.
const MAX_TITLE_CHARS: usize = 100;

/// The role the element table gives this element: a writable document is
/// a field (`editable_documents`), a password field is a secure one.
fn role_of(control_type: i32, writable: bool, password: bool) -> &'static str {
    let role = freefall_windows::uia::role(control_type);
    if password {
        "secure field"
    } else if role == "document" && writable {
        "field"
    } else {
        role
    }
}

/// Whether the control Background types into may be reported: a text field
/// takes a space as text, any other role might press something.
fn reports_as_typing_target(role: &str) -> bool {
    matches!(role, "field" | "secure field")
}

/// The one item, when there is exactly one: with several text fields glide
/// cannot tell which the task means.
fn only_one<T>(mut found: Vec<T>) -> Option<T> {
    if found.len() == 1 { found.pop() } else { None }
}

fn reported(role: &str, name: &str) -> Focus {
    Focus {
        role: role.into(),
        title: name.trim().chars().take(MAX_TITLE_CHARS).collect(),
    }
}

#[cfg(windows)]
pub use windows_impl::{clicked_control, field_at, focused, front_app, sole_text_field};

#[cfg(windows)]
mod windows_impl {
    use freefall_client_core::Focus;
    use freefall_client_core::privacy::TargetBinding;
    use freefall_windows::win::probe;
    use freefall_windows::winlist;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, TreeScope_Descendants,
        UIA_ControlTypePropertyId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId,
    };

    use super::super::background_typing::{Field, FieldNow, control_at};
    use super::super::editable_documents::writable;

    /// The focused element, or None when nothing is focused, it cannot be
    /// read, or in Private mode it is not the bound app's.
    /// The app in front, for a Live lookup on the full screen: its process
    /// as a binding, or None for glide's own windows (the tray, its popover)
    /// or a process that cannot be read.
    pub fn front_app() -> Option<freefall_client_core::privacy::TargetBinding> {
        use freefall_windows::win::probe;
        // SAFETY: a plain query.
        let window = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        if window.is_invalid() {
            return None;
        }
        let (pid, _) = probe::owner_of(window);
        let image = probe::image_path(pid)?;
        if is_glide(&image) {
            return None;
        }
        let start_time = probe::start_time(pid)?;
        Some(freefall_client_core::privacy::TargetBinding { pid, start_time })
    }

    /// Whether `image` is one of glide's own programs.
    fn is_glide(image: &str) -> bool {
        let name = image.rsplit(['\\', '/']).next().unwrap_or(image);
        name.eq_ignore_ascii_case("glide.exe") || name.eq_ignore_ascii_case("glide-tray.exe")
    }

    pub fn focused(target: Option<TargetBinding>) -> Option<Focus> {
        // SAFETY: COM calls on this thread, where upstream's UIA backend
        // already runs; plain property reads of the focused element.
        unsafe {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            let element = uia.GetFocusedElement().ok()?;
            let pid = element.CurrentProcessId().ok()? as u32;
            if target.is_some_and(|t| t.pid != pid) {
                return None;
            }
            describe(&element)
        }
    }

    /// In Background: the bound app's control under the task's last click,
    /// where its typing goes, when that control is a text field. Before any
    /// click, the focused element as `focused` reads it.
    pub fn clicked_control(
        target: Option<TargetBinding>,
        clicked: Option<(f64, f64)>,
    ) -> Option<Focus> {
        let (Some(target), Some(at)) = (target, clicked) else {
            return focused(target);
        };
        let (control, _) = control_at(target, at).ok()?;
        // SAFETY: COM calls on this thread, as in `focused`.
        let focus = unsafe {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            describe(&uia.ElementFromHandle(control).ok()?)?
        };
        super::reports_as_typing_target(&focus.role).then_some(focus)
    }

    /// The middle of the bound app's only visible text field: where
    /// Background types before the task clicks anything. None when the app
    /// has none or several (a password box counts, and is never picked
    /// unclicked), when it keeps keyboard focus on another control (its Tab
    /// or Return belongs there), or when the control at that point is not
    /// the field itself (keys sent there would be lost).
    pub fn sole_text_field(target: TargetBinding) -> Option<Field> {
        let middle = super::only_one(text_fields(target).ok()?)?;
        let now = field_at(target, middle)?;
        Some(Field {
            at: middle,
            control: now.control,
        })
    }

    /// The control at this point (its window handle) and whether the app's
    /// focus is on it, when it is a plain text field of the bound app and
    /// the app keeps no keyboard focus on another control.
    pub fn field_at(target: TargetBinding, at: (f64, f64)) -> Option<FieldNow> {
        let (control, _) = control_at(target, at).ok()?;
        // SAFETY: COM calls on this thread, as in `focused`.
        let usable = unsafe {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            takes_typing(&uia.ElementFromHandle(control).ok()?, false)
        };
        let has_focus = match app_focus(control)? {
            None => false,
            Some(focus) if focus == control => true,
            Some(_) => return None,
        };
        usable.then_some(FieldNow {
            control: control.0 as isize,
            has_focus,
        })
    }

    /// The element is a field typing reaches: enabled and writable, and a
    /// plain text field (or, with `secure_too`, a password box as well).
    fn takes_typing(element: &IUIAutomationElement, secure_too: bool) -> bool {
        let role = describe(element).map(|f| f.role);
        let field = match role.as_deref() {
            Some("field") => true,
            Some("secure field") => secure_too,
            _ => false,
        };
        // SAFETY: plain property reads of a live element.
        let enabled = unsafe { element.CurrentIsEnabled() }.is_ok_and(|e| e.as_bool());
        field && enabled && writable(element)
    }

    /// The window holding the keyboard focus in the control's thread:
    /// `Some(None)` when it holds none (usual for an app behind another
    /// window), None when Windows cannot say.
    fn app_focus(control: HWND) -> Option<Option<HWND>> {
        // SAFETY: plain queries on a window of the bound app.
        unsafe {
            let thread = GetWindowThreadProcessId(control, None);
            let mut info = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            GetGUIThreadInfo(thread, &mut info).ok()?;
            Some((!info.hwndFocus.is_invalid()).then_some(info.hwndFocus))
        }
    }

    /// The middles of the visible, enabled, writable text fields in the
    /// target's own windows, each once (a dialog is found from its owner
    /// window too).
    fn text_fields(target: TargetBinding) -> windows::core::Result<Vec<(f64, f64)>> {
        // SAFETY: COM calls on this thread, as in `focused`; each window is
        // the target's, checked below.
        unsafe {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let of_type = |id: i32| {
                uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(id))
            };
            let text = uia.CreateOrCondition(
                &of_type(UIA_EditControlTypeId.0)?,
                &of_type(UIA_DocumentControlTypeId.0)?,
            )?;
            // Every top-level window of the app, its dialogs included: an
            // owned dialog is not a UIA descendant of its owner.
            let mut windows = Vec::new();
            for (hwnd, _) in winlist::paint_order(&probe::windows(), target) {
                if probe::pid_of(probe::hwnd(hwnd)) == target.pid && !windows.contains(&hwnd) {
                    windows.push(hwnd);
                }
            }
            // Each field once, by identity: a dialog may be found from its
            // owner too, and two fields can share a middle (two maximized
            // windows of one app).
            let mut seen: Vec<IUIAutomationElement> = Vec::new();
            let mut found = Vec::new();
            for hwnd in windows {
                let Ok(window) = uia.ElementFromHandle(probe::hwnd(hwnd)) else {
                    continue;
                };
                let Ok(all) = window.FindAll(TreeScope_Descendants, &text) else {
                    continue;
                };
                for i in 0..all.Length().unwrap_or(0) {
                    let Ok(element) = all.GetElement(i) else {
                        continue;
                    };
                    let visible = element.CurrentIsOffscreen().is_ok_and(|o| !o.as_bool());
                    // A password box counts, so a login form is two fields.
                    if visible
                        && takes_typing(&element, true)
                        && let Ok(r) = element.CurrentBoundingRectangle()
                        && r.right > r.left
                        && r.bottom > r.top
                    {
                        let known = seen
                            .iter()
                            .any(|s| uia.CompareElements(s, &element).is_ok_and(|b| b.as_bool()));
                        if !known {
                            found.push((
                                f64::from(r.left + r.right) / 2.0,
                                f64::from(r.top + r.bottom) / 2.0,
                            ));
                            seen.push(element);
                        }
                    }
                }
            }
            Ok(found)
        }
    }

    fn describe(element: &IUIAutomationElement) -> Option<Focus> {
        // SAFETY: plain property reads of a live element.
        unsafe {
            let control_type = element.CurrentControlType().ok()?.0;
            let password = element.CurrentIsPassword().is_ok_and(|p| p.as_bool());
            let name = element
                .CurrentName()
                .map(|n| n.to_string())
                .unwrap_or_default();
            let role = super::role_of(control_type, writable(element), password);
            Some(super::reported(role, &name))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_windows::uia::control;

    #[test]
    fn background_reports_only_a_text_field_it_types_into() {
        assert!(reports_as_typing_target("field"));
        assert!(reports_as_typing_target("secure field"));
        for other in ["window", "pane", "document", "button", "link"] {
            assert!(!reports_as_typing_target(other), "{other}");
        }
    }

    #[test]
    fn roles_are_the_element_table_s() {
        assert_eq!(role_of(control::EDIT, true, false), "field");
        assert_eq!(role_of(control::DOCUMENT, true, false), "field");
        assert_eq!(role_of(control::DOCUMENT, false, false), "document");
        assert_eq!(role_of(control::BUTTON, false, false), "button");
        assert_eq!(role_of(control::EDIT, true, true), "secure field");
    }

    #[test]
    fn only_an_app_with_one_text_field_has_a_place_to_type_unclicked() {
        assert_eq!(only_one(vec![(5.0, 6.0)]), Some((5.0, 6.0)));
        assert_eq!(only_one(Vec::<(f64, f64)>::new()), None);
        assert_eq!(only_one(vec![(1.0, 1.0), (2.0, 2.0)]), None);
    }

    #[test]
    fn a_long_name_is_cut() {
        let long = "x".repeat(300);
        assert_eq!(
            reported("button", &long).title.chars().count(),
            MAX_TITLE_CHARS
        );
    }
}
