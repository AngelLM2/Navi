//! The sound of its name as this person says it: “Navi”, or what they chose to call it. It is compared by its shape, with next to no work, so
//! that the heavy model rests until somebody calls. It never keeps the voice itself: only the shapes.

use std::f32::consts::{PI, TAU};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::sound::RATE;

/// Each moment is 25 ms long, and begins 10 ms after the one before.
const LONG: usize = RATE as usize / 40;
const STEP: usize = RATE as usize / 100;
/// The points of the transform: the first power of two where a moment fits.
const POINTS: usize = 512;
const BANDS: usize = 26;
/// The lowest and the highest pitch that matter to a voice.
const PITCHES: (f32, f32) = (120.0, 7000.0);
const SIDES: usize = 12;

/// The shape of the sound in one moment.
type Moment = [f32; SIDES];

/// Nobody says it faster or slower than this, in moments.
const SHORTEST: usize = 25;
const LONGEST: usize = 150;
/// How many moments may come before it: a breath, or an “ei”, which nobody has to record. Measured with ten voices:
/// with room for only a breath, one call in seven was not heard.
const BREATH: usize = 60;
/// Said slower, it is up to so many times as long.
const LONGER: f32 = 1.6;
/// So much weaker than its loudest moment, in decibels, it is not the voice any more.
const FAINT: f32 = 30.0;
/// What comes before the voice is the room by itself: this many moments of it.
pub const ROOM: usize = 16;
/// Two times of the same name are nearer than this; inside a sentence it is said in another way.
const UNLIKE: f32 = 12.0;
const UNLIKE_INSIDE: f32 = 35.0;
/// The least and the most that it may differ, for who says it always the same and for who never does. It
/// is a lot: what passes by mistake (once in a minute or two of talk) is told apart by the voice model.
const FREEDOM: (f32, f32) = (11.0, 15.0);
/// In 13 minutes of talk nothing came as near as this by mistake; 98 of 100 calls did.
const SURE: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotAName {
    #[error("Foi curto demais.")]
    Short,
    #[error("Foi comprido demais.")]
    Long,
    #[error("Saiu bem diferente das outras vezes.")]
    Unlike,
}

/// The name, as it was said a few times: by itself, and at the beginning of a sentence, where people say it
/// in a hurry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Name {
    alone: Vec<Vec<Moment>>,
    inside: Vec<Vec<Moment>>,
    /// How near to it came, at most, other things that they said. Some voices make all words more alike.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    others: Option<f32>,
}

/// Every sound given to it is at [`RATE`], and begins with a little of the room (see [`ROOM`]).
impl Name {
    /// One more time it was said, by itself.
    pub fn learn(&mut self, samples: &[f32]) -> Result<(), NotAName> {
        let (take, _) = voice_in(samples);
        if take.len() < SHORTEST {
            return Err(NotAName::Short);
        }
        if take.len() > LONGEST {
            return Err(NotAName::Long);
        }
        if self.alone.iter().any(|other| nearest(other, &take, LONGER).away > UNLIKE) {
            return Err(NotAName::Unlike);
        }
        self.alone.push(to_keep(&take));
        Ok(())
    }

    /// One more time it was said with something after it. Where it ends is found by the others.
    pub fn learn_inside(&mut self, samples: &[f32]) -> Result<(), NotAName> {
        let (heard, _) = voice_in(samples);
        let places = self.takes().map(|take| nearest(take, &heard, 1.3));
        let place = places.min_by(|a, b| a.away.total_cmp(&b.away)).ok_or(NotAName::Short)?;
        if place.end - place.begin < SHORTEST {
            return Err(NotAName::Short);
        }
        // What comes after it is none of it.
        let after =
            self.takes().map(|take| nearest(take, &heard[place.end..], LONGER).away).fold(f32::INFINITY, f32::min);
        if after.is_finite() {
            self.others = Some(self.others.map_or(after, |before| before.min(after)));
        }
        if place.away > UNLIKE_INSIDE {
            return Err(NotAName::Unlike);
        }
        // What is also like the rest of the sentence is not the name, but some piece of a sound: with it, anything
        // would be a call.
        let (name, rest) = (&heard[place.begin..place.end], &heard[place.end..]);
        if nearest(name, rest, LONGER).away < FREEDOM.1 {
            return Err(NotAName::Unlike);
        }
        // Of many, the last ones: they are how it is said now.
        if self.inside.len() == 6 {
            self.inside.remove(2);
        }
        self.inside.push(to_keep(&heard[place.begin..place.end]));
        Ok(())
    }

