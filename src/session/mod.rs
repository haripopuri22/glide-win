//! glide's own client sessions: Freefall's client core and Windows
//! backends, run by glide so it can send speech, and later draw where it
//! acts and ask consent for Drive.

#[cfg(windows)]
pub mod desktop;
pub mod no_terminal_typing;
pub mod open_app;
pub mod options;
pub mod owner;
pub mod task;

pub use task::Ask;
