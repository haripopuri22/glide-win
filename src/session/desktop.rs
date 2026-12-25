//! A task on this computer: the real screen, accessibility and input
//! backends of Freefall's Windows client, with its disclosure, Private mode
//! and Esc-twice stop, for typed and spoken tasks alike.

use std::time::Duration;

use freefall_client_core::privacy::{CaptureScope, TargetBinding, WindowInfo};
use freefall_client_core::protocol::{DisplayInfo, Mode};
use freefall_client_core::runner::Args;
use freefall_client_core::transport::WsTransport;
use freefall_client_core::{Client, ClientConfig};
use freefall_windows::{CLIENT_NAME, disclosure, win};

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::background_typing::{BackgroundTyping, ElementActions, WindowControl};
use super::confirm::{Confirming, approve_without_asking, ask_in_a_box, ignore_answer_clicks};
use super::editable_documents::{self, EditableDocuments};
use super::fresh_capture::FreshCapture;
use super::long_scroll::LongScroll;
use super::open_app;
use super::options::TaskOptions;
use super::owner::{OwnerProof, OwnerToken};
use super::safe_typing::{SafeTyping, typing_refused};
use super::select_all_key::SelectAllKey;
use super::single_line_fields::{self, SingleLineFields};
use super::task::{Ask, Shared, run_task, stay_connected};
use super::threaded::{MediaSender, Threaded};
use crate::brain::announced_owner;
use crate::overlay::{Overlay, ShowingInput};

const CONNECT: Duration = Duration::from_secs(5);
const DRIVE_WARNING: &str = "Drive mode: glide moves your mouse and types on your keyboard. \
     Keep your hands off them until it is done, or press Esc twice to stop it.";
/// How often an app session sends a fresh frame, as a task does.
const FRAME_EVERY: Duration = Duration::from_secs(1);

/// Run `ask` as one task, with the client's own options (`--brain`,
/// `--mode`, `--private`, `--seconds`) and Drive consent.
pub fn run(options: &TaskOptions, ask: Ask, mut output: impl FnMut(String)) -> Result<(), String> {
    let (mut client, mut connection, session, _) =
        start(&options.client, options.drive_consent, &mut output)?;
    let budget = Duration::from_secs(options.client.seconds);
    run_task(&mut client, &mut connection, &session, ask, budget, output)
}

/// Stay the brain's app (`glide app`) until Esc twice or the brain closes,
/// so other agents can work through it; `--seconds` does not apply.
pub fn stay(a: &Args, mut output: impl FnMut(String)) -> Result<(), String> {
    let (mut client, _connection, _session, _) = start(a, false, &mut output)?;
    stay_connected(&mut client, FRAME_EVERY, || true, output)
}

/// Talk with a Live model (`glide live`), in the mode and scope given,
/// until Live ends or Esc twice.
pub fn live(
    options: &TaskOptions,
    choice: &super::live::LiveChoice,
    show: impl FnMut(String),
    mut output: impl FnMut(String),
) -> Result<(), String> {
    let (mut client, _connection, _session, media) =
        start(&options.client, options.drive_consent, &mut output)?;
    super::live::converse(&mut client, media, choice, show, output)
}

type Connection = Shared<Confirming<OwnerProof<Threaded>>>;