    fn takes(&self) -> impl Iterator<Item = &Vec<Moment>> {
        self.alone.iter().chain(&self.inside)
    }

    pub fn is_known(&self) -> bool {
        self.alone.len() >= 2
    }

    /// How much has to be heard for it to be told, in samples at [`RATE`].
    pub fn reach(&self) -> usize {
        let longest = self.takes().map(Vec::len).max().unwrap_or_default();
        (longest * 3 / 2 + BREATH + ROOM) * STEP
    }

    /// Looks for it at the beginning of this. What is said after it does not matter.
    pub fn find(&self, samples: &[f32]) -> Found {
        let (heard, first) = voice_in(samples);
        let places = self.takes().map(|take| nearest(take, &heard, LONGER));
        let Some(place) = places.min_by(|a, b| a.away.total_cmp(&b.away)) else {
            return Found { away: f32::INFINITY, end: 0 };
        };
        Found { away: place.away, end: ((first + place.end) * STEP + LONG).min(samples.len()) }
    }

    /// Someone who says it a little different each time is given more room.
    pub fn limit(&self) -> f32 {
        let mut pairs = Vec::new();
        for (at, one) in self.alone.iter().enumerate() {
            pairs.extend(self.alone[at + 1..].iter().map(|other| nearest(one, other, LONGER).away));
        }
        let usual = pairs.iter().sum::<f32>() / pairs.len().max(1) as f32;
        let others = self.others.map_or(f32::INFINITY, |away| (away * 0.7).max(SURE));
        (usual * 4.5).clamp(FREEDOM.0, FREEDOM.1).min(others)
    }

