//! The tray icon: glide's home by the clock. It starts the brain when glide
//! starts, says how the brain is doing, and stops it on Quit.

#[cfg(windows)]
mod agents;
#[cfg(windows)]
mod controls;
#[cfg(windows)]
mod hands_free;
#[cfg(windows)]
mod model_dialog;
#[cfg(windows)]
mod popover;
pub mod recent;
#[cfg(windows)]
mod shell;
pub mod state;
mod status;
#[cfg(windows)]
mod talk_key;
pub mod task;
pub mod task_log;
pub mod task_process;
pub mod waiting;
#[cfg(windows)]
mod welcome;

#[cfg(windows)]
pub use shell::{TRAY_MUTEX, run};
pub use status::{BrainStatus, failure_message};

/// The token this tray's brain is started with, made once per tray run;
/// None if Windows gave no randomness, and the brain then runs unowned (no
/// Drive). See `session::owner`.
#[cfg(windows)]
fn owner_token() -> Option<&'static crate::session::owner::OwnerToken> {
    static TOKEN: std::sync::OnceLock<Option<crate::session::owner::OwnerToken>> =
        std::sync::OnceLock::new();
    TOKEN
        .get_or_init(|| {
            crate::session::owner::OwnerToken::generate()
                .inspect_err(|e| eprintln!("the brain runs unowned (no Drive): {e}"))
                .ok()
        })
        .as_ref()
}

/// The environment the tray's glide processes get: the owner token, so
/// their sessions can prove they are glide's.
#[cfg(windows)]
fn owner_environment() -> Vec<(&'static str, &'static str)> {
    owner_token()
        .map(|token| vec![(crate::session::owner::TOKEN_ENV, token.secret())])
        .unwrap_or_default()
}

/// `glide.exe`, next to this program (the tray is `glide-tray.exe`).
#[cfg(windows)]
fn glide_exe() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("glide.exe")))
        .unwrap_or_else(|| std::path::PathBuf::from("glide.exe"))
}
