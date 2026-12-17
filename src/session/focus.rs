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
//! so it is not reported and the gate asks.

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

fn reported(role: &str, name: &str) -> Focus {
    Focus {
        role: role.into(),
        title: name.trim().chars().take(MAX_TITLE_CHARS).collect(),
    }
}

#[cfg(windows)]
pub use windows_impl::{clicked_control, focused};

#[cfg(windows)]
mod windows_impl {
    use freefall_client_core::Focus;
    use freefall_client_core::privacy::TargetBinding;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationElement};

    use super::super::background_typing::control_at;
    use super::super::editable_documents::writable;

    /// The focused element, or None when nothing is focused, it cannot be
    /// read, or in Private mode it is not the bound app's.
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
    fn a_long_name_is_cut() {
        let long = "x".repeat(300);
        assert_eq!(
            reported("button", &long).title.chars().count(),
            MAX_TITLE_CHARS
        );
    }
}
