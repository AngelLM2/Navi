//! The models, and bringing one to this computer: only when asked, and only if it is the right file.

use std::path::{Path, PathBuf};

use futures::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceModel {
    pub id: &'static str,
    pub name: &'static str,
    /// For the person to choose by.
    pub about: &'static str,
    pub bytes: u64,
    url: &'static str,
    sha256: &'static str,
}

pub const MODELS: [VoiceModel; 2] = [
    VoiceModel {
        id: "nano",
        name: "Leve",
        about: "335 MB, até 0,8 GB de memória enquanto usa",
        bytes: 334_728_224,
        url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/main/cohere-transcribe-2.0-nano-Q4_K_M.gguf",
        sha256: "96685bb54510d43e6cd7c729d02931a232466721cc4de3cec5d5d4f3438bcf81",
    },
    VoiceModel {
        id: "grande",
        name: "Mais preciso",
        about: "1,4 GB, até 1,8 GB de memória enquanto usa",
        bytes: 1_404_711_296,
        url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/main/cohere-transcribe-2.0-Q4_K_M.gguf",
        sha256: "27ce7f9d9a69bf00353e8d69a17a4a79f070fad993a3e836ab76514589da8890",
    },
];

#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    #[error("Não consegui baixar a voz. Confira a internet.")]
    Offline(#[from] reqwest::Error),
    #[error("O arquivo da voz chegou diferente do esperado e foi apagado. Tente de novo.")]
    WrongFile,
    #[error("Não consegui guardar a voz: {0}")]
    Disk(#[from] std::io::Error),
}

impl VoiceModel {
    pub fn find(id: &str) -> Option<&'static Self> {
        MODELS.iter().find(|model| model.id == id)
    }

    pub fn path(&self, folder: &Path) -> PathBuf {
        folder.join(format!("{}-{}.gguf", self.id, &self.sha256[..8]))
    }

    /// It gets its name only after it was checked, so having it is having it whole.
    pub fn is_here(&self, folder: &Path) -> bool {
        self.path(folder).is_file()
    }

    /// Brings it, telling how much of it has come (0 to 1). Dropping the future stops it.
    pub async fn download(&self, folder: &Path, progress: impl Fn(f32)) -> Result<(), DownloadError> {
        self.bring(self.url, folder, progress).await
    }

    async fn bring(&self, url: &str, folder: &Path, progress: impl Fn(f32)) -> Result<(), DownloadError> {
        tokio::fs::create_dir_all(folder).await?;
        let part = self.path(folder).with_extension("part");
        let answer = reqwest::get(url).await?.error_for_status()?;
        let mut file = tokio::fs::File::create(&part).await?;
        let mut seen = Sha256::new();
        let mut come = 0;
        let mut pieces = answer.bytes_stream();
        while let Some(piece) = pieces.next().await {
            let piece = piece?;
            come += piece.len() as u64;
            if come > self.bytes {
                break;
            }
            seen.update(&piece);
            file.write_all(&piece).await?;
            progress(come as f32 / self.bytes as f32);
        }
        file.sync_all().await?;
        drop(file);
        let found: String = seen.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        if come != self.bytes || found != self.sha256 {
            tokio::fs::remove_file(&part).await?;
            return Err(DownloadError::WrongFile);
        }
        tokio::fs::rename(&part, self.path(folder)).await?;
        Ok(())
    }

    pub fn remove(&self, folder: &Path) -> std::io::Result<()> {
        std::fs::remove_file(self.path(folder))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;

    use super::*;

    async fn serve(body: &'static [u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let url = format!("http://{}/x.gguf", listener.local_addr().expect("its address"));
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("a visit");
            let _ = socket.read(&mut [0; 4096]).await.expect("a request");
            let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
            socket.write_all(head.as_bytes()).await.expect("head");
            socket.write_all(body).await.expect("body");
        });
        url
    }

    const SMALL: VoiceModel = VoiceModel {
        id: "x",
        name: "",
        about: "",
        bytes: 3,
        url: "",
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };

    #[tokio::test]
    async fn the_right_file_is_kept() {
        let folder = tempfile::tempdir().expect("a folder");
        let told = Mutex::new(Vec::new());
        let url = serve(b"abc").await;
        SMALL.bring(&url, folder.path(), |part| told.lock().expect("told").push(part)).await.expect("it came");
        assert!(SMALL.is_here(folder.path()));
        assert_eq!(told.lock().expect("told").last(), Some(&1.0));
        SMALL.remove(folder.path()).expect("removed");
        assert!(!SMALL.is_here(folder.path()));
    }

    #[tokio::test]
    async fn a_wrong_file_is_not() {
        for body in [b"abd".as_slice(), b"ab", b"abcd"] {
            let folder = tempfile::tempdir().expect("a folder");
            let url = serve(body).await;
            assert!(matches!(SMALL.bring(&url, folder.path(), |_| ()).await, Err(DownloadError::WrongFile)));
            assert_eq!(std::fs::read_dir(folder.path()).expect("the folder").count(), 0, "nothing stays behind");
        }
    }

    #[test]
    fn every_model_can_be_checked() {
        for model in MODELS {
            assert!(model.sha256.len() == 64 && model.bytes > 100_000_000, "{}", model.id);
            assert!(model.url.starts_with("https://"));
        }
    }
}
