//! A spoken task on this computer: the real screen, accessibility and input
//! backends of Freefall's Windows client, with the same disclosure, Private
//! mode and Esc-twice stop as a typed task.

use std::time::Duration;

use freefall_client_core::privacy::{CaptureScope, TargetBinding, WindowInfo};
use freefall_client_core::protocol::{DisplayInfo, Mode};
use freefall_client_core::runner::Args;
use freefall_client_core::transport::WsTransport;
use freefall_client_core::{Client, ClientConfig};
use freefall_windows::{CLIENT_NAME, disclosure, win};

use super::spoken::{Shared, run_spoken_task};

const CONNECT: Duration = Duration::from_secs(5);

/// Run what `pcm` says as one task, with the client's own options
/// (`--brain`, `--mode`, `--private`, `--seconds`).
pub fn run(a: &Args, pcm: &[u8], output: impl FnMut(String)) -> Result<(), String> {
    eprintln!("{}", disclosure(a));
    win::init()?;
    let target = a.private.as_deref().map(win::find_target).transpose()?;
    let backends = win::backends(target, a.mode == Mode::Background)?;
    let monitor = win::monitor::Monitor::start()?;
    let mut config = ClientConfig::new(CLIENT_NAME);
    config.mode = a.mode;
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
    let mut connection = Shared::new(WsTransport::connect(&a.brain, CONNECT)?);
    let mut client = Client::new(config, connection.clone(), backends);
    // The session owns the monitor; its hooks come off when the session ends.
    client.set_user_monitor(Box::new(move || monitor.drain()));
    let created = client.start(CONNECT)?;
    let mut output = output;
    output(format!(
        "session {} with {}",
        created.session, created.brain
    ));
    client.capture_once()?;
    let budget = Duration::from_secs(a.seconds);
    run_spoken_task(
        &mut client,
        &mut connection,
        &created.session,
        pcm,
        budget,
        output,
    )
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
