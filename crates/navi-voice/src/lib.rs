//! Speech to text, all on this computer: what is said never leaves it.

mod attention;
mod call;
mod ears;
mod microphone;
mod models;
mod name;
mod sound;
mod transcriber;

pub use attention::{Attention, Heard, Said};
pub use call::{Call, Lesson};
pub use ears::{Ear, Ears};
pub use microphone::{Microphone, MicrophoneError};
pub use models::{DownloadError, MODELS, VoiceModel};
pub use name::{Found, Name, NotAName};
pub use sound::RATE;
pub use transcriber::Transcriber;
