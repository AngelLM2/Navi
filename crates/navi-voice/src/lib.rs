//! Speech to text, all on this computer: what is said never leaves it.

mod microphone;
mod models;
mod sound;
mod transcriber;

pub use microphone::{Microphone, MicrophoneError};
pub use models::{DownloadError, MODELS, VoiceModel};
pub use sound::RATE;
pub use transcriber::Transcriber;
