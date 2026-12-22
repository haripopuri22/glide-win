//! glide's own client sessions: Freefall's client core and Windows
//! backends, run by glide so it can send speech, and later draw where it
//! acts and ask consent for Drive.

#[cfg(windows)]
pub mod background_typing;
pub mod confirm;
#[cfg(windows)]
pub mod desktop;
pub mod editable_documents;
pub mod focus;
pub mod frame_clock;
pub mod fresh_capture;
#[cfg(windows)]
pub mod live;
pub mod long_scroll;
pub mod open_app;
pub mod options;
pub mod owner;
pub mod safe_typing;
pub mod select_all_key;
pub mod single_line_fields;
pub mod task;
pub mod threaded;

pub use task::{Ask, MEMORY_ON_STDIN, take_memory_from_tray};
