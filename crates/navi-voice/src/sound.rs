//! From what the microphone gives to what the models take: one channel, 16 kHz.

/// Samples a second, for every model.
pub const RATE: u32 = 16_000;

/// How many samples of the slower rate the filter looks at on each side.
const REACH: f64 = 16.0;

/// To [`RATE`], with a windowed sinc: what is above the new limit is taken out, so it does not come back
/// as noise.
pub fn to_model_rate(samples: &[f32], rate: u32) -> Vec<f32> {
    if rate == RATE || samples.is_empty() {
        return samples.to_vec();
    }
    let step = f64::from(rate) / f64::from(RATE);
    let widen = step.max(1.0);
    let reach = REACH * widen;
    let count = (samples.len() as f64 / step) as usize;
    (0..count)
        .map(|index| {
            let center = index as f64 * step;
            let from = (center - reach).ceil().max(0.0) as usize;
            let to = ((center + reach).floor() as usize).min(samples.len() - 1);
            let (mut sum, mut weights) = (0.0, 0.0);
            for (at, sample) in samples[from..=to].iter().enumerate() {
                let away = ((from + at) as f64 - center) / widen;
                let weight = sinc(away) * (0.5 + 0.5 * (std::f64::consts::PI * away / REACH).cos());
                sum += f64::from(*sample) * weight;
                weights += weight;
            }
            (sum / weights) as f32
        })
        .collect()
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) }
}

/// How loud, 0 to 1, as an ear would say.
pub fn loudness(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let power = samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32;
    let decibels = 10.0 * power.max(1e-10).log10();
    ((decibels + 60.0) / 50.0).clamp(0.0, 1.0)
}

/// Is there anything to transcribe? A model given silence makes words up.
pub fn has_sound(samples: &[f32]) -> bool {
    let window = RATE as usize / 20;
    samples.chunks(window).filter(|chunk| loudness(chunk) > 0.15).count() >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frequency: f64, rate: u32, seconds: f64) -> Vec<f32> {
        (0..(f64::from(rate) * seconds) as usize)
            .map(|i| (std::f64::consts::TAU * frequency * i as f64 / f64::from(rate)).sin() as f32 * 0.5)
            .collect()
    }

    fn middle(samples: &[f32]) -> &[f32] {
        &samples[samples.len() / 4..samples.len() * 3 / 4]
    }

    fn strongest(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |most, sample| sample.abs().max(most))
    }

    #[test]
    fn a_voice_keeps_its_pitch_and_strength() {
        for rate in [8_000, 44_100, 48_000, 96_000] {
            let sound = to_model_rate(&tone(440.0, rate, 1.0), rate);
            assert!(sound.len().abs_diff(16_000) <= 1, "{rate}: {}", sound.len());
            let wanted = tone(440.0, RATE, 1.0);
            let wrong = middle(&sound).iter().zip(middle(&wanted)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(wrong < 0.02, "{rate}: {wrong}");
        }
    }

    #[test]
    fn what_is_too_high_does_not_come_back_as_noise() {
        let sound = to_model_rate(&tone(12_000.0, 48_000, 1.0), 48_000);
        assert!(strongest(middle(&sound)) < 0.01, "{}", strongest(middle(&sound)));
    }

    #[test]
    fn silence_is_told_from_speech() {
        assert!(!has_sound(&[]));
        assert!(!has_sound(&vec![0.0002; RATE as usize]));
        assert!(has_sound(&tone(200.0, RATE, 0.5)));
        assert_eq!(to_model_rate(&[], 48_000), Vec::<f32>::new());
        assert!(loudness(&tone(200.0, RATE, 0.1)) > 0.8);
    }
}
