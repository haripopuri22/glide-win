//! `--private APP` when APP isn't running: glide starts it and waits for its
//! window. Freefall's `find_target` only finds a window that is already on
//! screen.
//!
//! The program is found by full path, never in the current folder: an
//! absolute path as given, the App Paths registry, System32, Store app
//! aliases, then the absolute folders of PATH. It is started with
//! CreateProcess, so an app that needs administrator rights is refused
//! rather than prompting (glide cannot drive an elevated window anyway).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a starting app gets to show its window.
pub const WINDOW_WAIT: Duration = Duration::from_secs(15);
pub(crate) const LOOK_EVERY: Duration = Duration::from_millis(250);
/// How long an app that runs without a window on screen gets to show one.
const STARTING_WAIT: Duration = Duration::from_secs(5);

fn wait_on_screen<T>(look: &impl Fn() -> Presence<T>, wait: Duration) -> Option<T> {
    let deadline = Instant::now() + wait;
    loop {
        std::thread::sleep(LOOK_EVERY.min(wait));
        if let Presence::OnScreen(found) = look() {
            return Some(found);
        }
        if Instant::now() >= deadline {
            return None;
        }
    }
}

/// Built-in apps whose window runs under another program than the one that
/// starts them: (the names people use, the window's program, the starter).
const LAUNCHERS: &[(&[&str], &str, &str)] = &[
    (
        &["calc", "calculator", "calculatorapp"],
        "CalculatorApp",
        "calc",
    ),
    (
        &["paint", "mspaint", "microsoft paint"],
        "mspaint",
        "mspaint",
    ),
    (
        &["file explorer", "explorer", "files"],
        "explorer",
        "explorer",
    ),
    (&["command prompt"], "cmd", "cmd"),
];

/// Programs to start for names Start does not list as one app: with more
/// than one profile, Start lists Chrome per profile ("Work - Chrome"), and
/// Edge likewise, so the model's "Google Chrome" matched none. Only to open
/// one, never to pick the window to share: background browser processes
/// and installed web apps (Outlook, YouTube) run as the same programs. The
/// browser opens with its last-used profile.
const OPEN_ONLY: &[(&[&str], &str)] = &[
    (&["google chrome", "chrome"], "chrome"),
    (&["microsoft edge", "edge", "msedge"], "msedge"),
];

/// The names a Chrome profile goes by: its own, and for a signed-in one
/// the account's names, which the picker shows when the profile kept its
/// default name ("Person 1").
fn profile_names(info: &serde_json::Value) -> impl Iterator<Item = &str> {
    ["name", "gaia_given_name", "gaia_name"]
        .into_iter()
        .filter_map(|key| info.get(key)?.as_str())
        .filter(|name| !name.trim().is_empty())
}

/// Chrome's profiles, each folder with what `Local State` says of it.
fn chrome_profiles(local_state: &str) -> Vec<(String, serde_json::Value)> {
    serde_json::from_str::<serde_json::Value>(local_state)
        .ok()
        .and_then(|state| state.pointer("/profile/info_cache")?.as_object().cloned())
        .map(|profiles| profiles.into_iter().collect())
        .unwrap_or_default()
}

/// The folder Chrome keeps the profile named `name` in ("Profile 2" for
/// the profile shown as "Personal"), from Chrome's `Local State` file. A
/// profile's own name wins over an account's name on another profile; a
/// name more than one profile goes by is refused, not guessed.
pub fn chrome_profile_folder(local_state: &str, name: &str) -> Result<String, String> {
    let profiles = chrome_profiles(local_state);
    let is = |n: &str| n.trim().eq_ignore_ascii_case(name.trim());
    let by_own_name: Vec<&String> = profiles
        .iter()
        .filter(|(_, info)| info.get("name").and_then(|n| n.as_str()).is_some_and(is))
        .map(|(folder, _)| folder)
        .collect();
    let found = if by_own_name.is_empty() {
        profiles
            .iter()
            .filter(|(_, info)| profile_names(info).any(is))
            .map(|(folder, _)| folder)
            .collect()
    } else {
        by_own_name
    };
    match found.as_slice() {
        [folder] => Ok((*folder).clone()),
        [] => Err(format!("Chrome has no profile named {name:?}")),
        _ => Err(format!("more than one Chrome profile goes by {name:?}")),
    }
}

/// The names Chrome shows for its profiles.
pub fn chrome_profile_names(local_state: &str) -> Vec<String> {
    chrome_profiles(local_state)
        .iter()
        .filter_map(|(_, info)| profile_names(info).next().map(str::to_string))
        .collect()
}

