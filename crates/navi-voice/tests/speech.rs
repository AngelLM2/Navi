//! With a real model and real speech. Neither is in the repository, so it runs only when asked:
//! `NAVI_VOICE_MODEL=... NAVI_VOICE_SOUNDS=folder cargo test -p navi-voice --release -- --ignored --nocapture`.
//! `NAVI_VOICE_LANGUAGE` is "pt" when it is not set.
//! The folder has 16 kHz, 16-bit, one-channel .wav files, and beside each a .txt with what it says.

use std::path::Path;
use std::time::Instant;

use navi_voice::Transcriber;

fn words(text: &str) -> Vec<String> {
    let clean: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    clean.split_whitespace().map(str::to_owned).collect()
}

/// How many words are wrong, missing or too many.
fn mistakes(said: &[String], heard: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=heard.len()).collect();
    for (i, word) in said.iter().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, other) in heard.iter().enumerate() {
            let best = (corner + usize::from(word != other)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], best);
        }
    }
    row[heard.len()]
}

#[tokio::test]
#[ignore = "needs a model and sounds"]
async fn understands_speech() {
    let model = std::env::var("NAVI_VOICE_MODEL").expect("NAVI_VOICE_MODEL");
    let folder = std::env::var("NAVI_VOICE_SOUNDS").expect("NAVI_VOICE_SOUNDS");
    let transcriber = Transcriber::default();
    let language = std::env::var("NAVI_VOICE_LANGUAGE").unwrap_or_else(|_| "pt".to_owned());
    let (mut wrong, mut all) = (0, 0);
    let mut sounds: Vec<_> =
        std::fs::read_dir(folder).expect("the folder").map(|entry| entry.expect("a file").path()).collect();
    sounds.retain(|path| path.extension().is_some_and(|kind| kind == "wav"));
    sounds.sort();
    for sound in sounds {
        let bytes = std::fs::read(&sound).expect("a sound");
        let start = bytes.windows(4).position(|four| four == b"data").expect("its data") + 8;
        let samples: Vec<f32> =
            bytes[start..].as_chunks::<2>().0.iter().map(|two| f32::from(i16::from_le_bytes(*two)) / 32768.0).collect();
        let seconds = samples.len() as f32 / 16_000.0;
        let clock = Instant::now();
        let heard = transcriber.transcribe(Path::new(&model), samples, Some(&language)).await.expect("words");
        let said = std::fs::read_to_string(sound.with_extension("txt")).expect("what it says");
        let (said, count) = (words(&said), mistakes(&words(&said), &words(&heard)));
        println!("{seconds:.1}s em {:.2?}, {count} erros: {heard}", clock.elapsed());
        wrong += count;
        all += said.len();
    }
    let rate = 100.0 * wrong as f32 / all as f32;
    println!("{wrong} de {all} palavras erradas ({rate:.1}%)");
    assert!(all > 0 && rate < 20.0);
}
