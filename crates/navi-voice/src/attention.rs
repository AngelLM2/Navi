//! Half an ear on the room, to notice the name. What was not said to Navi is thrown away as it is heard:
//! at most the last moments are ever held, and only in the memory.

use crate::name::{Name, ROOM};
use crate::sound;

/// It decides fifty times a second whether there is a voice.
const BLOCKS: usize = 50;
/// A voice is this much louder than the room, in decibels, and never weaker than the least.
const ABOVE: f32 = 10.0;
const LEAST: f32 = -55.0;
/// What is kept of before it noticed somebody speaking: the room by itself, and how the first word began.
const BEFORE: usize = ROOM / 2 + 3;
/// So many blocks make a voice, and not a click.
const VOICE: usize = 3;
/// And so many, a word.
const WORD: usize = BLOCKS * 3 / 20;
/// Between two sentences.
const PAUSE: usize = BLOCKS * 7 / 20;
/// They have finished asking.
const FINISHED: usize = BLOCKS * 11 / 10;
/// Called, and then nobody asked anything.
const PATIENCE: usize = BLOCKS * 6;
const LONGEST: usize = BLOCKS * 60;
/// Said for it to learn, it is no longer than this.
const LONGEST_TAKE: usize = BLOCKS * 3;

/// Everything comes at [`sound::RATE`].
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// The name, said for it to learn.
    Take(Vec<f32>),
    /// It sounded like the name. This is what was said so far: they may be going on.
    Called(Said),
    /// All that was said since the call, now that they are quiet.
    Said(Said),
}

/// What was said in a call, the name too.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    pub samples: Vec<f32>,
    /// Where the name ends in it.
    pub name: usize,
    /// It is just as they say it.
    pub surely: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mind {
    /// Nobody speaks.
    Waits,
    /// Somebody began to: is it the name?
    Wonders,
    /// It was not. Until there is a pause.
    Ignores,
    /// It was: what do they want?
    Takes,
}

pub struct Attention {
    name: Name,
    pub learning: bool,
    rate: u32,
    mind: Mind,
    /// What did not fill a block yet.
    rest: Vec<f32>,
    samples: Vec<f32>,
    /// How many blocks with a voice, and how many without since then.
    loud: usize,
    quiet: usize,
    /// How loud the room is by itself.
    room: f32,
    /// Which blocks of what is being said had a voice.
    voices: Vec<bool>,
    called: Said,
}

impl Attention {
    pub fn new(name: Name, rate: u32) -> Self {
        Self {
            name,
            learning: false,
            rate,
            mind: Mind::Waits,
            rest: Vec::new(),
            samples: Vec::new(),
            loud: 0,
            quiet: 0,
            room: -50.0,
            voices: Vec::new(),
            called: Said::default(),
        }
    }

    /// What is being said now goes on.
    pub fn know(&mut self, name: Name) {
        self.name = name;
    }

    /// What was being said is not for Navi, or was enough.
    pub fn forget(&mut self) {
        self.go(Mind::Waits);
        self.clear();
    }

    /// It was not the name, on a closer look.
    pub fn never_mind(&mut self) {
        if self.mind == Mind::Takes {
            self.go(Mind::Ignores);
            self.clear();
        }
    }

    /// The person showed that they finished.
    pub fn enough(&mut self) -> Option<Heard> {
        (self.mind == Mind::Takes).then(|| self.said())
    }

    fn clear(&mut self) {
        self.samples.clear();
        self.voices.clear();
    }

    fn go(&mut self, mind: Mind) {
        (self.mind, self.loud, self.quiet) = (mind, 0, 0);
    }

    fn said(&mut self) -> Heard {
        let samples = sound::to_model_rate(&self.samples, self.rate);
        self.forget();
        Heard::Said(Said { samples, ..std::mem::take(&mut self.called) })
    }

    /// The next sounds of the microphone, as they come.
    pub fn hear(&mut self, sounds: &[f32]) -> Vec<Heard> {
        let size = self.rate as usize / BLOCKS;
        let mut all = std::mem::take(&mut self.rest);
        all.extend_from_slice(sounds);
        let mut blocks = all.chunks_exact(size);
        let heard = blocks.by_ref().filter_map(|block| self.block(block)).collect();
        self.rest = blocks.remainder().to_vec();
        heard
    }

    fn block(&mut self, block: &[f32]) -> Option<Heard> {
        let voice = self.has_voice(block);
        if voice {
            self.loud += 1;
            self.quiet = 0;
        } else {
            self.quiet += 1;
        }
        self.samples.extend_from_slice(block);
        self.voices.push(voice);
        if matches!(self.mind, Mind::Waits | Mind::Ignores) {
            let most = BEFORE + VOICE;
            self.samples.drain(..self.samples.len().saturating_sub(most * block.len()));
            self.voices.drain(..self.voices.len().saturating_sub(most));
        }
        let length = self.samples.len() / block.len();
        match self.mind {
            Mind::Waits => {
                if self.loud >= VOICE {
                    self.go(Mind::Wonders);
                } else if self.quiet >= VOICE {
                    self.loud = 0;
                }
                None
            }
            Mind::Wonders if self.learning => {
                if self.quiet < PAUSE && length < LONGEST_TAKE {
                    return None;
                }
                // Without the silence at its end.
                self.samples.truncate(self.samples.len() - self.quiet.saturating_sub(VOICE) * block.len());
                let take = sound::to_model_rate(&self.samples, self.rate);
                self.go(Mind::Ignores);
                self.clear();
                Some(Heard::Take(take))
            }
            Mind::Wonders => {
                let reach = self.name.reach() * BLOCKS / sound::RATE as usize;
                if self.quiet < PAUSE && length < reach {
                    return None;
                }
                let samples = sound::to_model_rate(&self.samples, self.rate);
                let found = self.name.find(&samples);
                if self.name.is_known() && found.away <= self.name.limit() {
                    let quiet = self.quiet;
                    self.go(Mind::Takes);
                    // They may have asked already, in the same breath.
                    let after = (found.end * BLOCKS).div_ceil(sound::RATE as usize);
                    self.loud = self.voices.iter().skip(after).filter(|voice| **voice).count();
                    self.quiet = quiet;
                    self.called = Said { samples, name: found.end, surely: found.away <= self.name.sure() };
                    return Some(Heard::Called(self.called.clone()));
                }
                self.go(Mind::Ignores);
                self.clear();
                None
            }
            Mind::Ignores => {
                if self.quiet >= PAUSE {
                    self.go(Mind::Waits);
                }
                None
            }
            Mind::Takes => {
                let asked = self.loud >= WORD;
                let over = self.quiet >= if asked { FINISHED } else { PATIENCE };
                (over || length >= LONGEST).then(|| self.said())
            }
        }
    }

