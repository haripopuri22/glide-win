//! What has keyboard focus, as the brain's safety gate names it.
//!
//! The brain asks before a typed space or Return goes to a focus it cannot
//! name: a space presses a focused button. Freefall's Mac app reports the
//! focused element; upstream's Windows client reports none, so with the
//! full screen shared (no element table) every "type hello world" asked.
//! glide reports the focused element's role and name, the same names the
//! element table uses; in Private mode only the bound app's. When the bound
//! app is not in front (Background, while the user works elsewhere), the
//! focus is that app's own: the window its keys go to.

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

fn reported(role: &str, name: &str) -> Focus {
    Focus {
        role: role.into(),
        title: name.trim().chars().take(MAX_TITLE_CHARS).collect(),
    }
}

#[cfg(windows)]
pub use windows_impl::focused;

#[cfg(windows)]
mod windows_impl {
    use freefall_client_core::Focus;
    use freefall_client_core::privacy::TargetBinding;
    use freefall_windows::win::probe;
    use freefall_windows::winlist;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationElement};
    use windows::Win32::UI::WindowsAndMessaging::{
        GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId,
    };

    use super::super::editable_documents::writable;

    /// The focused element, or None when nothing is focused or it cannot be
    /// read. In Private mode it is the bound app's: the focused element if
    /// that app is in front, else the window its keys go to.
    pub fn focused(target: Option<TargetBinding>) -> Option<Focus> {
        // SAFETY: COM calls on this thread, where upstream's UIA backend
        // already runs; plain property reads of the focused element.
        unsafe {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            let element = uia.GetFocusedElement().ok()?;
            let pid = element.CurrentProcessId().ok()? as u32;
            let element = match target {
                Some(target) if target.pid != pid => app_focus(&uia, target)?,
                _ => element,
            };
            describe(&element)
        }
    }

    /// The bound app's window that takes keys, as upstream's Background
    /// input picks it: its input thread's focus window, else the caret's,
    /// else the active one, else its topmost window.
    fn app_focus(uia: &IUIAutomation, target: TargetBinding) -> Option<IUIAutomationElement> {
        let top = winlist::paint_order(&probe::windows(), target).last()?.0;
        // A Store app's input thread is its CoreWindow's, not the frame host's.
        let top = probe::owner_of(probe::hwnd(top)).1;
        // SAFETY: plain queries on a window of the bound app.
        unsafe {
            let thread = GetWindowThreadProcessId(probe::hwnd(top), None);
            let mut gui = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            let candidates = if GetGUIThreadInfo(thread, &mut gui).is_ok() {
                [gui.hwndFocus, gui.hwndCaret, gui.hwndActive].map(|h| h.0 as isize)
            } else {
                [0; 3]
            };
            let keys_go_to = probe::hwnd(winlist::first_window(&candidates, top));
            if probe::pid_of(keys_go_to) != target.pid {
                return None;
            }
            uia.ElementFromHandle(keys_go_to).ok()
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
