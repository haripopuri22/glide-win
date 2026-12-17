//! The tray icon: glide's home by the clock. It starts the brain when glide
//! starts, says how the brain is doing, and stops it on Quit.

#[cfg(windows)]
mod agents;
#[cfg(windows)]
mod popover;
#[cfg(windows)]
mod shell;
mod status;
#[cfg(windows)]
mod talk_key;
pub mod task;
pub mod task_process;

#[cfg(windows)]
pub use shell::run;
pub use status::{BrainStatus, failure_message};

/// `glide.exe`, next to this program (the tray is `glide-tray.exe`).
#[cfg(windows)]
fn glide_exe() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("glide.exe")))
        .unwrap_or_else(|| std::path::PathBuf::from("glide.exe"))
}