    fn has_voice(&mut self, block: &[f32]) -> bool {
        let power = block.iter().map(|sample| sample * sample).sum::<f32>() / block.len().max(1) as f32;
        let decibels = 10.0 * power.max(1e-10).log10();
        // It gets used to a fan in some seconds, and to the silence at once.
        self.room += (decibels - self.room) * if decibels < self.room { 0.2 } else { 0.003 };
        decibels > (self.room + ABOVE).max(LEAST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::name::tests::{EI_NAVI, OTHER, known, say};
    use crate::sound::RATE;

    fn hear(attention: &mut Attention, sounds: &[f32]) -> Vec<Heard> {
        sounds.chunks(733).flat_map(|some| attention.hear(some)).collect()
    }

    fn quiet(seconds: usize) -> Vec<f32> {
        (0..seconds * RATE as usize).map(|at| ((at * 7919) % 201) as f32 / 100_000.0 - 0.001).collect()
    }

    #[test]
    fn it_listens_from_the_call_to_the_silence() {
        let mut attention = Attention::new(known(), RATE);
        assert_eq!(hear(&mut attention, &quiet(3)), []);
        assert_eq!(hear(&mut attention, &say(&OTHER, 120.0, 0.8)), [], "nobody called");
        let called = hear(&mut attention, &say(&EI_NAVI, 120.0, 0.8));
        assert!(matches!(called[..], [Heard::Called(_)]), "{}", called.len());
        assert_eq!(hear(&mut attention, &quiet(2)), [], "it waits for them to ask");
        assert_eq!(hear(&mut attention, &say(&OTHER, 120.0, 0.8)), []);
        let said = hear(&mut attention, &quiet(2));
        let [Heard::Said(said)] = &said[..] else { panic!("{}", said.len()) };
        let seconds = said.samples.len() / RATE as usize;
        assert!((4..8).contains(&seconds) && said.surely, "{seconds}");
        assert!(crate::sound::has_sound(&said.samples[said.name..]));
        assert_eq!(hear(&mut attention, &quiet(8)), [], "it is over");
    }

    #[test]
    fn all_in_one_breath_does_not_wait() {
        let mut attention = Attention::new(known(), RATE);
        hear(&mut attention, &quiet(1));
        let sentence: Vec<_> = EI_NAVI.into_iter().chain(OTHER).chain(OTHER).collect();
        let heard = hear(&mut attention, &say(&sentence, 120.0, 0.8));
        assert!(matches!(heard[..], [Heard::Called(_)]), "{}", heard.len());
        assert!(matches!(hear(&mut attention, &quiet(1))[..], [Heard::Said(_)]));

        // One word is enough, right after it.
        let short: Vec<_> = EI_NAVI.into_iter().chain([OTHER[2], OTHER[3], OTHER[4]]).collect();
        assert_eq!(hear(&mut attention, &say(&short, 120.0, 0.8)).len(), 1);
        assert!(matches!(hear(&mut attention, &quiet(1))[..], [Heard::Said(_)]));
    }

    #[test]
    fn a_mistake_and_a_call_without_a_question_end_by_themselves() {
        let mut attention = Attention::new(known(), RATE);
        hear(&mut attention, &quiet(1));
        assert_eq!(hear(&mut attention, &say(&EI_NAVI, 120.0, 0.8)).len(), 1);
        attention.never_mind();
        assert_eq!(hear(&mut attention, &quiet(8)), []);
        assert_eq!(hear(&mut attention, &say(&EI_NAVI, 120.0, 0.8)).len(), 1, "it still knows its name");
        assert!(matches!(hear(&mut attention, &quiet(7))[..], [Heard::Said(_)]));
        assert_eq!(hear(&mut attention, &say(&EI_NAVI, 120.0, 0.8)).len(), 1);
        assert!(matches!(attention.enough(), Some(Heard::Said(_))) && attention.enough().is_none());
    }

    #[test]
    fn it_gives_what_was_said_for_it_to_learn_whatever_the_microphone() {
        let mut attention = Attention::new(Name::default(), 3 * RATE);
        attention.learning = true;
        let three = |sounds: Vec<f32>| -> Vec<f32> { sounds.into_iter().flat_map(|sample| [sample; 3]).collect() };
        hear(&mut attention, &three(quiet(1)));
        let mut name = Name::default();
        for _ in 0..2 {
            let heard = hear(&mut attention, &three(say(&EI_NAVI, 120.0, 0.8)));
            let [Heard::Take(take)] = &heard[..] else { panic!("{}", heard.len()) };
            assert_eq!(name.learn(take), Ok(()));
        }
    }
}
