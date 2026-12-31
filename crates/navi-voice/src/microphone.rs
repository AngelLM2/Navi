//! The system's microphone, and listening only between a press and a release.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Data, ErrorKind, FromSample, SampleFormat, SizedSample};

use crate::sound;

/// Someone who forgot the key pressed stops here.
const LONGEST_SECONDS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MicrophoneError {
    #[error("Não achei nenhum microfone.")]
    None,
    #[error("O Windows não deixou o Navi usar o microfone. Libere em Configurações, Privacidade, Microfone.")]
    Refused,
    #[error("O microfone está ocupado em outro programa.")]
    Busy,
    #[error("O microfone falhou: {0}")]
    Failed(String),
}

impl From<cpal::Error> for MicrophoneError {
    fn from(error: cpal::Error) -> Self {
        match error.kind() {
            ErrorKind::PermissionDenied => Self::Refused,
            ErrorKind::DeviceBusy => Self::Busy,
            ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => Self::None,
            _ => Self::Failed(error.to_string()),
        }
    }
}

#[derive(Default)]
struct Heard {
    samples: Mutex<Vec<f32>>,
    level: AtomicU32,
    failure: Mutex<Option<MicrophoneError>>,
}

/// The microphone, open. Dropped, it closes and forgets what it heard.
pub struct Microphone {
    heard: Arc<Heard>,
    rate: u32,
    close: mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Microphone {
    /// Opens the system's default microphone. It takes a moment: not for the window's thread.
    pub fn open() -> Result<Self, MicrophoneError> {
        let heard = Arc::new(Heard::default());
        let (close, closed) = mpsc::channel::<()>();
        let (opened, opening) = mpsc::channel();
        let (ears, failed) = (heard.clone(), heard.clone());
        let mut most = usize::MAX;
        let hears = move |sounds: &[f32], rate: u32| {
            most = most.min(LONGEST_SECONDS * rate as usize);
            let mut samples = ears.samples.lock().unwrap_or_else(PoisonError::into_inner);
            if samples.len() < most {
                samples.extend_from_slice(sounds);
                ears.level.store(sound::loudness(sounds).to_bits(), Ordering::Relaxed);
            }
        };
        let fails = move |error| {
            failed.failure.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(error);
        };
        // A stream stays in the thread that made it.
        let thread = std::thread::spawn(move || match listen(hears, fails) {
            Ok((stream, rate)) => {
                // It fails only if nobody waits any more, and then `closed` ends too.
                let _ = opened.send(Ok(rate));
                let _ = closed.recv();
                drop(stream);
            }
            Err(error) => {
                let _ = opened.send(Err(error));
            }
        });
        let rate = opening.recv().map_err(|_| MicrophoneError::Failed("não abriu".to_owned()))??;
        Ok(Self { heard, rate, close, thread: Some(thread) })
    }

    /// How loud it is now, 0 to 1.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.heard.level.load(Ordering::Relaxed))
    }

    /// Closes it and gives what was said, ready for a model; nothing if there was only silence.
    pub fn finish(mut self) -> Result<Option<Vec<f32>>, MicrophoneError> {
        self.shut();
        if let Some(failure) = self.heard.failure.lock().unwrap_or_else(PoisonError::into_inner).take() {
            return Err(failure);
        }
        let samples = std::mem::take(&mut *self.heard.samples.lock().unwrap_or_else(PoisonError::into_inner));
        let samples = sound::to_model_rate(&samples, self.rate);
        Ok(sound::has_sound(&samples).then_some(samples))
    }

    fn shut(&mut self) {
        let _ = self.close.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.shut();
    }
}

/// Opens it: `hears` gets the sound as it comes, one channel, and its rate; `fails`, why it stopped.
pub(crate) fn listen(
    mut hears: impl FnMut(&[f32], u32) + Send + 'static,
    fails: impl Fn(MicrophoneError) + Send + 'static,
) -> Result<(cpal::Stream, u32), MicrophoneError> {
    let device = cpal::default_host().default_input_device().ok_or(MicrophoneError::None)?;
    let config = device.default_input_config()?;
    let channels = usize::from(config.channels()).max(1);
    let rate = config.sample_rate();
    let format = config.sample_format();
    let hears = |read: fn(&Data, usize, &mut Vec<f32>)| {
        let mut samples = Vec::new();
        device.build_input_stream_raw(
            config.into(),
            format,
            move |data: &Data, _: &_| {
                samples.clear();
                read(data, channels, &mut samples);
                hears(&samples, rate);
            },
            move |error: cpal::Error| {
                // These are only hiccups: it goes on listening.
                if !matches!(error.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged) {
                    fails(error.into());
                }
            },
            None,
        )
    };
    let stream = match format {
        SampleFormat::I8 => hears(mixed::<i8>),
        SampleFormat::I16 => hears(mixed::<i16>),
        SampleFormat::I24 => hears(mixed::<cpal::I24>),
        SampleFormat::I32 => hears(mixed::<i32>),
        SampleFormat::U8 => hears(mixed::<u8>),
        SampleFormat::U16 => hears(mixed::<u16>),
        SampleFormat::F32 => hears(mixed::<f32>),
        SampleFormat::F64 => hears(mixed::<f64>),
        other => return Err(MicrophoneError::Failed(format!("formato {other} desconhecido"))),
    }?;
    stream.play()?;
    Ok((stream, rate))
}

/// All the channels into one.
fn mixed<T: SizedSample>(data: &Data, channels: usize, samples: &mut Vec<f32>)
where
    f32: FromSample<T>,
{
    let Some(data) = data.as_slice::<T>() else { return };
    samples.extend(
        data.chunks_exact(channels)
            .map(|frame| frame.iter().map(|sample| f32::from_sample_(*sample)).sum::<f32>() / channels as f32),
    );
}