/// The profile `open "Chrome: Work"` names: Chrome in the profile the user
/// asked for, with no "Who's using Chrome?" page to pick from.
pub fn chrome_profile_named(name: &str) -> Option<&str> {
    let (app, profile) = name.split_once(':')?;
    let app = app.trim();
    let is_chrome = ["chrome", "google chrome"]
        .iter()
        .any(|n| n.eq_ignore_ascii_case(app));
    let profile = profile.trim();
    (is_chrome && !profile.is_empty()).then_some(profile)
}

/// The program that `open NAME` starts.
pub fn program_to_open(name: &str) -> &str {
    if chrome_profile_named(name).is_some() {
        return "chrome";
    }
    let stem = stem(name);
    OPEN_ONLY
        .iter()
        .find(|(names, _)| names.iter().any(|n| n.eq_ignore_ascii_case(stem)))
        .map_or_else(|| program_name(name), |(_, program)| program)
}

/// What `--private NAME` binds to: the program whose window it is.
pub fn window_name(name: &str) -> &str {
    launcher(name).map_or(name, |(_, window, _)| window)
}

/// The app's name in what the model wrote: up to the first quote after
/// it (`"Weather" ???` and `Weather"open "Weather`, two lines run together,
/// are Weather), trimmed.
pub fn app_name(written: &str) -> &str {
    let written = written.trim();
    let rest = written.strip_prefix('"').unwrap_or(written);
    rest.split_once('"').map_or(rest, |(name, _)| name).trim()
}

/// Pages of Settings by the names the model uses, as Windows opens them.
const SETTINGS_PAGES: &[(&[&str], &str)] = &[
    (
        &["about", "about your pc", "about this pc", "system about"],
        "ms-settings:about",
    ),
    (&["display"], "ms-settings:display"),
    (&["sound"], "ms-settings:sound"),
    (
        &["bluetooth", "bluetooth & devices"],
        "ms-settings:bluetooth",
    ),
    (
        &["wi-fi", "wifi", "network", "network & internet"],
        "ms-settings:network",
    ),
    (&["windows update", "update"], "ms-settings:windowsupdate"),
    (&["apps", "installed apps"], "ms-settings:appsfeatures"),
    (&["date & time", "date and time"], "ms-settings:dateandtime"),
];

/// The Settings page link for `name` ("About your PC", "Display settings").
pub fn settings_page(name: &str) -> Option<&'static str> {
    let lower = name.trim().to_lowercase();
    let page = lower.strip_suffix(" settings").unwrap_or(&lower).trim();
    SETTINGS_PAGES
        .iter()
        .find(|(names, _)| names.contains(&page))
        .map(|(_, link)| *link)
}

/// What to start for `--private NAME`.
pub fn program_name(name: &str) -> &str {
    launcher(name).map_or(name, |(_, _, start)| start)
}

fn launcher(name: &str) -> Option<&'static (&'static [&'static str], &'static str, &'static str)> {
    let stem = stem(name);
    LAUNCHERS
        .iter()
        .find(|(names, _, _)| names.iter().any(|n| n.eq_ignore_ascii_case(stem)))
}

/// The file name without folders or `.exe`.
fn stem(name: &str) -> &str {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    file.strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"))
        .unwrap_or(file)
}

/// What glide can tell about an app before acting.
#[derive(Debug, PartialEq, Eq)]
pub enum Presence<T> {
    OnScreen(T),
    /// Running, but minimized or on another virtual desktop.
    Hidden,
    NotRunning,
}

/// The app's window, opening the app first if it isn't running. `look`
/// says where the app is; `open` starts it.
pub fn find_or_open<T>(
    name: &str,
    look: impl Fn() -> Presence<T>,
    open: impl FnOnce() -> Result<(), String>,
    wait: Duration,
) -> Result<T, String> {
    match look() {
        Presence::OnScreen(found) => return Ok(found),
        // Maybe still starting: its window may not be drawn yet.
        Presence::Hidden => {
            return wait_on_screen(&look, STARTING_WAIT.min(wait)).ok_or_else(|| hidden(name));
        }
        Presence::NotRunning => open()?,
    }
    let deadline = Instant::now() + wait;
    loop {
        std::thread::sleep(LOOK_EVERY.min(wait));
        if let Presence::OnScreen(found) = look() {
            return Ok(found);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "glide started {name:?}, but no window of it showed within {} s",
                wait.as_secs()
            ));
        }
    }
}

fn hidden(name: &str) -> String {
    format!(
        "{name:?} is running but minimized or on another desktop; \
         bring its window back and try again"
    )
}

