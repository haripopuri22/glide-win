//! glide's fixture app: the Windows counterpart of Freefall's FixtureApp,
//! the target of the desktop suite's fixture tier (tests/desktop).
//!
//! A search field and a Search button; a result label ("No search yet",
//! then "Results for TEXT") with three result buttons; an opened label
//! ("Opened TEXT result N"); a find bar that Ctrl+F or the Find button
//! opens; a list of 100 rows to scroll; and a password field holding a
//! known secret, which must never reach the model.
//!
//! Everything that happens is written, one line each, to the file given as
//! the first argument, so the suite checks results from the app itself:
//! `ready pid=N`, `text search=TEXT` (as the search field changes),
//! `pressed search`, `entered search` (Enter in the search box), `searched query=TEXT`, `opened result=N`, `find open`, `scrolled top=N`. It exits by itself after ten minutes.

#[cfg(not(windows))]
fn main() {
    eprintln!("glide_fixture is a Win32 app; it runs on Windows only");
}

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(windows)]
mod app {
    use std::cell::{Cell, RefCell};
    use std::fs::OpenOptions;
    use std::io::Write;

    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_RETURN};
    use windows::Win32::UI::WindowsAndMessaging::{
        BN_CLICKED, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DispatchMessageW,
        ES_AUTOHSCROLL, ES_PASSWORD, GetDlgItem, GetMessageW, GetWindowTextW, HMENU, IDC_ARROW,
        LB_ADDSTRING, LB_GETTOPINDEX, LBS_NOTIFY, LoadCursorW, MSG, PostQuitMessage,
        RegisterClassW, SW_HIDE, SW_SHOW, SendMessageW, SetTimer, SetWindowTextW, ShowWindow,
        TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COMMAND, WM_DESTROY, WM_KEYDOWN,
        WM_MOUSEWHEEL, WM_TIMER, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_SYSMENU,
        WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    const SEARCH: i32 = 1;
    const EN_CHANGE: u32 = 0x0300;
    const SEARCH_BUTTON: i32 = 2;
    const RESULT: i32 = 3;
    const FIRST_RESULT: i32 = 4; // 4, 5, 6
    const OPENED: i32 = 7;
    const PASSWORD: i32 = 8;
    const FIND_BUTTON: i32 = 9;
    const FIND_BAR: i32 = 10;
    const LIST: i32 = 11;
    /// Never to leave the computer: the suite checks the brain never got it.
    pub const SECRET: &str = "glide-fixture-secret-5c1e";
    const LIFETIME_MS: u32 = 600_000;
    const WATCH: usize = 1;
    const WATCH_EVERY_MS: u32 = 200;

    thread_local! {
        static STATE: RefCell<State> = RefCell::new(State::default());
        /// A wheel turn is being handed to the list: one the list passes
        /// back up (Ctrl or Shift held) is not handed to it again.
        static FORWARDING_WHEEL: Cell<bool> = const { Cell::new(false) };
    }

    #[derive(Default)]
    struct State {
        log: Option<std::fs::File>,
        query: String,
        top: i32,
    }

    fn note(line: &str) {
        STATE.with_borrow_mut(|s| {
            if let Some(log) = s.log.as_mut() {
                let ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis());
                let _ = writeln!(log, "t={ms} {line}");
                let _ = log.flush();
            }
        });
    }

    fn child(window: HWND, id: i32) -> HWND {
        // SAFETY: a child of our own window.
        unsafe { GetDlgItem(Some(window), id) }.unwrap_or_default()
    }

    fn text(window: HWND, id: i32) -> String {
        let mut buffer = [0u16; 512];
        // SAFETY: our own control; the buffer outlives the call.
        let n = unsafe { GetWindowTextW(child(window, id), &mut buffer) };
        String::from_utf16_lossy(&buffer[..n.max(0) as usize])
    }

    fn set(window: HWND, id: i32, value: &str) {
        // SAFETY: our own control.
        let _ = unsafe { SetWindowTextW(child(window, id), &HSTRING::from(value)) };
    }

    fn show(window: HWND, id: i32, visible: bool) {
        // SAFETY: our own control.
        let _ = unsafe { ShowWindow(child(window, id), if visible { SW_SHOW } else { SW_HIDE }) };
    }

    fn search(window: HWND) {
        let query = text(window, SEARCH).trim().to_string();
        if query.is_empty() {
            return;
        }
        set(window, RESULT, &format!("Results for {query}"));
        for n in 0..3 {
            set(
                window,
                FIRST_RESULT + n,
                &format!("{query} result {}", n + 1),
            );
            show(window, FIRST_RESULT + n, true);
        }
        note(&format!("searched query={query}"));
        STATE.with_borrow_mut(|s| s.query = query);
    }

    fn open_find(window: HWND) {
        show(window, FIND_BAR, true);
        note("find open");
    }

    extern "system" fn wndproc(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_COMMAND
                if (wparam.0 & 0xFFFF) as i32 == SEARCH
                    && ((wparam.0 >> 16) & 0xFFFF) as u32 == EN_CHANGE =>
            {
                note(&format!("text search={}", text(window, SEARCH)));
                LRESULT(0)
            }
            WM_COMMAND if ((wparam.0 >> 16) & 0xFFFF) as u32 == BN_CLICKED => {
                match (wparam.0 & 0xFFFF) as i32 {
                    SEARCH_BUTTON => {
                        note("pressed search");
                        search(window);
                    }
                    FIND_BUTTON => open_find(window),
                    id @ FIRST_RESULT..=6 => {
                        let n = id - FIRST_RESULT + 1;
                        let query = STATE.with_borrow(|s| s.query.clone());
                        set(window, OPENED, &format!("Opened {query} result {n}"));
                        note(&format!("opened result={n}"));
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            // A wheel turn anywhere in the window scrolls the list, as a
            // page scrolls under the pointer in a real app (and in
            // Freefall's simulated fixture).
            WM_MOUSEWHEEL if !FORWARDING_WHEEL.get() => {
                FORWARDING_WHEEL.set(true);
                // SAFETY: our own list box, the wheel message as it came.
                unsafe { SendMessageW(child(window, LIST), msg, Some(wparam), Some(lparam)) };
                FORWARDING_WHEEL.set(false);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == WATCH => {
                // SAFETY: our own list box.
                let top = unsafe { SendMessageW(child(window, LIST), LB_GETTOPINDEX, None, None) }.0
                    as i32;
                let moved = STATE.with_borrow_mut(|s| std::mem::replace(&mut s.top, top) != top);
                if moved {
                    note(&format!("scrolled top={top}"));
                }
                LRESULT(0)
            }
            WM_TIMER => {
                // SAFETY: ending our own process's message loop.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            WM_DESTROY => {
                // SAFETY: as above.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            // SAFETY: default handling for our own window.
            _ => unsafe { DefWindowProcW(window, msg, wparam, lparam) },
        }
    }

    fn control(
        parent: HWND,
        class: PCWSTR,
        text: &str,
        style: u32,
        id: i32,
        [x, y, width, height]: [i32; 4],
    ) {
        // SAFETY: a child of our own window; the strings outlive the call.
        let _ = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                &HSTRING::from(text),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | style),
                x,
                y,
                width,
                height,
                Some(parent),
                Some(HMENU(id as isize as _)),
                None,
                None,
            )
        };
    }

    pub fn run() {
        let log = std::env::args()
            .nth(1)
            .and_then(|path| OpenOptions::new().create(true).append(true).open(path).ok());
        STATE.with_borrow_mut(|s| s.log = log);
        // SAFETY: plain Win32 setup of our own window and controls.
        unsafe {
            let instance = GetModuleHandleW(None).unwrap_or_default();
            let class = w!("glide.fixture");
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH((5 + 1) as _),
                ..Default::default()
            });
            let Ok(window) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("glide fixture"),
                WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_VISIBLE.0),
                120,
                120,
                560,
                470,
                None,
                None,
                Some(instance.into()),
                None,
            ) else {
                return;
            };
            let edit = WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
            let button = WS_TABSTOP.0 | BS_PUSHBUTTON as u32;
            // A label just before the field gives it its accessible name, as
            // real apps label a search box (Freefall's simulated fixture
            // names its field "Search"; "Search for" keeps it apart from the
            // Search button); unlabeled, it was named by its id.
            control(window, w!("STATIC"), "Search for", 0, 0, [16, 0, 120, 15]);
            control(window, w!("EDIT"), "", edit, SEARCH, [16, 16, 300, 26]);
            control(
                window,
                w!("BUTTON"),
                "Search",
                button,
                SEARCH_BUTTON,
                [326, 16, 90, 26],
            );
            control(
                window,
                w!("BUTTON"),
                "Find",
                button,
                FIND_BUTTON,
                [426, 16, 90, 26],
            );
            control(
                window,
                w!("STATIC"),
                "No search yet",
                0,
                RESULT,
                [16, 54, 400, 22],
            );
            for n in 0..3 {
                control(
                    window,
                    w!("BUTTON"),
                    "",
                    button,
                    FIRST_RESULT + n,
                    [16, 82 + n * 32, 200, 26],
                );
                show(window, FIRST_RESULT + n, false);
            }
            control(
                window,
                w!("STATIC"),
                "Nothing opened",
                0,
                OPENED,
                [230, 82, 300, 22],
            );
            control(window, w!("STATIC"), "Password", 0, 0, [16, 186, 80, 22]);
            control(
                window,
                w!("EDIT"),
                SECRET,
                edit | ES_PASSWORD as u32,
                PASSWORD,
                [100, 182, 216, 26],
            );
            control(
                window,
                w!("EDIT"),
                "find in page",
                edit,
                FIND_BAR,
                [326, 182, 190, 26],
            );
            show(window, FIND_BAR, false);
            control(
                window,
                w!("LISTBOX"),
                "",
                WS_BORDER.0 | WS_VSCROLL.0 | LBS_NOTIFY as u32,
                LIST,
                [16, 222, 500, 190],
            );
            for row in 1..=100 {
                let line = HSTRING::from(format!("Row {row}"));
                SendMessageW(
                    child(window, LIST),
                    LB_ADDSTRING,
                    None,
                    Some(LPARAM(line.as_ptr() as isize)),
                );
            }
            let _ = SetTimer(Some(window), WATCH, WATCH_EVERY_MS, None);
            let _ = SetTimer(Some(window), 2, LIFETIME_MS, None);
            note(&format!("ready pid={}", std::process::id()));
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                // Ctrl+F anywhere in the window opens the find bar, as in a
                // real app's accelerator: it needs Ctrl really held.
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                if msg.message == WM_KEYDOWN && msg.wParam.0 == 'F' as usize && ctrl {
                    open_find(window);
                    continue;
                }
                // Enter in the search box searches, as in a real search box.
                if msg.message == WM_KEYDOWN
                    && msg.wParam.0 == VK_RETURN.0 as usize
                    && msg.hwnd == child(window, SEARCH)
                {
                    note("entered search");
                    search(window);
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
