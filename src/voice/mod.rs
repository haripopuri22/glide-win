//! Voice: recording a push to talk for the brain to transcribe.

#[cfg(windows)]
mod microphone;
pub mod recording;

#[cfg(windows)]
pub use microphone::Microphone;
pub use recording::Recording;