/// The full path of program `name`, never from the current folder.
pub fn resolve(name: &str, places: &Places) -> Option<PathBuf> {
    let given = Path::new(name);
    if given.is_absolute() {
        return given.is_file().then(|| given.to_path_buf());
    }
    if name.contains(['\\', '/']) {
        return None;
    }
    let file = format!("{}.exe", stem(name));
    places
        .app_path(&file)
        .into_iter()
        .chain(places.folders().map(|folder| folder.join(&file)))
        .find(|path| path.is_absolute() && path.is_file())
}

/// The registered full path of a program file, if any.
pub type AppPaths = Box<dyn Fn(&str) -> Option<PathBuf>>;

/// The Start menu shortcut for `name`: its file name equal to `name`, else
/// the shortest one that contains it (`word` finds `Microsoft Word`).
pub fn start_menu_shortcut(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let want = name.trim().to_lowercase();
    if want.is_empty() {
        return None;
    }
    let mut shortcuts = Vec::new();
    for folder in folders {
        collect_shortcuts(folder, 0, &mut shortcuts);
    }
    let stems: Vec<String> = shortcuts
        .iter()
        .map(|p| {
            p.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect();
    best_match(name, &stems).map(|i| shortcuts[i].clone())
}

/// Which window title is the app `name`'s: the title equal to it, else
/// one that ends in " - name" (a document in the app, as Windows titles
/// them), ignoring case. A title that only contains the name is not the
/// app's: "notepad tips - Microsoft Edge" is Edge, and taking it for
/// Notepad would skip opening Notepad.
pub fn title_match(name: &str, titles: &[String]) -> Option<usize> {
    let want = name.trim().to_lowercase();
    if want.is_empty() {
        return None;
    }
    let suffix = format!(" - {want}");
    let lower: Vec<String> = titles.iter().map(|t| t.to_lowercase()).collect();
    lower
        .iter()
        .position(|t| *t == want)
        .or_else(|| lower.iter().position(|t| t.ends_with(&suffix)))
}

/// Which of `names` equals `name`, ignoring case.
pub fn exact_match(name: &str, names: &[String]) -> Option<usize> {
    let want = name.trim().to_lowercase();
    names.iter().position(|n| n.trim().to_lowercase() == want)
}

/// Which of `names` is `name`: the one equal to it, else the shortest one
/// that contains it, ignoring case.
pub fn best_match(name: &str, names: &[String]) -> Option<usize> {
    let want = name.trim().to_lowercase();
    if want.is_empty() {
        return None;
    }
    let lower: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    lower.iter().position(|n| *n == want).or_else(|| {
        (0..lower.len())
            .filter(|&i| lower[i].contains(&want))
            .min_by_key(|&i| lower[i].len())
    })
}

fn collect_shortcuts(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && depth < 3 {
            collect_shortcuts(&path, depth + 1, found);
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            found.push(path);
        }
    }
}

/// Where programs are looked up.
pub struct Places {
    /// App Paths: the registered full path of `file`, if any.
    pub app_paths: AppPaths,
    /// System32, Store app aliases, then PATH's folders, in order.
    pub folders: Vec<PathBuf>,
}

impl Places {
    fn app_path(&self, file: &str) -> Option<PathBuf> {
        (self.app_paths)(file)
    }

    /// Only absolute folders: a relative PATH entry means the current one.
    fn folders(&self) -> impl Iterator<Item = &PathBuf> {
        self.folders.iter().filter(|folder| folder.is_absolute())
    }
}

#[cfg(windows)]
pub use windows_impl::{look, open, open_named, places, process_to_front, switch_or_open};

#[cfg(windows)]
mod windows_impl {
    use std::path::{Path, PathBuf};

    use freefall_client_core::privacy::TargetBinding;
    use freefall_windows::win::{self, probe};
    use freefall_windows::winlist::exe_matches;
    use windows::Win32::Foundation::{CloseHandle, ERROR_ELEVATION_REQUIRED};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
    };
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows::Win32::System::Threading::{
        CreateProcessW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTF_USESHOWWINDOW,
        STARTUPINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, SW_SHOWNORMAL};
    use windows::core::{HSTRING, PWSTR};

    use super::{Places, Presence};

    /// Where `name`'s window is: on screen, hidden, or nowhere.
    pub fn look(name: &str) -> Presence<TargetBinding> {
        if let Ok(found) = win::find_target(name) {
            return Presence::OnScreen(found);
        }
        let running = probe::windows()
            .iter()
            .any(|(_, w)| probe::image_path(w.owner.pid).is_some_and(|p| exe_matches(&p, name)));
        if running {
            Presence::Hidden
        } else {
            Presence::NotRunning
        }
    }

    /// Start `program` (a full path). `in_front` false (Background) opens
    /// it without taking the user's focus.
    pub fn open(program: &Path, in_front: bool) -> Result<(), String> {
        open_with(program, &[], in_front)
    }

    /// Start `program` with `args`, each quoted.
    fn open_with(program: &Path, args: &[String], in_front: bool) -> Result<(), String> {
        let path = HSTRING::from(program.as_os_str());
        let mut line = format!("\"{}\"", program.display());
        for arg in args {
            line.push_str(&format!(" \"{arg}\""));
        }
        let mut command_line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            dwFlags: STARTF_USESHOWWINDOW,
            wShowWindow: if in_front {
                SW_SHOWNORMAL
            } else {
                SW_SHOWNOACTIVATE
            }
            .0 as u16,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        // SAFETY: every pointer is to a local that outlives the call; the
        // handles it returns are closed below.
        let started = unsafe {
            CreateProcessW(
                &path,
                Some(PWSTR(command_line.as_mut_ptr())),
                None,
                None,
                false,
                PROCESS_CREATION_FLAGS(0),
                None,
                None,
                &startup,
                &mut process,
            )
        };
        match started {
            Ok(()) => {
                // SAFETY: handles CreateProcessW just gave us.
                unsafe {
                    let _ = CloseHandle(process.hThread);
                    let _ = CloseHandle(process.hProcess);
                }
                Ok(())
            }
            Err(e) if e.code() == ERROR_ELEVATION_REQUIRED.to_hresult() => Err(format!(
                "{} needs administrator rights; glide cannot drive an app running as administrator",
                program.display()
            )),
            Err(e) => Err(format!(
                "could not start {}: {}",
                program.display(),
                e.message()
            )),
        }
    }

    /// `open "Name"` from the brain: a program found by full path, else a
    /// Start menu shortcut by that name. Drive brings it to the front.
    /// `open "Name"`: switch to the app if a window of it is showing, else
    /// open it. In Drive its window is brought to the front, so the next
    /// screenshot shows it (Windows opens a program started by a process
    /// in the background behind the window in front).
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::HWND;

    pub fn switch_or_open(written: &str, in_front: bool) -> Result<(), String> {
        let name = super::app_name(written);
        // Chrome in a named profile opens a window of its own, titled as any
        // Chrome window: the new one is the one that was not there before.
        let profile = super::chrome_profile_named(name).is_some();
        let before: Vec<isize> = if profile {
            app_windows().iter().map(|w| w.handle.0 as isize).collect()
        } else {
            Vec::new()
        };
        if let Some(window) = window_titled(name) {
            if in_front {
                bring_to_front(window);
                std::thread::sleep(DRAWING_WAIT);
            }
            return Ok(());
        }
        open_named(name, in_front)?;
        if in_front {
            let deadline = Instant::now() + SHOWING_WAIT;
            while Instant::now() < deadline {
                let window = if profile {
                    new_chrome_window(&before)
                } else {
                    window_titled(name)
                };
                if let Some(window) = window {
                    bring_to_front(window);
                    std::thread::sleep(DRAWING_WAIT);
                    break;
                }
                std::thread::sleep(super::LOOK_EVERY);
            }
        }
        Ok(())
    }

    /// `--profile-directory=<folder>` for the Chrome profile named
    /// `profile`, or the error that lists the profiles there are.
    fn chrome_profile_argument(profile: &str) -> Result<String, String> {
        let file = std::env::var_os("LOCALAPPDATA")
            .map(|local| Path::new(&local).join(r"Google\Chrome\User Data\Local State"))
            .ok_or("bad_command: LOCALAPPDATA is not set, so Chrome's profiles cannot be read")?;
        let local_state = std::fs::read_to_string(&file).map_err(|e| {
            format!(
                "bad_command: could not read Chrome's profiles from {}: {e}",
                file.display()
            )
        })?;
        super::chrome_profile_folder(&local_state, profile)
            .map(|folder| format!("--profile-directory={folder}"))
            .map_err(|why| {
                format!(
                    "bad_command: {why}; its profiles are {:?}; ask the user which one",
                    super::chrome_profile_names(&local_state)
                )
            })
    }

    /// How long a just-opened app gets to show a window titled with its name.
    const SHOWING_WAIT: Duration = Duration::from_secs(8);
    /// Then how long it gets to draw. The brain takes a screen that changes
    /// after a step for an interruption and drops the plan it was making
    /// (upstream's Windows client never opened apps), so `open` ends once
    /// the app has drawn.
    const DRAWING_WAIT: Duration = Duration::from_millis(1500);

    /// A Chrome window that was not among `before`: the one just opened
    /// in a profile. Its title holds "Google Chrome" wherever Chrome puts it.
    fn new_chrome_window(before: &[isize]) -> Option<HWND> {
        app_windows()
            .into_iter()
            .find(|w| {
                !before.contains(&(w.handle.0 as isize))
                    && w.title.to_lowercase().contains("google chrome")
            })
            .map(|w| w.handle)
    }

    /// A visible top-level window whose title names the app.
    fn window_titled(name: &str) -> Option<HWND> {
        let found = app_windows();
        let titles: Vec<String> = found.iter().map(|w| w.title.clone()).collect();
        super::title_match(name, &titles).map(|i| found[i].handle)
    }

    /// Bring the front-most window of process `pid` to the front. Drive acts
    /// only on its app's own window: one another app covers is out of reach.
    pub fn process_to_front(pid: u32) {
        if let Some(window) = app_windows().into_iter().find(|w| w.pid == pid) {
            bring_to_front(window.handle);
        }
    }

    struct AppWindow {
        handle: HWND,
        title: String,
        pid: u32,
    }

    /// Visible, unowned, titled top-level windows, front-most first.
    fn app_windows() -> Vec<AppWindow> {
        use windows::Win32::Foundation::{LPARAM, TRUE};
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GW_OWNER, GetWindow, GetWindowTextW, GetWindowThreadProcessId,
            IsWindowVisible,
        };
        extern "system" fn each(window: HWND, found: LPARAM) -> windows::core::BOOL {
            // SAFETY: `found` is the Vec below, alive through EnumWindows;
            // plain queries of a window handle.
            unsafe {
                let found = &mut *(found.0 as *mut Vec<AppWindow>);
                let owned = GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid());
                if IsWindowVisible(window).as_bool() && !owned {
                    let mut text = [0u16; 256];
                    let n = GetWindowTextW(window, &mut text);
                    if n > 0 {
                        let mut pid = 0;
                        GetWindowThreadProcessId(window, Some(&mut pid));
                        found.push(AppWindow {
                            handle: window,
                            title: String::from_utf16_lossy(&text[..n as usize]),
                            pid,
                        });
                    }
                }
            }
            TRUE
        }
        let mut found: Vec<AppWindow> = Vec::new();
        // SAFETY: the callback only uses `found`, which outlives the call.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize)) };
        found
    }

    /// Restore and activate `window`. A process that is not in front may
    /// not take the foreground, so glide joins the input of the thread that
    /// is in front for the moment it switches, as the shell's switcher does.
    fn bring_to_front(window: HWND) {
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
        use windows::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, SW_RESTORE,
            SetForegroundWindow, ShowWindow,
        };
        // SAFETY: plain window calls; the input join is undone below.
        unsafe {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let front = GetWindowThreadProcessId(GetForegroundWindow(), None);
            let ours = GetCurrentThreadId();
            let joined = front != 0
                && front != ours
                && windows::Win32::System::Threading::AttachThreadInput(ours, front, true)
                    .as_bool();
            let _ = BringWindowToTop(window);
            let _ = SetForegroundWindow(window);
            let _ = SetFocus(Some(window));
            if joined {
                let _ = windows::Win32::System::Threading::AttachThreadInput(ours, front, false);
            }
        }
    }

    pub fn open_named(name: &str, in_front: bool) -> Result<(), String> {
        let name = super::app_name(name);
        let program = super::program_to_open(name);
        if super::chrome_profile_named(name).is_some() && !in_front {
            // Chrome opens and focuses a profile's window itself.
            return Err(
                "bad_command: Chrome opens in a profile only in Drive, where it may take the front"
                    .into(),
            );
        }
        if let Some(path) = super::resolve(program, &places()) {
            let args = match super::chrome_profile_named(name) {
                Some(profile) => vec![chrome_profile_argument(profile)?],
                None => Vec::new(),
            };
            return open_with(&path, &args, in_front);
        }
        if super::chrome_profile_named(name).is_some() {
            return Err("bad_command: Chrome was not found, so no profile can be chosen; write open \"Google Chrome\"".into());
        }
        // The Start menu's app list holds every app Start shows, Store apps
        // (Clock, Weather, Settings) included. Its exact name wins
        // ("Settings", not "WSL Settings"), then a Settings page by name
        // ("Sound" is the Sound page, not Sound Recorder), then the shortest
        // name that contains it. The shortcut files are the fallback if the
        // list cannot be read.
        let Ok(apps) = on_shell_thread(start_menu_apps) else {
            if let Some(shortcut) = super::start_menu_shortcut(name, &start_menu_folders()) {
                return shell_open(shortcut.into_os_string());
            }
            return open_settings_page(name);
        };
        let names: Vec<String> = apps.iter().map(|(name, _)| name.clone()).collect();
        let app = |i: usize| format!(r"shell:AppsFolder\{}", apps[i].1).into();
        if let Some(i) = super::exact_match(name, &names) {
            return shell_open(app(i));
        }
        if super::settings_page(name).is_some() {
            return open_settings_page(name);
        }
        match super::best_match(name, &names) {
            Some(i) => shell_open(app(i)),
            None => open_settings_page(name),
        }
    }

    /// The Settings page named `name`, or the error for an unknown app.
    fn open_settings_page(name: &str) -> Result<(), String> {
        if let Some(page) = super::settings_page(name) {
            return shell_open(page.into());
        }
        Err(format!(
            "bad_command: no app named {name:?} found; open it from Start instead"
        ))
    }

    /// The Start menu's apps: each one's name and the id it opens by.
    fn start_menu_apps() -> Result<Vec<(String, String)>, String> {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{
            BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
            SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
        };
        let text = |item: &IShellItem, kind| -> Option<String> {
            // SAFETY: the returned string is ours to free, once.
            unsafe {
                let raw = item.GetDisplayName(kind).ok()?;
                let value = raw.to_string().ok();
                CoTaskMemFree(Some(raw.0 as *const _));
                value
            }
        };
        // SAFETY: COM calls on a thread set up for the shell (on_shell_thread).
        unsafe {
            let folder: IShellItem =
                SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
                    .map_err(|e| e.message())?;
            let items: IEnumShellItems = folder
                .BindToHandler(None, &BHID_EnumItems)
                .map_err(|e| e.message())?;
            let mut apps = Vec::new();
            loop {
                let mut one = [None];
                if items.Next(&mut one, None).is_err() {
                    break;
                }
                let Some(item) = one[0].take() else { break };
                if let (Some(name), Some(id)) = (
                    text(&item, SIGDN_NORMALDISPLAY),
                    text(&item, SIGDN_PARENTRELATIVEPARSING),
                ) {
                    apps.push((name, id));
                }
            }
            Ok(apps)
        }
    }

    /// Run `work` on a thread of its own set up for the shell (its COM
    /// calls need a single-threaded apartment).
    fn on_shell_thread<R: Send + 'static>(
        work: impl FnOnce() -> Result<R, String> + Send + 'static,
    ) -> Result<R, String> {
        std::thread::spawn(move || {
            use windows::Win32::System::Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
            };
            // SAFETY: COM set up and torn down on this thread.
            let _ =
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            let result = work();
            // SAFETY: as above.
            unsafe { CoUninitialize() };
            result
        })
        .join()
        .map_err(|_| "the launcher thread failed".to_string())?
    }

    fn start_menu_folders() -> Vec<PathBuf> {
        ["APPDATA", "ProgramData"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|base| Path::new(&base).join(r"Microsoft\Windows\Start Menu\Programs"))
            .collect()
    }

    /// Open `file` (a shortcut, or a `shell:AppsFolder` id) as Explorer would.
    fn shell_open(file: std::ffi::OsString) -> Result<(), String> {
        let shown = file.to_string_lossy().into_owned();
        on_shell_thread(move || {
            use windows::Win32::UI::Shell::{
                SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
            };
            use windows::core::{PCWSTR, w};
            let file = HSTRING::from(file.as_os_str());
            let mut info = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
                lpVerb: w!("open"),
                lpFile: PCWSTR(file.as_ptr()),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            // SAFETY: `info` and the strings it points to outlive the call.
            unsafe { ShellExecuteExW(&mut info) }.map_err(|e| e.message())
        })
        .map_err(|e| format!("could not open {shown}: {e}"))
    }

    pub fn places() -> Places {
        let mut folders = Vec::new();
        folders.extend(system32());
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            folders.push(Path::new(&local).join(r"Microsoft\WindowsApps"));
        }
        if let Some(path) = std::env::var_os("PATH") {
            folders.extend(std::env::split_paths(&path));
        }
        Places {
            app_paths: Box::new(app_path),
            folders,
        }
    }

    fn system32() -> Option<PathBuf> {
        let mut buffer = [0u16; 260];
        // SAFETY: the buffer is ours and its length is passed.
        let length = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
        (length > 0 && length < buffer.len())
            .then(|| PathBuf::from(String::from_utf16_lossy(&buffer[..length])))
    }

    /// The registered path of `file` under App Paths, user first.
    fn app_path(file: &str) -> Option<PathBuf> {
        let key = HSTRING::from(format!(
            r"Software\Microsoft\Windows\CurrentVersion\App Paths\{file}"
        ));
        [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
            .into_iter()
            .find_map(|root| registry_default(root, &key))
            .map(|value| PathBuf::from(value.trim().trim_matches('"')))
    }

    fn registry_default(root: HKEY, key: &HSTRING) -> Option<String> {
        let mut buffer = [0u16; 1024];
        let mut bytes = (buffer.len() * 2) as u32;
        // SAFETY: the buffer is ours and its size in bytes is passed.
        let status = unsafe {
            RegGetValueW(
                root,
                key,
                None,
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        status.is_ok().then(|| {
            let units = (bytes as usize / 2).saturating_sub(1);
            String::from_utf16_lossy(&buffer[..units])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_running_app_is_not_opened_again() {
        let opened = Cell::new(false);
        let found = find_or_open(
            "notes",
            || Presence::OnScreen(7),
            || {
                opened.set(true);
                Ok(())
            },
            WINDOW_WAIT,
        );
        assert_eq!(found, Ok(7));
        assert!(!opened.get());
    }

    #[test]
    fn a_starting_app_gets_time_to_show_its_window() {
        let looks = Cell::new(0);
        let found = find_or_open(
            "notes",
            || {
                looks.set(looks.get() + 1);
                if looks.get() < 3 {
                    Presence::Hidden
                } else {
                    Presence::OnScreen(7)
                }
            },
            || panic!("opened a second copy"),
            WINDOW_WAIT,
        );
        assert_eq!(found, Ok(7));
    }

    #[test]
    fn a_minimized_app_is_not_opened_a_second_time() {
        let found: Result<i32, _> = find_or_open(
            "notes",
            || Presence::Hidden,
            || panic!("opened a second copy"),
            Duration::from_millis(300),
        );
        assert!(found.unwrap_err().contains("minimized"));
    }

    #[test]
    fn an_app_that_is_not_running_is_opened_and_its_window_found() {
        let opened = Cell::new(false);
        let found = find_or_open(
            "notes",
            || {
                if opened.get() {
                    Presence::OnScreen(7)
                } else {
                    Presence::NotRunning
                }
            },
            || {
                opened.set(true);
                Ok(())
            },
            WINDOW_WAIT,
        );
        assert_eq!(found, Ok(7));
    }

    #[test]
    fn an_app_that_cannot_start_says_why() {
        let found: Result<i32, _> = find_or_open(
            "notes",
            || Presence::NotRunning,
            || Err("needs administrator rights".into()),
            WINDOW_WAIT,
        );
        assert!(found.unwrap_err().contains("administrator"));
    }

    #[test]
    fn an_app_without_a_window_gives_up_in_time() {
        let started = Instant::now();
        let found: Result<i32, _> = find_or_open(
            "notes",
            || Presence::NotRunning,
            || Ok(()),
            Duration::from_millis(300),
        );
        assert!(found.unwrap_err().contains("no window of it showed"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn calculator_binds_to_its_app_and_starts_through_calc() {
        for name in ["calc", "Calculator", "calc.exe", "CalculatorApp"] {
            assert_eq!(window_name(name), "CalculatorApp");
            assert_eq!(program_name(name), "calc");
        }
        assert_eq!(window_name("notepad"), "notepad");
    }

    #[test]
    fn chrome_in_a_profile_is_asked_for_as_chrome_colon_name() {
        assert_eq!(chrome_profile_named("Chrome: Personal"), Some("Personal"));
        assert_eq!(
            chrome_profile_named("Google Chrome : Work Stuff"),
            Some("Work Stuff")
        );
        assert_eq!(chrome_profile_named("Chrome:"), None);
        assert_eq!(chrome_profile_named("Google Chrome"), None);
        assert_eq!(chrome_profile_named("Notes: shopping"), None);
        assert_eq!(program_to_open("Chrome: Personal"), "chrome");
    }

    #[test]
    fn a_chrome_profile_is_found_by_the_name_chrome_shows() {
        let state = r#"{"profile":{"info_cache":{
            "Default":{"name":"Work","gaia_given_name":"Sam"},
            "Profile 2":{"name":"Personal"},
            "Profile 3":{"name":"Sam"},
            "Profile 4":{"name":"Person 1","gaia_given_name":"Alex"},
            "Profile 5":{"name":"Person 2","gaia_given_name":"Alex"}}}}"#;
        let folder = |name| chrome_profile_folder(state, name);
        assert_eq!(folder("PERSONAL").as_deref(), Ok("Profile 2"));
        // A profile's own name wins over another profile's account name.
        assert_eq!(folder("sam").as_deref(), Ok("Profile 3"));
        assert!(folder("Alex").unwrap_err().contains("more than one"));
        assert!(folder("nobody").unwrap_err().contains("no profile named"));
        assert!(chrome_profile_folder("not json", "Personal").is_err());
        let mut names = chrome_profile_names(state);
        names.sort();
        assert_eq!(names, ["Person 1", "Person 2", "Personal", "Sam", "Work"]);
    }

    #[test]
    fn browsers_are_found_by_the_names_the_model_uses() {
        for name in ["Google Chrome", "chrome", "chrome.exe"] {
            assert_eq!(program_to_open(name), "chrome");
        }
        for name in ["Microsoft Edge", "Edge", "msedge"] {
            assert_eq!(program_to_open(name), "msedge");
        }
        // Opening only: which window is shared is not changed.
        assert_eq!(window_name("Google Chrome"), "Google Chrome");
        assert_eq!(program_to_open("Calculator"), "calc");
    }

    fn places_in(folder: &Path) -> Places {
        Places {
            app_paths: Box::new(|_| None),
            folders: vec![PathBuf::from("."), folder.to_path_buf()],
        }
    }

    fn folder_with(test: &str, file: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("glide-open-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(file), b"").unwrap();
        folder
    }

    #[test]
    fn a_program_is_found_by_full_path_in_its_folder() {
        let folder = folder_with("found", "notes.exe");
        assert_eq!(
            resolve("notes", &places_in(&folder)),
            Some(folder.join("notes.exe"))
        );
        assert!(resolve("Notes.exe", &places_in(&folder)).is_some());
    }

    #[test]
    fn the_current_folder_and_relative_paths_are_never_used() {
        let folder = folder_with("relative", "other.exe");
        assert_eq!(resolve("planted", &places_in(&folder)), None);
        assert_eq!(resolve(r"sub\notes", &places_in(&folder)), None);
    }

    #[test]
    fn a_window_is_the_apps_by_its_whole_title_or_a_document_suffix() {
        let titles: Vec<String> = [
            "notepad tips - Microsoft Edge",
            "scratch.txt - Notepad",
            "Character Map",
            "Settings",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(title_match("notepad", &titles), Some(1));
        assert_eq!(title_match("character map", &titles), Some(2));
        assert_eq!(title_match("Settings", &titles), Some(3));
        assert_eq!(title_match("Weather", &titles), None);
        let only_edge = vec!["notepad tips - Microsoft Edge".to_string()];
        assert_eq!(title_match("notepad", &only_edge), None);
    }

    #[test]
    fn the_app_name_is_the_quoted_part_of_what_the_model_wrote() {
        assert_eq!(app_name(r#""Weather" ???"#), "Weather");
        assert_eq!(app_name(r#""Character Map""#), "Character Map");
        assert_eq!(app_name("  Notepad "), "Notepad");
        assert_eq!(app_name(r#""Paint"#), "Paint");
        assert_eq!(app_name(r#"Weather"open "Weather"#), "Weather");
    }

    #[test]
    fn settings_pages_open_by_the_names_the_model_uses() {
        assert_eq!(settings_page("About your PC"), Some("ms-settings:about"));
        assert_eq!(
            settings_page("Display settings"),
            Some("ms-settings:display")
        );
        assert_eq!(settings_page("Calculator"), None);
    }

    #[test]
    fn an_app_is_matched_by_its_whole_name_first_then_the_shortest_containing_it() {
        let names: Vec<String> = [
            "Clock",
            "Alarms & Clock",
            "Weather",
            "Microsoft Weather Pro",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(best_match("clock", &names), Some(0));
        assert_eq!(best_match("weather", &names), Some(2));
        assert_eq!(best_match("alarms", &names), Some(1));
        assert_eq!(best_match("pro", &names), Some(3));
        assert_eq!(best_match("mail", &names), None);
        assert_eq!(best_match("  ", &names), None);
    }

    #[test]
    fn start_menu_shortcuts_are_found_by_their_name() {
        let folder = folder_with("lnk", "Microsoft Word.lnk");
        std::fs::write(folder.join("Word Viewer Tools.lnk"), b"").unwrap();
        let found = |name| start_menu_shortcut(name, std::slice::from_ref(&folder));
        assert_eq!(
            found("microsoft word"),
            Some(folder.join("Microsoft Word.lnk"))
        );
        assert_eq!(found("word"), Some(folder.join("Microsoft Word.lnk")));
        assert_eq!(found("excel"), None);
    }

    #[test]
    fn app_paths_come_first() {
        let folder = folder_with("apppaths", "notes.exe");
        let registered = folder.join("notes.exe");
        let places = Places {
            app_paths: Box::new(move |file| (file == "notes.exe").then(|| registered.clone())),
            folders: vec![],
        };
        assert_eq!(resolve("notes", &places), Some(folder.join("notes.exe")));
    }
}