/// A started session with a first frame sent: the client, its connection,
/// the session id, and a sender of media frames for Live's microphone. `drive_consent` is the user's explicit yes to Drive.
fn start(
    a: &Args,
    drive_consent: bool,
    output: &mut impl FnMut(String),
) -> Result<(Client<Connection>, Connection, String, MediaSender), String> {
    eprintln!("{}", disclosure(a));
    if a.mode == Mode::Drive {
        eprintln!("{DRIVE_WARNING}");
    }
    win::init()?;
    let target = a
        .private
        .as_deref()
        .map(|name| find_target(name, a.mode))
        .transpose()?;
    if a.mode == Mode::Drive
        && let Some(binding) = target
    {
        open_app::process_to_front(binding.pid);
    }
    let mut backends = win::backends(target, a.mode == Mode::Background)?;
    let input = std::mem::replace(&mut backends.input, Box::new(NoInput));
    backends.input = Box::new(LongScroll::new(input));
    // Ctrl+A selects all even in a plain Win32 box that ignores it.
    let input = std::mem::replace(&mut backends.input, Box::new(NoInput));
    backends.input = Box::new(SelectAllKey::new(
        input,
        Box::new(single_line_fields::select_all_in_focused_edit),
    ));
    let capture = std::mem::replace(&mut backends.capture, Box::new(NoCapture));
    backends.capture = Box::new(FreshCapture::new(capture));
    // Notepad's text area is a Document: listed as the text field it is.
    let ax = std::mem::replace(&mut backends.ax, Box::new(NoAx));
    backends.ax = Box::new(EditableDocuments::new(
        ax,
        Box::new(editable_documents::writable_documents),
    ));
    // A native one-line text box is a textfield, as on the Mac.
    let ax = std::mem::replace(&mut backends.ax, Box::new(NoAx));
    backends.ax = Box::new(SingleLineFields::new(
        ax,
        Box::new(single_line_fields::Win32Edits),
    ));
    // Multitask: Background typing reaches the control it clicked, while
    // the user keeps working in another app.
    let mut typing_point = None;
    if a.mode == Mode::Background && target.is_some() {
        let input = std::mem::replace(&mut backends.input, Box::new(NoInput));
        let typing = BackgroundTyping::new(input, WindowControl);
        let ax = std::mem::replace(&mut backends.ax, Box::new(NoAx));
        backends.ax = Box::new(ElementActions::new(ax, typing.typing_point()));
        typing_point = Some(typing.typing_point());
        backends.input = Box::new(typing);
    }
    // Only modes that act post input; a missing overlay never stops a task.
    if a.mode != Mode::DryRun
        && let Ok(overlay) = Overlay::start()
    {
        let input = std::mem::replace(&mut backends.input, Box::new(NoInput));
        backends.input = Box::new(ShowingInput::new(input, overlay));
    }
    if a.mode == Mode::Drive && target.is_none() {
        let input = std::mem::replace(&mut backends.input, Box::new(NoInput));
        backends.input = Box::new(SafeTyping::new(input, typing_refused));
    }
    let monitor = win::monitor::Monitor::start()?;
    let mut config = ClientConfig::new(CLIENT_NAME);
    config.mode = a.mode;
    config.drive_consent = drive_consent;
    if let (Some(name), Some(binding)) = (&a.private, target) {
        let displays = backends.capture.displays();
        let display = match displays.as_slice() {
            [] => return Err("no display".into()),
            [only] => only.id,
            all => private_display(binding, all, &backends.capture.windows())
                .ok_or_else(|| format!("no visible window of {name:?} on any display"))?,
        };
        config.scope = CaptureScope::Private {
            display,
            binding,
            name: name.clone(),
        };
    }
    // Read all the time, so the brain's pings are answered mid-step.
    let transport = Threaded::new(WsTransport::connect(&a.brain, CONNECT)?);
    let media = transport.media_sender();
    let proven = OwnerProof::new(transport, owner_token(&a.brain)?);
    // The brain's confirmations go to the user; the click that answers one
    // is theirs, not a takeover.
    let asked = Arc::new(AtomicBool::new(false));
    let never_ask = crate::settings::Settings::load(&crate::settings::settings_file()).never_ask;
    let connection = if never_ask {
        eprintln!(
            "every box is off (confirm=never in settings.txt): glide sends, deletes and pays without asking. Esc twice stops it."
        );
        // No box is shown, so no click answers one: a click or a move right
        // after such a step is the user taking over, and must count.
        let unseen = Arc::new(AtomicBool::new(false));
        Shared::new(Confirming::new(
            proven,
            Box::new(approve_without_asking),
            unseen,
        ))
    } else {
        Shared::new(Confirming::new(
            proven,
            Box::new(ask_in_a_box),
            asked.clone(),
        ))
    };
    let mut client = Client::new(config, connection.clone(), backends);
    // The focus the gate is told of is where the keys go: in Background, the
    // control last clicked, or before a click the app's only text field.
    match typing_point {
        Some(point) => client.set_focus_reader(Box::new(move |target| {
            let Some(bound) = target else {
                return super::focus::focused(target);
            };
            let at = point.report(bound.pid, || super::focus::sole_text_field(bound));
            super::focus::clicked_control(target, at)
        })),
        None => client.set_focus_reader(Box::new(super::focus::focused)),
    }
    // A Live lookup on the full screen reads the app in front.
    client.set_lookup_target(Box::new(super::focus::front_app));
    // The session owns the monitor; its hooks come off when the session ends.
    if matches!(a.mode, Mode::Background | Mode::Drive) {
        let in_front = a.mode == Mode::Drive;
        client.set_opener(Box::new(move |name| {
            open_app::switch_or_open(name, in_front)
        }));
    }
    client.set_user_monitor(Box::new(ignore_answer_clicks(
        move || monitor.drain(),
        asked,
    )));
    let created = client.start(CONNECT)?;
    output(format!(
        "session {} with {}",
        created.session, created.brain
    ));
    client.capture_once()?;
    Ok((client, connection, created.session, media))
}

/// The owner token for the brain at `url`: the one the tray handed this
/// process, else the one the tray announced for that brain's port.
fn owner_token(url: &str) -> Result<Option<OwnerToken>, String> {
    if let Some(token) = OwnerToken::from_environment()? {
        return Ok(Some(token));
    }
    Ok(port_of(url).and_then(|port| announced_owner(&crate::run_brain::announce_file(), port)))
}

/// The port of `ws://host:PORT/...`.
fn port_of(url: &str) -> Option<u16> {
    let authority = url.split("://").nth(1)?.split('/').next()?;
    authority.rsplit_once(':')?.1.parse().ok()
}

