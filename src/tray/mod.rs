//! The tray icon: glide's home by the clock. It starts the brain when glide
//! starts, says how the brain is doing, and stops it on Quit.

#[cfg(windows)]
mod shell;
mod status;

#[cfg(windows)]
pub use shell::run;
pub use status::{BrainStatus, failure_message};