    /// As near as this, it cannot be anything else but a name that sounds the same.
    pub fn sure(&self) -> f32 {
        (self.limit() / 2.0).min(SURE)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Found {
    /// How far it is from how they say it: see [`Name::limit`] and [`Name::sure`].
    pub away: f32,
    /// Where it ends, in samples.
    pub end: usize,
}

/// It goes to a file: hundredths are enough.
fn to_keep(moments: &[Moment]) -> Vec<Moment> {
    moments.iter().map(|moment| moment.map(|side| (side * 100.0).round() / 100.0)).collect()
}

#[derive(Debug, Clone, Copy)]
struct Place {
    away: f32,
    begin: usize,
    end: usize,
}

/// The beginning of `heard` that is most like `take`, up to so many times as long.
fn nearest(take: &[Moment], heard: &[Moment], longer: f32) -> Place {
    let take = without_the_usual(take);
    let mut best = Place { away: f32::INFINITY, begin: 0, end: 0 };
    for begin in (0..=BREATH.min(heard.len())).step_by(4) {
        let last = begin + (take.len() as f32 * longer) as usize;
        let ends = (begin + take.len() / 2)..=last.min(heard.len());
        for end in ends.step_by(4) {
            let away = along(&take, &without_the_usual(&heard[begin..end]));
            if away < best.away {
                best = Place { away, begin, end };
            }
        }
    }
    best
}

/// The microphone changes every moment alike: that is taken out. What is left is only where each one
/// points to, not how far.
fn without_the_usual(moments: &[Moment]) -> Vec<Moment> {
    let count = moments.len().max(1) as f32;
    let mut usual = [0.0; SIDES];
    for moment in moments {
        for (usual, side) in usual.iter_mut().zip(moment) {
            *usual += side / count;
        }
    }
    let less = |moment: &Moment| {
        let moment: Moment = std::array::from_fn(|side| moment[side] - usual[side]);
        let length = moment.iter().map(|side| side * side).sum::<f32>().sqrt().max(0.03);
        moment.map(|side| side / length)
    };
    moments.iter().map(less).collect()
}

/// Both from the beginning to the end, each moment with the one like it: neither goes more than twice as
/// fast as the other. It is 0 for the same, and 100 for what has nothing to do with it.
fn along(one: &[Moment], other: &[Moment]) -> f32 {
    let (long, wide) = (one.len(), other.len());
    if long < 3 || wide < 3 {
        return f32::INFINITY;
    }
    let far = |a: usize, b: usize| 100.0 - 100.0 * one[a].iter().zip(&other[b]).map(|(a, b)| a * b).sum::<f32>();
    let mut ways = vec![f32::INFINITY; long * wide];
    ways[0] = far(0, 0);
    for a in 1..long {
        // The others cannot be reached, or do not reach the end.
        let first = (a / 2).max((wide - 1).saturating_sub(2 * (long - 1 - a)));
        for b in first..(2 * a + 1).min(wide) {
            let before = |back: usize, left: usize| {
                if back > a || left > b { f32::INFINITY } else { ways[(a - back) * wide + b - left] }
            };
            let least = before(1, 1).min(before(1, 2)).min(before(2, 1));
            if least.is_finite() {
                ways[a * wide + b] = least + far(a, b);
            }
        }
    }
    ways[long * wide - 1] / long as f32
}

/// The shapes of a sound from where the voice begins to where it ends, and at which moment it begins.
fn voice_in(samples: &[f32]) -> (Vec<Moment>, usize) {
    let mut bands = bands(samples);
    let before = bands.len().min(ROOM);
    for band in 0..BANDS {
        let room = bands[..before].iter().map(|moment| moment[band]).sum::<f32>() / before.max(1) as f32;
        bands.iter_mut().for_each(|moment| moment[band] = (moment[band] - 2.0 * room).max(0.0));
    }
    let strength: Vec<f32> = bands.iter().map(|bands| bands.iter().sum::<f32>()).collect();
    let faint = strength.iter().fold(0.0f32, |most, strength| most.max(*strength)) / 10f32.powf(FAINT / 10.0);
    let first = strength.iter().position(|strength| *strength > faint);
    let last = strength.iter().rposition(|strength| *strength > faint);
    let (Some(first), Some(last)) = (first, last) else { return (Vec::new(), 0) };
    // What is a hundred times weaker than the voice says nothing of it.
    let loudest = bands.iter().flatten().fold(0.0f32, |most, band| most.max(*band));
    let floor = (loudest * 1e-2).max(1e-9);
    let sides = |bands: &[f32; BANDS]| -> Moment {
        let heard = bands.map(|strength| strength.max(floor).ln());
        std::array::from_fn(|side| heard.iter().zip(&EAR.waves[side]).map(|(band, wave)| band * wave).sum())
    };
    (bands[first..=last].iter().map(sides).collect(), first)
}

/// How strong each band of pitches is, each 10 ms.
fn bands(samples: &[f32]) -> Vec<[f32; BANDS]> {
    let count = (samples.len() + STEP).saturating_sub(LONG) / STEP;
    let one = |at: usize| {
        let moment = &samples[at * STEP..at * STEP + LONG];
        let mut wave = [0.0; POINTS];
        for (index, place) in wave[..LONG].iter_mut().enumerate() {
            // The high pitches, weaker in a voice, count as much.
            let before = moment[index.saturating_sub(1)];
            *place = (moment[index] - 0.97 * before) * EAR.window[index];
        }
        let strength = strengths(&mut wave, &EAR.turns);
        EAR.bands.each_ref().map(|band| {
            band.weights.iter().zip(&strength[band.first..]).map(|(weight, strength)| weight * strength).sum::<f32>()
        })
    };
    (0..count).map(one).collect()
}

struct Band {
    first: usize,
    weights: Vec<f32>,
}

/// What does not change from one sound to another.
struct Ear {
    window: [f32; LONG],
    /// The sine and the cosine of each part of a turn.
    turns: [(f32, f32); POINTS / 2],
    bands: [Band; BANDS],
    waves: [[f32; BANDS]; SIDES],
}

static EAR: LazyLock<Ear> = LazyLock::new(|| {
    // As the ear hears them, equal steps of pitch.
    let to_steps = |pitch: f32| 1127.0 * (1.0 + pitch / 700.0).ln();
    let to_pitch = |steps: f32| 700.0 * ((steps / 1127.0).exp() - 1.0);
    let (low, high) = (to_steps(PITCHES.0), to_steps(PITCHES.1));
    let edge =
        |index: usize| to_pitch(low + (high - low) * index as f32 / (BANDS + 1) as f32) * POINTS as f32 / RATE as f32;
    let bands = std::array::from_fn(|index| {
        let (from, middle, to) = (edge(index), edge(index + 1), edge(index + 2));
        let first = from.ceil() as usize;
        let weight = |point: usize| {
            let point = point as f32;
            if point <= middle { (point - from) / (middle - from) } else { (to - point) / (to - middle) }
        };
        Band { first, weights: (first..=to.floor() as usize).map(weight).collect() }
    });
    Ear {
        window: std::array::from_fn(|index| 0.5 - 0.5 * (TAU * index as f32 / LONG as f32).cos()),
        turns: std::array::from_fn(|index| (TAU * index as f32 / POINTS as f32).sin_cos()),
        bands,
        waves: std::array::from_fn(|side| {
            let side = (side + 1) as f32;
            // The finer the side, the smaller it comes out: made even.
            let even = (1.0 + 11.0 * (PI * side / 22.0).sin()) * (2.0 / BANDS as f32).sqrt();
            std::array::from_fn(|band| even * (PI * side * (band as f32 + 0.5) / BANDS as f32).cos())
        }),
    }
});

/// How strong each pitch is: the transform of Fourier, by halves.
fn strengths(real: &mut [f32; POINTS], turns: &[(f32, f32); POINTS / 2]) -> [f32; POINTS / 2 + 1] {
    let mut other = [0.0; POINTS];
    for from in 0..POINTS {
        let to = from.reverse_bits() >> (usize::BITS - POINTS.trailing_zeros());
        if from < to {
            real.swap(from, to);
        }
    }
    let mut half = 1;
    while half < POINTS {
        for begin in (0..POINTS).step_by(2 * half) {
            for index in 0..half {
                let (sine, cosine) = turns[index * (POINTS / 2 / half)];
                let (one, two) = (begin + index, begin + index + half);
                let turned = (real[two] * cosine + other[two] * sine, other[two] * cosine - real[two] * sine);
                (real[two], other[two]) = (real[one] - turned.0, other[one] - turned.1);
                (real[one], other[one]) = (real[one] + turned.0, other[one] + turned.1);
            }
        }
        half *= 2;
    }
    std::array::from_fn(|point| real[point] * real[point] + other[point] * other[point])
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Vowels one after the other, by where their two strongest pitches are, with a throat of `throat` Hz.
    /// It begins and ends with a third of a second of the room.
    pub fn say(vowels: &[(f32, f32, f32)], throat: f32, loud: f32) -> Vec<f32> {
        let rate = RATE as f32;
        let quiet = RATE as usize / 3;
        let mut seed = 1u32;
        let mut room = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 16) as f32 / 32_768.0 - 1.0) * 0.001
        };
        let mut said: Vec<f32> = (0..quiet).map(|_| room()).collect();
        let mut turn = 0.0f32;
        for pair in vowels.windows(2) {
            let ((from_low, from_high, seconds), (to_low, to_high, _)) = (pair[0], pair[1]);
            let count = (seconds * rate) as usize;
            for at in 0..count {
                let part = at as f32 / count as f32;
                let (low, high) = (from_low + (to_low - from_low) * part, from_high + (to_high - from_high) * part);
                turn = (turn + throat / rate) % 1.0;
                let sound = |tone: i32| {
                    let pitch = throat * tone as f32;
                    let near = |center: f32| (-((pitch - center) / 120.0).powi(2)).exp();
                    (near(low) + 0.6 * near(high) + 0.02) * (TAU * turn * tone as f32).sin()
                };
                said.push((1..30).map(sound).sum::<f32>() * loud * 0.3 + room());
            }
        }
        said.extend((0..2 * quiet).map(|_| room()));
        said
    }

    pub const EI_NAVI: [(f32, f32, f32); 6] = [
        (450.0, 1900.0, 0.12),
        (300.0, 2300.0, 0.10),
        (280.0, 1400.0, 0.08),
        (750.0, 1300.0, 0.16),
        (350.0, 1500.0, 0.06),
        (290.0, 2300.0, 0.16),
    ];
    pub const OTHER: [(f32, f32, f32); 5] = [
        (400.0, 800.0, 0.15),
        (320.0, 750.0, 0.12),
        (600.0, 1000.0, 0.14),
        (750.0, 1250.0, 0.12),
        (450.0, 850.0, 0.16),
    ];

    pub fn slower(vowels: &[(f32, f32, f32)], times: f32) -> Vec<(f32, f32, f32)> {
        vowels.iter().map(|(low, high, seconds)| (*low, *high, seconds * times)).collect()
    }

    pub fn known() -> Name {
        let mut name = Name::default();
        for (times, throat) in [(1.0, 120.0), (1.15, 126.0)] {
            assert_eq!(name.learn(&say(&slower(&EI_NAVI, times), throat, 0.8)), Ok(()));
        }
        assert!(name.is_known());
        let sentence: Vec<_> = slower(&EI_NAVI, 0.85).into_iter().chain(OTHER).collect();
        assert_eq!(name.learn_inside(&say(&sentence, 122.0, 0.8)), Ok(()));
        name
    }

    #[test]
    fn the_name_is_told_however_it_is_said() {
        let name = known();
        for (times, throat, loud) in [(1.0, 120.0, 0.8), (1.3, 118.0, 0.2), (0.8, 130.0, 0.9)] {
            let sound = say(&slower(&EI_NAVI, times), throat, loud);
            let found = name.find(&sound);
            assert!(found.away <= name.limit(), "{times}: {found:?} of {}", name.limit());
            // The room at both ends is not the name.
            let real = sound.len() - 2 * (RATE as usize / 3);
            assert!(found.end.abs_diff(real) < RATE as usize / 10, "{found:?}, {real}");
        }
        let sentence: Vec<_> = EI_NAVI.into_iter().chain(OTHER).chain(OTHER).collect();
        assert!(name.find(&say(&sentence, 120.0, 0.6)).away <= name.sure());
        for other in [say(&OTHER, 120.0, 0.8), vec![0.0; RATE as usize], Vec::new()] {
            let found = name.find(&other);
            assert!(found.away > name.limit(), "{found:?} of {}", name.limit());
        }
        // With something short before it, it is one; at the end of a sentence, it is not.
        let greeted: Vec<_> = [OTHER[0], OTHER[1]].into_iter().chain(EI_NAVI).collect();
        assert!(name.find(&say(&greeted, 120.0, 0.8)).away <= name.limit());
        let after: Vec<_> = OTHER.into_iter().chain(OTHER).chain(EI_NAVI).collect();
        assert!(name.find(&say(&after, 120.0, 0.8)).away > name.limit());
    }

    #[test]
    fn what_is_not_a_name_is_not_learned() {
        let mut name = Name::default();
        assert_eq!(name.learn(&[]), Err(NotAName::Short));
        assert_eq!(name.learn(&say(&slower(&EI_NAVI, 0.2), 120.0, 0.8)), Err(NotAName::Short));
        assert_eq!(name.learn(&say(&slower(&EI_NAVI, 4.0), 120.0, 0.8)), Err(NotAName::Long));
        assert_eq!(name.learn_inside(&say(&EI_NAVI, 120.0, 0.8)), Err(NotAName::Short), "nothing to compare it with");
        assert_eq!(name.learn(&say(&EI_NAVI, 120.0, 0.8)), Ok(()));
        assert_eq!(name.learn(&say(&OTHER, 120.0, 0.8)), Err(NotAName::Unlike));
        assert!(!name.is_known(), "once is not enough");
    }
}