/// File Explorer's program is also the taskbar, the desktop and the tray:
/// sharing "only its windows" would share those too.
const SHELL_PROGRAM: &str = "explorer";
const SHELL_REFUSED: &str = "File Explorer cannot be the one app glide shares: its program also \
     draws the taskbar and the desktop. Leave the app empty to share the screen instead";

/// The `--private` app's window. Background and Drive open the app if it
/// isn't running (Background without taking the user's focus); Guide and a
/// dry run never act, so they only look.
fn find_target(name: &str, mode: Mode) -> Result<TargetBinding, String> {
    if open_app::program_name(name).eq_ignore_ascii_case(SHELL_PROGRAM) {
        return Err(SHELL_REFUSED.into());
    }
    let window = open_app::window_name(name);
    if !matches!(mode, Mode::Background | Mode::Drive) {
        return win::find_target(window).map_err(|e| format!("{e} (this mode opens nothing)"));
    }
    open_app::find_or_open(
        name,
        || open_app::look(window),
        || {
            let program = open_app::program_name(name);
            let path = open_app::resolve(program, &open_app::places()).ok_or_else(|| {
                format!("no app named {name:?} is installed where glide can find it")
            })?;
            eprintln!("{name} isn't running; glide is opening {}", path.display());
            open_app::open(&path, mode == Mode::Drive)
        },
        open_app::WINDOW_WAIT,
    )
}

/// Stands in for the capture backend for the moment it is wrapped.
struct NoCapture;

impl freefall_client_core::backend::Capture for NoCapture {
    fn displays(&self) -> Vec<DisplayInfo> {
        Vec::new()
    }

    fn display_bounds(&self, _: u32) -> Option<[f64; 4]> {
        None
    }

    fn windows(&self) -> Vec<WindowInfo> {
        Vec::new()
    }

    fn grab(
        &mut self,
        _: u32,
        _: &freefall_client_core::privacy::CapturePlan,
    ) -> Result<freefall_client_core::backend::Frame, String> {
        Err("no capture".into())
    }
}

/// Stands in for the accessibility backend for the moment it is wrapped.
struct NoAx;

impl freefall_client_core::backend::Accessibility for NoAx {
    fn tree(
        &mut self,
        _: TargetBinding,
        _: [f64; 4],
        _: [u32; 2],
    ) -> Result<Vec<freefall_client_core::privacy::AxNode>, String> {
        Ok(Vec::new())
    }

    fn act(
        &mut self,
        _: TargetBinding,
        _: &freefall_client_core::protocol::AxElement,
        _: &freefall_client_core::backend::AxAction,
    ) -> Result<&'static str, String> {
        Err("no accessibility".into())
    }
}

/// Stands in for the input backend for the moment it is wrapped.
struct NoInput;

impl freefall_client_core::backend::Input for NoInput {
    fn name(&self) -> &'static str {
        "none"
    }

    fn post(
        &mut self,
        _: &[freefall_client_core::plan::PlannedEvent],
        _: Mode,
        _: Option<TargetBinding>,
    ) -> Result<&'static str, String> {
        Err("no input".into())
    }
}

/// The display that shows most of the app's topmost visible window, as the
/// client picks it (its own helper is private to it).
fn private_display(
    binding: TargetBinding,
    displays: &[DisplayInfo],
    windows: &[WindowInfo],
) -> Option<u32> {
    windows
        .iter()
        .filter(|w| w.owner == binding && w.on_screen)
        .find_map(|window| {
            displays
                .iter()
                .map(|d| {
                    (
                        d.id,
                        overlap(
                            window.rect,
                            [d.origin[0], d.origin[1], d.width_pt, d.height_pt],
                        ),
                    )
                })
                .filter(|&(_, area)| area > 0.0)
                // On equal areas keep the earlier display (primary first).
                .fold(None, |best: Option<(u32, f64)>, (id, area)| match best {
                    Some((_, best_area)) if best_area >= area => best,
                    _ => Some((id, area)),
                })
                .map(|(id, _)| id)
        })
}

fn overlap(a: [f64; 4], b: [f64; 4]) -> f64 {
    let width = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let height = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    if width > 0.0 && height > 0.0 {
        width * height
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(id: u32, x: f64) -> DisplayInfo {
        DisplayInfo {
            id,
            width_pt: 100.0,
            height_pt: 100.0,
            scale: 1.0,
            origin: [x, 0.0],
        }
    }

    #[test]
    fn the_display_showing_most_of_the_window_is_chosen() {
        let binding = TargetBinding {
            pid: 7,
            start_time: 1,
        };
        let window = WindowInfo {
            owner: binding,
            rect: [80.0, 0.0, 50.0, 50.0],
            on_screen: true,
        };
        let displays = [display(1, 0.0), display(2, 100.0)];
        assert_eq!(
            private_display(binding, &displays, std::slice::from_ref(&window)),
            Some(2)
        );
        let even = WindowInfo {
            rect: [75.0, 0.0, 50.0, 50.0],
            ..window
        };
        assert_eq!(private_display(binding, &displays, &[even]), Some(1));
    }
}
