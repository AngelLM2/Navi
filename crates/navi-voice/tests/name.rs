//! Whether the name is told from other words, with sounds that are not in the repository:
//! `NAVI_NAME_SOUNDS=folder cargo test -p navi-voice --release --test name -- --ignored --nocapture`, and
//! with `NAVI_VOICE_MODEL=file` all the way to what was asked.
//! The folder has 16 kHz, 16-bit, one-channel .wav files: `<voice>-grava-<n>` (the name by itself),
//! `<voice>-sim-<n>` (they begin with it; the first two are the lines of the lesson), `<voice>-nao-<n>` (they
//! do not) and `<voice>-conversa-<n>` (minutes of ordinary talk). Each begins and ends with some of the room.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use navi_voice::{Attention, Call, Heard, Lesson, Name, Said, Transcriber};

fn samples(path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(path).expect("a sound");
    let start = bytes.windows(4).position(|four| four == b"data").expect("its data") + 8;
    let sound = bytes[start..].as_chunks::<2>().0.iter().map(|two| f32::from(i16::from_le_bytes(*two)) / 32768.0);
    sound.collect()
}

/// Of one voice: the sounds of each kind, by their names.
type Kinds = BTreeMap<String, Vec<(String, Vec<f32>)>>;

fn hear(attention: &mut Attention, sound: &[f32]) -> Vec<Heard> {
    sound.chunks(700).flat_map(|some| attention.hear(some)).collect()
}

#[test]
#[ignore = "needs sounds"]
fn it_is_told_from_other_words() {
    let folder = std::env::var("NAVI_NAME_SOUNDS").expect("NAVI_NAME_SOUNDS");
    let mut sounds: BTreeMap<String, Kinds> = BTreeMap::new();
    for entry in std::fs::read_dir(folder).expect("the folder") {
        let path = entry.expect("a file").path();
        let name = path.file_stem().expect("a name").to_string_lossy().into_owned();
        let mut parts = name.split('-');
        let (voice, kind) = (parts.next().expect("a voice"), parts.next().expect("a kind"));
        let of_voice = sounds.entry(voice.to_owned()).or_default();
        of_voice.entry(kind.to_owned()).or_default().push((name.clone(), samples(&path)));
    }
    let model = std::env::var("NAVI_VOICE_MODEL").ok().map(PathBuf::from);
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let transcriber = Transcriber::default();
    let write = |samples: &[f32]| -> String {
        let Some(model) = &model else { return String::new() };
        runtime.block_on(transcriber.transcribe(model, samples.to_vec(), Some("pt"))).expect("words")
    };
    let known = |which: &str| ["sim-00", "sim-01"].iter().any(|known| which.ends_with(known));
    let (mut missed, mut calls, mut fooled, mut others) = (0, 0, 0, 0);
    for (voice, kinds) in &mut sounds {
        kinds.values_mut().for_each(|some| some.sort_by(|a, b| a.0.cmp(&b.0)));
        let mut lesson = Lesson::default();
        for (which, sound) in kinds["grava"][..2].iter().chain(&kinds["sim"][..2]) {
            let mut attention = Attention::new(Name::default(), 16_000);
            attention.learning = true;
            let take = hear(&mut attention, sound).into_iter().find_map(|heard| match heard {
                Heard::Take(take) => Some(take),
                _ => None,
            });
            let take = take.expect("a take");
            let said = write(&take);
            while let Err(why) = lesson.take(&take, &said) {
                println!("  {which}: “{said}”: {why}");
            }
        }
        let call = lesson.learned().expect("a call").clone();
        println!("voz {voice}, limite {:.1}", call.name.limit());
        let ask = |call: &Call, said: &Said| -> Option<String> {
            let Some(model) = &model else { return Some(String::new()) };
            runtime.block_on(transcriber.asked(model, call, said, Some("pt"))).expect("words")
        };
        // How many times it stopped to look, what was asked, and how long after the end of the sound.
        let told = |call: &Call, sound: &[f32]| -> (usize, Vec<String>) {
            let mut attention = Attention::new(call.name.clone(), 16_000);
            let (mut woke, mut asked) = (0, Vec::new());
            let end = vec![0.0; 16_000 * 7];
            for (at, some) in sound.chunks(700).chain(end.chunks(700)).enumerate() {
                for heard in attention.hear(some) {
                    match heard {
                        Heard::Called(said) => {
                            woke += 1;
                            if ask(call, &said).is_none() {
                                attention.never_mind();
                            }
                        }
                        Heard::Said(said) => {
                            let after = (at * 700) as f32 / 16_000.0 - sound.len() as f32 / 16_000.0 + 1.0;
                            asked.extend(ask(call, &said).map(|asked| format!("{asked} ({after:.1} s depois)")));
                        }
                        Heard::Take(_) => {}
                    }
                }
            }
            (woke, asked)
        };
        for (which, sound) in kinds["sim"].iter().filter(|(which, _)| !known(which)) {
            let (woke, asked) = told(&call, sound);
            println!("  {which}: {woke} {asked:?}");
            calls += 1;
            missed += usize::from(asked.is_empty());
        }
        let wrong: Vec<_> = kinds["nao"]
            .iter()
            .map(|(which, sound)| (which, told(&call, sound)))
            .filter(|(_, (woke, _))| *woke > 0)
            .collect();
        println!("  parou à toa: {wrong:?}");
        // “Ei, Davi”, the first of them, is the same sound for a voice that the model does not make out.
        let answered =
            |(which, (_, asked)): &&(&String, (usize, Vec<String>))| !asked.is_empty() && !which.ends_with("nao-00");
        fooled += wrong.iter().filter(answered).count();
        others += kinds["nao"].len();
        for (which, sound) in kinds.get("conversa").into_iter().flatten() {
            let clock = Instant::now();
            let (woke, asked) = told(&call, sound);
            let seconds = sound.len() as f32 / 16_000.0;
            println!(
                "  {which}: parou {woke} vezes em {seconds:.0} s de conversa e atendeu {asked:?}, {:.2?}",
                clock.elapsed()
            );
            assert!(asked.is_empty(), "nobody called");
        }
    }
    println!("não ouviu {missed} de {calls}; atendeu por engano {fooled} de {others}, que são quase iguais ao nome");
    assert!(missed * 10 <= calls && fooled * 20 <= others);
}
