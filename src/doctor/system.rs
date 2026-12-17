//! Gathers doctor's facts from Windows. Registry values that hold keys are
//! never read: only their size, to tell set from empty.

use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_EXPAND_SZ,
    RRF_RT_REG_SZ, RegGetValueW,
};
use windows::core::HSTRING;

use super::{Facts, KeyPlace, key_names};
use crate::brain::announced_port;
use crate::model::{FreefallConfig, has_key_in_environment};
use crate::run_brain::{announce_file, find_python, python_candidates};
use crate::settings::{Settings, settings_file};

const SYSTEM_ENVIRONMENT: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
const CONSENT_STORE: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
const TRAY_ANSWERS_WITHIN: Duration = Duration::from_millis(300);

pub fn gather() -> Facts {
    let tray_port = running_tray();
    Facts {
        windows_build: windows_build(),
        brain: find_python(&python_candidates(), Path::is_file),
        keys: key_names()
            .into_iter()
            .map(|name| (name, key_place(name)))
            .collect(),
        picked_model: Settings::load(&settings_file()).model,
        freefall_config: FreefallConfig::from_environment(),
        microphone_allowed: microphone_allowed(),
        microphone_found: microphone_found(),
        talk_key_free: tray_port.is_none().then(talk_key_free),
        tray_port,
        smart_app_control_on: smart_app_control_on(),
    }
}

/// Where a key's name is set: in the user's or the system's environment
/// (what the tray gets), or only in this terminal's.
fn key_place(name: &str) -> KeyPlace {
    let for_the_tray = has_value(HKEY_CURRENT_USER, "Environment", name)
        || has_value(HKEY_LOCAL_MACHINE, SYSTEM_ENVIRONMENT, name);
    match (for_the_tray, has_key_in_environment(name)) {
        (true, _) => KeyPlace::ForTheTray,
        (false, true) => KeyPlace::ThisTerminalOnly,
        (false, false) => KeyPlace::Nowhere,
    }
}

/// Whether a string value exists and is not empty, from its size alone.
fn has_value(root: HKEY, key: &str, name: &str) -> bool {
    let mut bytes = 0u32;
    // SAFETY: no buffer is passed; Windows only writes the size.
    let found = unsafe {
        RegGetValueW(
            root,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            None,
            None,
            Some(&mut bytes),
        )
    };
    // An empty string is its terminating zero alone: two bytes.
    found == ERROR_SUCCESS && bytes > 2
}

fn read_string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut buffer = [0u16; 64];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: the buffer and its size in bytes describe the same memory.
    let found = unsafe {
        RegGetValueW(
            root,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    (found == ERROR_SUCCESS).then(|| {
        let units = (bytes as usize / 2).saturating_sub(1);
        String::from_utf16_lossy(&buffer[..units])
    })
}

fn read_dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let mut value = 0u32;
    let mut bytes = 4u32;
    // SAFETY: a four-byte value into a four-byte buffer.
    let found = unsafe {
        RegGetValueW(
            root,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut bytes),
        )
    };
    (found == ERROR_SUCCESS).then_some(value)
}

fn windows_build() -> Option<u32> {
    read_string(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    )?
    .trim()
    .parse()
    .ok()
}

/// Windows' microphone privacy switches: for everyone, for this user, and
/// for desktop apps. Any "Deny" blocks glide.
fn microphone_allowed() -> Option<bool> {
    let desktop_apps = format!(r"{CONSENT_STORE}\NonPackaged");
    let switches = [
        read_string(HKEY_LOCAL_MACHINE, CONSENT_STORE, "Value"),
        read_string(HKEY_CURRENT_USER, CONSENT_STORE, "Value"),
        read_string(HKEY_CURRENT_USER, &desktop_apps, "Value"),
    ];
    let set: Vec<String> = switches.into_iter().flatten().collect();
    if set.is_empty() {
        return None;
    }
    Some(!set.iter().any(|value| value.eq_ignore_ascii_case("Deny")))
}

fn microphone_found() -> bool {
    use windows::Win32::Media::Audio::{
        IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eCommunications,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    };
    // SAFETY: COM on this thread, then one lookup.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(devices) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        devices
            .GetDefaultAudioEndpoint(eCapture, eCommunications)
            .is_ok()
    }
}

/// The tray's brain port, when the tray announced one and it answers.
fn running_tray() -> Option<u16> {
    let port = announced_port(&announce_file())?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&address, TRAY_ANSWERS_WITHIN)
        .ok()
        .map(|_| port)
}

/// Whether Ctrl+Space can be taken: taken and given back at once.
fn talk_key_free() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_SPACE,
    };
    const PROBE: i32 = 0x6D0C;
    // SAFETY: a thread hotkey, released before returning.
    unsafe {
        let free = RegisterHotKey(
            None,
            PROBE,
            MOD_CONTROL | MOD_NOREPEAT,
            u32::from(VK_SPACE.0),
        )
        .is_ok();
        if free {
            let _ = UnregisterHotKey(None, PROBE);
        }
        free
    }
}

/// Smart App Control's state: 1 is on (0 off, 2 evaluation).
fn smart_app_control_on() -> bool {
    read_dword(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\CI\Policy",
        "VerifiedAndReputablePolicyState",
    ) == Some(1)
}
