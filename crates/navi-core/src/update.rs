//! A newer Navi: is there one, and bringing it here whole. Nothing of the person or of the computer is sent: the
//! question is the same for everybody. To put it in the place of this one is for the app.

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

/// The program in a release.
const PROGRAM: &str = "navi.exe";
/// More than this is not Navi.
const LARGEST: u64 = 250_000_000;
const PATIENCE: Duration = Duration::from_secs(30);
const LONGEST: Duration = Duration::from_secs(1800);

/// Where the new ones come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    latest: String,
    /// What is brought begins with this, and with nothing else.
    files: String,
}

impl Source {
    pub fn github() -> Self {
        Self {
            latest: "https://api.github.com/repos/AngelLM2/Navi/releases/latest".to_owned(),
            files: "https://github.com/AngelLM2/Navi/releases/download/".to_owned(),
        }
    }

    /// For the tests: only a server on this very computer.
    pub fn local(address: &str) -> Option<Self> {
        let port = address.strip_prefix("http://127.0.0.1:")?.strip_suffix('/')?;
        let is_a_port = !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
        is_a_port.then(|| Self { latest: format!("{address}latest"), files: address.to_owned() })
    }

    /// It goes only where files of GitHub are, and never in the open.
    fn web(&self) -> Result<reqwest::Client, String> {
        let is_local = self.files.starts_with("http://127.0.0.1:");
        let follows = reqwest::redirect::Policy::custom(move |attempt| {
            let url = attempt.url();
            let host = url.host_str().unwrap_or_default();
            let is_githubs = host == "github.com" || host.ends_with(".githubusercontent.com");
            let is_right = !is_local && url.scheme() == "https" && url.port().is_none() && is_githubs;
            if is_right && attempt.previous().len() < 6 { attempt.follow() } else { attempt.error("to another place") }
        });
        let web = reqwest::Client::builder().user_agent("Navi").redirect(follows).connect_timeout(PATIENCE);
        web.build().map_err(|error| error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    url: String,
    size: u64,
    sha256: String,
}

/// What GitHub says of the latest one. Nothing if it is not newer than this one, or is not all there.
fn offer(latest: &Value, source: &Source, current: &str) -> Option<Offer> {
    let version = latest["tag_name"].as_str()?.trim_start_matches('v');
    if Version::parse(version).ok()? <= Version::parse(current).ok()? {
        return None;
    }
    let file = latest["assets"].as_array()?.iter().find(|file| file["name"] == PROGRAM)?;
    let url = file["browser_download_url"].as_str().filter(|url| url.starts_with(&source.files))?;
    let size = file["size"].as_u64().filter(|size| (1..=LARGEST).contains(size))?;
    let sha256 = file["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase();
    let is_one = sha256.len() == 64 && sha256.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_one.then(|| Offer { version: version.to_owned(), url: url.to_owned(), size, sha256 })
}

/// The latest one, if it is newer than `current`.
pub async fn look(source: &Source, current: &str) -> Result<Option<Offer>, String> {
    let asked = source.web()?.get(&source.latest).header("accept", "application/vnd.github+json").timeout(PATIENCE);
    let answer = asked.send().await.and_then(reqwest::Response::error_for_status).map_err(|error| error.to_string())?;
    let body = answer.text().await.map_err(|error| error.to_string())?;
    let latest: Value = serde_json::from_str(&body).map_err(|error| error.to_string())?;
    Ok(offer(&latest, source, current))
}

impl Offer {
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    pub fn path(&self, folder: &Path) -> PathBuf {
        folder.join(format!("navi-{}.exe", self.version))
    }

    /// Brings it, and gives it its name only after it was checked.
    pub async fn bring(&self, source: &Source, folder: &Path) -> Result<PathBuf, String> {
        let path = self.path(folder);
        if is_it(&path, &self.sha256) {
            return Ok(path);
        }
        let trouble = |error: std::io::Error| error.to_string();
        tokio::fs::create_dir_all(folder).await.map_err(trouble)?;
        let part = path.with_extension("part");
        let bringing = async {
            let answer = source.web()?.get(&self.url).send().await.and_then(reqwest::Response::error_for_status);
            let mut pieces = answer.map_err(|error| error.to_string())?.bytes_stream();
            let mut file = tokio::fs::File::create(&part).await.map_err(trouble)?;
            let (mut seen, mut come) = (Sha256::new(), 0);
            while let Some(piece) = pieces.next().await {
                let piece = piece.map_err(|error| error.to_string())?;
                come += piece.len() as u64;
                if come > self.size {
                    return Err("it is larger than it should be".to_owned());
                }
                seen.update(&piece);
                file.write_all(&piece).await.map_err(trouble)?;
            }
            file.sync_all().await.map_err(trouble)?;
            let found = written(&seen.finalize());
            if come == self.size && found == self.sha256 {
                Ok(())
            } else {
                Err("it came different from what was said".to_owned())
            }
        };
        let brought =
            tokio::time::timeout(LONGEST, bringing).await.unwrap_or_else(|_| Err("it took too long".to_owned()));
        if let Err(why) = brought {
            // What is left of it is written over the next time.
            let _ = tokio::fs::remove_file(&part).await;
            return Err(why);
        }
        tokio::fs::rename(&part, &path).await.map_err(trouble)?;
        Ok(path)
    }
}

fn written(hash: &[u8]) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Is this file the very one that has this hash?
pub fn is_it(path: &Path, sha256: &str) -> bool {
    let mut seen = Sha256::new();
    let read = std::fs::File::open(path).and_then(|mut file| std::io::copy(&mut file, &mut seen));
    read.is_ok() && written(&seen.finalize()) == sha256
}

// ---- what is remembered from one time to the next ----

/// Between two looks; and after one that failed, longer each time.
const EVERY: u64 = 4 * 3600;
const FIRST: u64 = 3 * 60;
const AFTER_A_FAILURE: u64 = 3600;
const LONGEST_REST: u64 = 24 * 3600;
/// One that did not take its place is tried again only after this, and not a third time by itself.
const TRIES_AGAIN: u64 = 6 * 3600;
const MOST_TRIES: u32 = 2;
/// The person is told of it, and again another day.
const TELLS_AGAIN: u64 = 20 * 3600;

/// All the times are in seconds since 1970. A file that does not read is an empty one: the worst that it costs is
/// bringing it once more.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// It is here, was checked, and waits.
    pub version: String,
    pub sha256: String,
    /// It was being put in the place of this one, and nobody knows yet how that went.
    pub trying: String,
    pub failed: String,
    pub failures: u32,
    pub failed_at: u64,
    pub looked_at: u64,
    pub told_at: u64,
}

impl Kept {
    /// Navi opened, as `current`. True if it is the new one, that came by itself.
    pub fn settle(&mut self, current: &str, now: u64) -> bool {
        let trying = std::mem::take(&mut self.trying);
        let arrived = !trying.is_empty() && trying == current;
        if !trying.is_empty() && !arrived {
            self.fail(&trying, now);
        }
        let newer = Version::parse(&self.version).ok().zip(Version::parse(current).ok());
        if newer.is_none_or(|(waits, current)| waits <= current) {
            (self.version, self.sha256) = Default::default();
        }
        arrived
    }

    pub fn fail(&mut self, version: &str, now: u64) {
        self.failures = if self.failed == version { self.failures + 1 } else { 1 };
        (self.failed, self.failed_at) = (version.to_owned(), now);
    }

    pub fn is_waiting(&self) -> bool {
        !self.version.is_empty()
    }

    /// May it take the place of this one without anybody asking?
    pub fn may_go_by_itself(&self, now: u64) -> bool {
        let has_failed = self.failed == self.version && self.failures > 0;
        self.is_waiting()
            && (!has_failed || self.failures < MOST_TRIES && now.saturating_sub(self.failed_at) >= TRIES_AGAIN)
    }

    pub fn is_to_be_told(&self, now: u64) -> bool {
        self.is_waiting() && now.saturating_sub(self.told_at) >= TELLS_AGAIN
    }

    /// Until the next look. `chance` (0 to 1) keeps every computer from asking at once.
    pub fn next_look(&self, now: u64, failures: u32, chance: f64) -> Duration {
        let rest = match failures {
            0 => (self.looked_at + EVERY).saturating_sub(now).min(EVERY),
            failures => (AFTER_A_FAILURE << (failures - 1).min(6)).min(LONGEST_REST),
        };
        Duration::from_secs(rest.max(FIRST)).mul_f64(1.0 + 0.2 * chance.clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::io::AsyncReadExt;

    use super::*;

    const HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn latest(version: &str, url: &str) -> Value {
        json!({"tag_name": version, "assets": [
            {"name": "outro.txt", "browser_download_url": url, "size": 1, "digest": format!("sha256:{HASH}")},
            {"name": "navi.exe", "browser_download_url": url, "size": 3, "digest": format!("sha256:{HASH}")},
        ]})
    }

    #[test]
    fn only_a_newer_one_from_the_right_place_is_offered() {
        let (source, url) = (Source::github(), "https://github.com/AngelLM2/Navi/releases/download/v3/navi.exe");
        let is = |latest: &Value, current: &str| offer(latest, &source, current).is_some();
        assert!(is(&latest("v3.0.0-alpha.10", url), "3.0.0-alpha.9"), "ten comes after nine");
        assert!(is(&latest("v3.0.0", url), "3.0.0-alpha.9") && is(&latest("v3.0.1", url), "3.0.0"));
        for (version, current) in [("v3.0.0-alpha.9", "3.0.0-alpha.9"), ("v2.9.0", "3.0.0-alpha.1"), ("nova", "3.0.0")]
        {
            assert!(!is(&latest(version, url), current), "{version}");
        }
        assert!(!is(&latest("v4.0.0", "https://github.com/outro/Navi/releases/download/v4/navi.exe"), "3.0.0"));
        assert!(!is(&latest("v4.0.0", "http://github.com/AngelLM2/Navi/releases/download/v4/navi.exe"), "3.0.0"));
        let mut without = latest("v4.0.0", url);
        without["assets"][1]["digest"] = Value::Null;
        assert!(!is(&without, "3.0.0"), "what cannot be checked is not brought");
        assert!(Source::local("http://127.0.0.1:8080/").is_some());
        for wrong in ["http://exemplo.com:80/", "http://127.0.0.1:/", "http://127.0.0.1:80/a/", "https://127.0.0.1:80/"]
        {
            assert_eq!(Source::local(wrong), None, "{wrong}");
        }
    }

    #[tokio::test]
    async fn what_comes_is_checked_before_it_has_a_name() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let address = format!("http://{}/", listener.local_addr().expect("its address"));
        tokio::spawn(async move {
            for body in ["abd", "abc"] {
                let (mut socket, _) = listener.accept().await.expect("asked");
                let mut asked = [0; 1024];
                let _ = socket.read(&mut asked).await;
                let answer = format!("HTTP/1.1 200 OK\r\ncontent-length: 3\r\nconnection: close\r\n\r\n{body}");
                socket.write_all(answer.as_bytes()).await.expect("answered");
            }
        });
        let source = Source::local(&address).expect("this computer");
        let folder = tempfile::tempdir().expect("a folder");
        let found = offer(&latest("v9.0.0", &format!("{address}navi.exe")), &source, "3.0.0").expect("an offer");
        assert!(found.bring(&source, folder.path()).await.is_err(), "another file");
        assert_eq!(std::fs::read_dir(folder.path()).expect("read").count(), 0, "and nothing of it stays");
        let path = found.bring(&source, folder.path()).await.expect("the right one");
        assert!(is_it(&path, HASH) && path.ends_with("navi-9.0.0.exe"));
        // Nobody answers any more: it is here already.
        assert!(found.bring(&source, folder.path()).await.is_ok());
    }

    #[test]
    fn one_that_does_not_take_its_place_is_not_tried_forever() {
        let waits = || Kept { version: "3.1.0".into(), sha256: HASH.into(), ..Kept::default() };
        let mut kept = Kept { trying: "3.1.0".into(), ..waits() };
        assert!(kept.clone().settle("3.1.0", 100), "it is the new one");
        assert!(!kept.settle("3.0.0", 1000) && kept.is_waiting(), "it is still the old one");
        assert!(!kept.may_go_by_itself(1000 + TRIES_AGAIN - 1) && kept.may_go_by_itself(1000 + TRIES_AGAIN));
        kept.trying = "3.1.0".into();
        kept.settle("3.0.0", 1_000_000);
        assert!(!kept.may_go_by_itself(9_000_000), "from now on only the person");
        let mut done = waits();
        assert!(!done.settle("3.1.0", 5) && !done.is_waiting(), "somebody put it there by hand");
        assert!(waits().may_go_by_itself(0) && !Kept::default().may_go_by_itself(0));
    }

    #[test]
    fn it_looks_a_few_times_a_day() {
        let kept = Kept { looked_at: 1_000_000, ..Kept::default() };
        let hours = |kept: &Kept, now: u64, failures: u32| kept.next_look(now, failures, 0.0).as_secs() / 3600;
        assert_eq!(kept.next_look(1_000_000 + EVERY, 0, 0.0).as_secs(), FIRST, "never at once");
        assert_eq!(
            (hours(&kept, 1_000_000, 0), hours(&kept, 0, 1), hours(&kept, 0, 3), hours(&kept, 0, 40)),
            (4, 1, 4, 24)
        );
        assert!(
            kept.next_look(0, 0, 1.0).as_secs() <= EVERY + EVERY / 5,
            "a clock that went back is no reason to wait for years"
        );
    }
}
