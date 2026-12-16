//! Freefall's brain, run by the app: the bundled Python serving app sessions
//! on a loopback port the app picks.

#[cfg(windows)]
mod group;
mod launch;
#[cfg(windows)]
mod listeners;
mod port;
mod process;

pub use launch::{Endpoint, Launch, bundled_python};
pub use port::free_loopback_port;
pub use process::{BrainProcess, StartError};
