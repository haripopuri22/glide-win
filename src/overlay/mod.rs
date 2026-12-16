//! The overlay: a marker where glide is about to act.

#[cfg(windows)]
mod caret;
pub mod marks;
#[cfg(windows)]
mod showing_input;
#[cfg(windows)]
mod window;

#[cfg(windows)]
pub use showing_input::ShowingInput;
#[cfg(windows)]
pub use window::Overlay;
