//! Voice: recording a push to talk, or a request after "Hey glide", for
//! the brain to transcribe; and glide's replies, said aloud.

pub mod hold;
#[cfg(windows)]
pub mod listener;
#[cfg(windows)]
mod microphone;
pub mod recording;
pub mod speaker;
pub mod wake;

#[cfg(windows)]
pub use microphone::Microphone;
pub use recording::Recording;
