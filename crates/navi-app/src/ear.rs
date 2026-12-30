//! The voice, or its absence: compiled without the `voice` feature, Navi has no ears and says so.

#[cfg(feature = "voice")]
pub use navi_voice::{MODELS, Microphone, Transcriber, VoiceModel};

#[cfg(not(feature = "voice"))]
pub use deaf::{MODELS, Microphone, Transcriber, VoiceModel};

#[cfg(not(feature = "voice"))]
mod deaf {
    use std::convert::Infallible;
    use std::path::{Path, PathBuf};

    pub struct VoiceModel {
        pub id: &'static str,
        pub name: &'static str,
        pub about: &'static str,
        never: Infallible,
    }

    pub const MODELS: [VoiceModel; 0] = [];

    impl VoiceModel {
        pub fn find(_id: &str) -> Option<&'static Self> {
            None
        }
        pub fn path(&self, _folder: &Path) -> PathBuf {
            match self.never {}
        }
        pub fn is_here(&self, _folder: &Path) -> bool {
            match self.never {}
        }
        pub async fn download(&self, _folder: &Path, _progress: impl Fn(f32)) -> Result<(), String> {
            match self.never {}
        }
        pub fn remove(&self, _folder: &Path) -> std::io::Result<()> {
            match self.never {}
        }
    }

    pub struct Microphone(Infallible);

    impl Microphone {
        pub fn open() -> Result<Self, String> {
            Err("Este Navi foi compilado sem voz.".to_owned())
        }
        pub fn level(&self) -> f32 {
            match self.0 {}
        }
        pub fn finish(self) -> Result<Option<Vec<f32>>, String> {
            match self.0 {}
        }
    }

    #[derive(Default)]
    pub struct Transcriber;

    impl Transcriber {
        pub fn prepare(&self, _model: &Path) {}
        pub fn close(&self) {}
        pub async fn transcribe(
            &self,
            _model: &Path,
            _samples: Vec<f32>,
            _language: Option<&str>,
        ) -> Result<String, String> {
            Err("Este Navi foi compilado sem voz.".to_owned())
        }
    }
}
