//! The model, in a thread of its own: loaded when the person starts to speak, and out of the memory when
//! nobody has spoken for a while.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use tokio::sync::oneshot;
use transcribe_cpp::{Model, RunOptions, Session, SessionOptions, TranscriptStyle};

/// After this long unused, the memory goes back to the computer.
const REST: Duration = Duration::from_secs(180);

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
    jobs: mpsc::Sender<Job>,
}

impl Default for Transcriber {
    fn default() -> Self {
        Self::resting_after(REST)
    }
}

impl Transcriber {
    fn resting_after(rest: Duration) -> Self {
        let (jobs, inbox) = mpsc::channel();
        std::thread::spawn(move || work(&inbox, rest));
        Self { jobs }
    }

    /// Loads the model while the person still speaks, so the answer does not wait for it.
    pub fn prepare(&self, model: &Path) {
        // The thread lives as long as this does.
        let _ = self.jobs.send(Job::Prepare(model.to_owned()));
    }

    /// What was said in `samples` (16 kHz). `language` is a code like "pt"; without it, the model guesses.
    pub async fn transcribe(&self, model: &Path, samples: Vec<f32>, language: Option<&str>) -> Result<String, String> {
        let (answer, wait) = oneshot::channel();
        let job = Job::Transcribe { model: model.to_owned(), samples, language: language.map(str::to_owned), answer };
        let gone = || "a transcrição parou".to_owned();
        self.jobs.send(job).map_err(|_| gone())?;
        wait.await.map_err(|_| gone())?
    }
}

fn work(inbox: &mpsc::Receiver<Job>, rest: Duration) {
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
                    session
                        .run(&samples, &options)
                        .map(|said| said.text.trim().to_owned())
                        .map_err(|error| error.to_string())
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
