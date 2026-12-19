//! Voice: recording a push to talk, or a request after "Hey glide", for
//! the brain to transcribe.

pub mod hold;
#[cfg(windows)]
pub mod listener;
#[cfg(windows)]
mod microphone;
pub mod recording;
pub mod wake;

#[cfg(windows)]
pub use microphone::Microphone;
pub use recording::Recording;
