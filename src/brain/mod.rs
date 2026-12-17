//! Freefall's brain, run by the app: the bundled Python serving app sessions
//! on a loopback port the app picks.

mod announce;
#[cfg(windows)]
mod group;
mod launch;
#[cfg(windows)]
mod listeners;
mod port;
mod process;

pub use announce::{Announcement, announced_owner, announced_port};
#[cfg(windows)]
pub use group::ProcessGroup;
pub use launch::{Endpoint, Launch, bundled_python};
pub use port::{GLIDE_PORT, free_loopback_port, loopback_port_preferring};
pub use process::{BrainProcess, StartError};
