//! The model, in a thread of its own: loaded when the person starts to speak, and out of the memory when
//! nobody has spoken for a while.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use tokio::sync::oneshot;
use transcribe_cpp::{Model, RunOptions, Session, SessionOptions, TranscriptStyle};

use crate::attention::Said;
use crate::call::Call;
use crate::sound;

/// After this long unused, the memory goes back to the computer.
const REST: Duration = Duration::from_secs(60);

enum Job {
    Prepare(PathBuf),
    Transcribe {
        model: PathBuf,
        samples: Vec<f32>,
        language: Option<String>,
        answer: oneshot::Sender<Result<String, String>>,
    },
}

pub struct Transcriber {
    /// Nothing once it is closed.
    thread: Mutex<Option<(mpsc::Sender<Job>, JoinHandle<()>)>>,
}

impl Drop for Transcriber {
    fn drop(&mut self) {
        self.close();
    }
}

impl Default for Transcriber {
    fn default() -> Self {
        Self::resting_after(REST)
    }
}

impl Transcriber {
    fn resting_after(rest: Duration) -> Self {
        let (jobs, inbox) = mpsc::channel();
        let thread = std::thread::spawn(move || work(&inbox, rest));
        Self { thread: Mutex::new(Some((jobs, thread))) }
    }

    /// Lets the model go, after what it is doing. It has to be called before the program ends: the engine
    /// brings the whole program down if a model is still loaded then.
    pub fn close(&self) {
        let thread = self.thread.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some((jobs, thread)) = thread {
            drop(jobs);
            // If it fell, it holds nothing any more.
            let _ = thread.join();
        }
    }

    fn send(&self, job: Job) -> bool {
        let thread = self.thread.lock().unwrap_or_else(PoisonError::into_inner);
        thread.as_ref().is_some_and(|(jobs, _)| jobs.send(job).is_ok())
    }

    /// Loads the model while the person still speaks, so the answer does not wait for it.
    pub fn prepare(&self, model: &Path) {
        // Closed, there is nothing to prepare for.
        self.send(Job::Prepare(model.to_owned()));
    }

    /// What was said in `samples` (16 kHz). `language` is a code like "pt"; without it, the model guesses.
    pub async fn transcribe(&self, model: &Path, samples: Vec<f32>, language: Option<&str>) -> Result<String, String> {
        let (answer, wait) = oneshot::channel();
        let job = Job::Transcribe { model: model.to_owned(), samples, language: language.map(str::to_owned), answer };
        let gone = || "a transcrição parou".to_owned();
        if !self.send(job) {
            return Err(gone());
        }
        wait.await.map_err(|_| gone())?
    }

    /// What was asked in a call, without the name; nothing if it was not a call. A sound just like theirs
    /// is enough: a name by itself is what models write worst.
    pub async fn asked(
        &self,
        model: &Path,
        call: &Call,
        said: &Said,
        language: Option<&str>,
    ) -> Result<Option<String>, String> {
        let all = match self.transcribe(model, said.samples.clone(), language).await {
            Ok(all) => all,
            // It is their call, whatever the model made of it.
            Err(_) if said.surely => String::new(),
            Err(why) => return Err(why),
        };
        if let Some(asked) = call.after_it(&all) {
            return Ok(Some(asked.to_owned()));
        }
        if !said.surely || call.is_someone_else(&all) {
            return Ok(None);
        }
        let after = said.samples.get(said.name..).unwrap_or_default();
        if !sound::has_sound(after) {
            return Ok(Some(String::new()));
        }
        self.transcribe(model, after.to_vec(), language).await.map(Some)
    }
}

/// The engine is made with these (`.cargo/config.toml`), and without one of them the system would close all
/// of Navi at the first word.
fn processor_can() -> bool {
    #[cfg(target_arch = "x86_64")]
    return is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("f16c")
        && is_x86_feature_detected!("bmi2");
    #[cfg(not(target_arch = "x86_64"))]
    true
}

fn work(inbox: &mpsc::Receiver<Job>, rest: Duration) {
    if !processor_can() {
        for job in inbox {
            if let Job::Transcribe { answer, .. } = job {
                let why = "o processador deste computador é antigo demais para a voz (falta AVX2)";
                // The person may have given up waiting.
                let _ = answer.send(Err(why.to_owned()));
            }
        }
        return;
    }
    transcribe_cpp::disable_logging();
    let mut loaded: Option<(PathBuf, Session)> = None;
    loop {
        let job = match inbox.recv_timeout(rest) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                loaded = None;
                match inbox.recv() {
                    Ok(job) => job,
                    Err(_) => return,
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        match job {
            Job::Prepare(model) => {
                // If it cannot be loaded, the transcription says why.
                let _ = load(&mut loaded, &model);
            }
            Job::Transcribe { model, samples, language, answer } => {
                let said = load(&mut loaded, &model).and_then(|session| {
                    let options =
                        RunOptions { language, transcript_style: TranscriptStyle::Clean, ..RunOptions::default() };
                    let mut write = |samples: &[f32]| {
                        session
                            .run(samples, &options)
                            .map(|said| said.text.trim().to_owned())
                            .map_err(|error| error.to_string())
                    };
                    // In some noises it loses itself, and goes on writing without end. With a little silence around the
                    // same sound, it usually does not.
                    write(&samples).or_else(|_| {
                        let silence = [0.0; sound::RATE as usize / 2];
                        write(&[&silence, samples.as_slice(), &silence].concat())
                    })
                });
                // The person may have given up waiting.
                let _ = answer.send(said);
            }
        }
    }
}

fn load<'a>(loaded: &'a mut Option<(PathBuf, Session)>, model: &Path) -> Result<&'a mut Session, String> {
    if loaded.as_ref().is_none_or(|(path, _)| path != model) {
        // The old one out first: never two in the memory.
        *loaded = None;
        let threads = std::thread::available_parallelism().map_or(4, |cores| (cores.get() / 2).clamp(2, 8));
        let options = SessionOptions { n_threads: threads as i32, ..SessionOptions::default() };
        let session = Model::load(model)
            .and_then(|loaded| loaded.session_with(&options))
            .map_err(|error| format!("não consegui abrir o modelo de voz: {error}"))?;
        *loaded = Some((model.to_owned(), session));
    }
    loaded.as_mut().map(|(_, session)| session).ok_or_else(|| "sem modelo".to_owned())
}
