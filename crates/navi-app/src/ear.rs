//! The voice, or its absence: compiled without the `voice` feature, Navi has no ears and says so.

#[cfg(feature = "voice")]
pub use navi_voice::{Call, Ear, Ears, Heard, Lesson, MODELS, Microphone, Said, Transcriber, VoiceModel};

#[cfg(not(feature = "voice"))]
pub use deaf::{Call, Ear, Ears, Heard, Lesson, MODELS, Microphone, Said, Transcriber, VoiceModel};

#[cfg(not(feature = "voice"))]
#[allow(dead_code)]
mod deaf {
    use std::convert::Infallible;
    use std::path::{Path, PathBuf};

    use serde::{Deserialize, Serialize};

    const NO_VOICE: &str = "Este Navi foi compilado sem voz.";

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
            Err(NO_VOICE.to_owned())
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
            Err(NO_VOICE.to_owned())
        }
        pub async fn asked(
            &self,
            _model: &Path,
            _call: &Call,
            _said: &Said,
            _language: Option<&str>,
        ) -> Result<Option<String>, String> {
            Err(NO_VOICE.to_owned())
        }
    }

    #[derive(Clone, Default)]
    pub struct Said {
        pub samples: Vec<f32>,
        pub surely: bool,
    }

    pub enum Heard {
        Take(Vec<f32>),
        Called(Said),
        Said(Said),
    }

    pub enum Ear {
        Open,
        Heard(Heard),
        Deaf(String),
    }

    #[derive(Clone, Default, Serialize, Deserialize)]
    pub struct Name;

    #[derive(Clone, Default, Serialize, Deserialize)]
    pub struct Call {
        #[serde(skip)]
        pub name: Name,
    }

    impl Call {
        pub fn called(&self) -> &str {
            "Navi"
        }
        pub fn is_known(&self) -> bool {
            false
        }
        pub fn grow(&mut self, _so_far: &[f32]) -> Result<(), String> {
            Err(NO_VOICE.to_owned())
        }
    }

    #[derive(Default)]
    pub struct Lesson(());

    impl Lesson {
        pub fn of(_called: &str) -> Self {
            Self(())
        }
        pub fn line(&self) -> Option<(String, usize, usize)> {
            None
        }
        pub fn take(&mut self, _samples: &[f32], _said: &str) -> Result<(), String> {
            Err(NO_VOICE.to_owned())
        }
        pub fn learned(&self) -> Option<&Call> {
            None
        }
    }

    pub struct Ears;

    impl Ears {
        pub fn open(_name: Name, _tell: impl Fn(Ear) + Send + 'static) -> Self {
            Self
        }
        pub fn level(&self) -> f32 {
            0.0
        }
        pub fn know(&self, _name: Name) {}
        pub fn learn(&self, _on: bool) {}
        pub fn rest(&self, _on: bool) {}
        pub fn never_mind(&self) {}
        pub fn enough(&self) {}
    }
}
