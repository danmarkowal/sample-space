//! Key detection: a tuning-corrected chroma from spectral peaks, matched against key profiles.

use std::cell::RefCell;
use std::f32::consts::TAU;
use std::fmt;

use realfft::RealFftPlanner;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    Major,
    Minor,
}

/// A root, and a mode when there's enough harmony to tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Key {
    /// 0 is C, 11 is B.
    pub root: u8,
    pub mode: Option<Mode>,
}

pub const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let root = NOTE_NAMES[self.root as usize % 12];
        match self.mode {
            Some(Mode::Major) => write!(f, "{root} maj"),
            Some(Mode::Minor) => write!(f, "{root} min"),
            None => write!(f, "{root}"),
        }
    }
}

/// "A#2" for MIDI note 46.
pub fn note_name(midi: f32) -> String {
    let note = midi.round() as i32;
    format!("{}{}", NOTE_NAMES[note.rem_euclid(12) as usize], note.div_euclid(12) - 1)
}

pub struct Harmony {
    /// Share of the pitched energy on each pitch class.
    pub chroma: [f32; 12],
    /// The same for the notes below middle C, where the root tends to be.
    pub bass: [f32; 12],
    /// The same for the first quarter of the sound. Loops tend to start on their home chord.
    pub opening: [f32; 12],
    pub key: Key,
    /// How far this key is ahead of the other 23, 0 to 1.
    pub confidence: f32,
    /// Share of the energy outside the best key's scale.
    pub outside: f32,
    /// 0 when all the energy is on one pitch class, 1 when it's spread evenly.
    pub entropy: f32,
    /// How peaky the spectrum is, 0 (noise) to 1 (partials only).
    pub peakiness: f32,
    /// Pitch classes that carry a real part of the energy.
    pub classes: u8,
}

const FFT: usize = 4096;
/// How much each pitch class above the root speaks for a major and a minor key: over the whole
/// range, in the bass, and in the opening, then a constant. Learned by `training/open/keymix.py` from
/// loops with their key in the name and from open datasets, which together count for as much.
/// The README has how well it does on sounds it wasn't learned from.
///
/// Those loops are mostly in minor keys, so the major ones count twice.
const MAJOR: [f32; 37] = [
    4.00, -2.15, 0.19, -2.30, 3.78, -0.47, -3.15, 4.43, -1.81, -0.43, -3.56, 3.07, //
    2.65, -0.04, -0.12, -0.74, 1.08, 1.36, -0.29, 1.80, -1.12, -0.09, -2.04, -0.92, //
    3.11, -1.85, 1.30, -1.40, 2.23, -1.10, -0.86, 0.52, -1.27, -0.93, -1.33, -0.69, //
    -0.79,
];
const MINOR: [f32; 37] = [
    4.14, -4.63, 1.45, 3.10, -2.91, -0.74, -2.13, 5.50, -1.33, -4.09, 0.32, -1.56, //
    2.09, -1.57, -0.51, 0.08, -0.12, -0.53, -0.71, 1.17, 0.47, -1.18, -0.53, -0.50, //
    2.74, -1.85, 0.39, 1.87, -0.05, -0.57, -0.79, 1.81, -0.71, -0.54, 0.45, -0.86, //
    0.79,
];
const MAJOR_SCALE: [bool; 12] = [true, false, true, false, true, true, false, true, false, true, false, true];
/// Natural minor with the raised seventh, which minor keys use all the time.
const MINOR_SCALE: [bool; 12] = [true, false, true, true, false, true, false, true, true, false, true, true];

/// What says that a key means something, in the order [`Harmony::certainty`] looks at it, then a
/// constant. Learned by `training/open/gatefit.py` from the same sounds, next to drums, noises and loops that experts said have no key.
const CERTAIN: [f32; 7] = [1.43, 13.88, -10.63, 3.5, -4.94, 0.46, -13.58];
/// From this certainty on, a key with a mode is worth showing.
pub const CERTAIN_ENOUGH: f32 = 0.45;

impl Harmony {
    /// The chance that the key is right, or its relative, given how flat the spectrum is and how
    /// many seconds the sound lasts. Mixes and drums can have a key too, however little of them is tonal.
    pub fn certainty(&self, flatness: f32, active: f32) -> f32 {
        let signs = [self.peakiness, self.entropy, self.outside, self.confidence, flatness, (active + 1e-3).ln(), 1.0];
        1.0 / (1.0 + (-signs.iter().zip(&CERTAIN).map(|(a, b)| a * b).sum::<f32>()).exp())
    }
}

thread_local! {
    static PLANNER: RefCell<RealFftPlanner<f32>> = RefCell::new(RealFftPlanner::new());
}

/// `low` is the sound at around 11 kHz.
pub fn analyze(low: &[f32], rate: f32) -> Harmony {
    let fft = PLANNER.with(|planner| planner.borrow_mut().plan_fft_forward(FFT));
    let mut input = fft.make_input_vec();
    let mut output = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let bin_hz = rate / FFT as f32;
    let (from, to) = ((50.0 / bin_hz) as usize, ((2500.0 / bin_hz) as usize).min(FFT / 2 - 2));
    let length = low.len().clamp(1, FFT);
    let window = super::spectrum::hann(length + 1);
    let hop = FFT / 3;

    // Note, weight, and whether it's in the opening.
    let mut partials: Vec<(f32, f32, bool)> = Vec::new();
    let mut power = vec![0f32; FFT / 2 + 1];
    let (mut peaky, mut peaky_weight) = (0f32, 0f32);
    let mut at = 0;
    loop {
        let part = &low[at.min(low.len())..low.len().min(at + length)];
        input.fill(0.0);
        for ((slot, s), w) in input.iter_mut().zip(part).zip(&window[1..]) {
            *slot = s * w;
        }
        fft.process_with_scratch(&mut input, &mut output, &mut scratch).expect("sizes match");
        for (p, value) in power.iter_mut().zip(&output) {
            *p = value.norm_sqr();
        }
        let band = &power[from..to];
        let total: f32 = band.iter().sum();
        if total > 1e-9 {
            // Flatness of short stretches of the spectrum, weighted by their energy. Noise sits
            // around 0.56 however it's coloured, partials get close to 0.
            for stretch in band.chunks(24) {
                let mean = stretch.iter().sum::<f32>() / stretch.len() as f32;
                let log_mean = stretch.iter().map(|p| super::spectrum::fast_log2(p + 1e-14)).sum::<f32>() / stretch.len() as f32;
                peaky += mean * (log_mean.exp2() / mean.max(1e-14)).min(1.0);
                peaky_weight += mean;
            }
            let threshold = band.iter().fold(0f32, |m, p| m.max(*p)) * 1e-3;
            for bin in from.max(2)..to {
                let p = power[bin];
                if p > threshold && p > power[bin - 1] && p >= power[bin + 1] && p > 2.0 * power[bin - 2].min(power[bin + 2]) {
                    let (a, b, c) = (power[bin - 1].max(1e-14).ln(), p.ln(), power[bin + 1].max(1e-14).ln());
                    let curve = a - 2.0 * b + c;
                    let shift = if curve.abs() > 1e-6 { (0.5 * (a - c) / curve).clamp(-0.5, 0.5) } else { 0.0 };
                    let hz = (bin as f32 + shift) * bin_hz;
                    // The square root keeps one loud bass note from drowning out the chords.
                    let weight = p.sqrt().sqrt() * (1.0 - 0.6 * ((hz - 900.0) / 1600.0).clamp(0.0, 1.0));
                    partials.push((69.0 + 12.0 * (hz / 440.0).log2(), weight, at <= low.len() / 5));
                }
            }
        }
        at += hop;
        if at + length / 2 >= low.len() {
            break;
        }
    }

    // Samples pitched by ear or off tape can be up to half a semitone out.
    let (mut re, mut im) = (0f32, 0f32);
    for (note, weight, _) in &partials {
        let angle = TAU * note.fract();
        re += weight * angle.cos();
        im += weight * angle.sin();
    }
    let tuning = if partials.is_empty() { 0.0 } else { im.atan2(re) / TAU };
    let mut chroma = [0f32; 12];
    let mut bass = [0f32; 12];
    let mut opening = [0f32; 12];
    for (note, weight, first) in &partials {
        let note = note - tuning;
        let nearest = note.round();
        let share = weight * (1.0 - (note - nearest).abs() * 1.6).max(0.0);
        let class = (nearest as i32).rem_euclid(12) as usize;
        chroma[class] += share;
        if nearest < 60.0 {
            bass[class] += share;
        }
        if *first {
            opening[class] += share;
        }
    }
    let total: f32 = chroma.iter().sum::<f32>();
    for part in [&mut chroma, &mut bass, &mut opening] {
        let total: f32 = part.iter().sum();
        if total > 0.0 {
            part.iter_mut().for_each(|c| *c /= total);
        }
    }

    let mut scores: Vec<(f32, Key)> = Vec::with_capacity(24);
    for root in 0..12u8 {
        for (mode, profile) in [(Mode::Major, &MAJOR), (Mode::Minor, &MINOR)] {
            scores.push((score([&chroma, &bass, &opening], profile, root), Key { root, mode: Some(mode) }));
        }
    }
    scores.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (best, key) = scores[0];
    let odds: f32 = scores.iter().map(|(score, _)| (score - best).exp()).sum();
    let scale = if key.mode == Some(Mode::Major) { &MAJOR_SCALE } else { &MINOR_SCALE };
    let outside = (0..12).filter(|i| !scale[*i]).map(|i| chroma[(i + key.root as usize) % 12]).sum();
    let entropy = -chroma.iter().filter(|c| **c > 0.0).map(|c| c * c.ln()).sum::<f32>() / 12f32.ln();
    let flat = if peaky_weight > 0.0 { peaky / peaky_weight } else { 0.56 };
    Harmony {
        chroma,
        bass,
        opening,
        key,
        confidence: if total > 0.0 { 1.0 / odds } else { 0.0 },
        outside,
        entropy,
        peakiness: ((0.5 - flat) / 0.45).clamp(0.0, 1.0),
        classes: chroma.iter().filter(|c| **c > 0.05).count() as u8,
    }
}

fn score(chromas: [&[f32; 12]; 3], profile: &[f32; 37], root: u8) -> f32 {
    let parts = chromas.iter().zip(profile.chunks_exact(12));
    let sum: f32 = parts
        .map(|(chroma, weights)| (0..12).map(|i| weights[i] * chroma[(i + root as usize) % 12].sqrt()).sum::<f32>())
        .sum();
    sum + profile[36]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chords(notes: &[&[f32]]) -> Vec<f32> {
        let rate = 11_025.0;
        let mut out = Vec::new();
        for chord in notes {
            for i in 0..11_025 {
                let t = i as f32 / rate;
                let sample: f32 = chord
                    .iter()
                    .flat_map(|note| (1..4).map(move |h| (note, h as f32)))
                    .map(|(note, h)| (TAU * 440.0 * 2f32.powf((note - 69.0) / 12.0) * h * t).sin() / (h * h))
                    .sum();
                out.push(sample * 0.2);
            }
        }
        out
    }

    #[test]
    fn a_cadence_gives_its_key_away() {
        // I IV V I in D major, then i iv V i in A minor.
        let major = chords(&[&[62.0, 66.0, 69.0], &[67.0, 71.0, 74.0], &[69.0, 73.0, 76.0], &[62.0, 66.0, 69.0]]);
        assert_eq!(analyze(&major, 11_025.0).key, Key { root: 2, mode: Some(Mode::Major) });
        let minor = chords(&[&[57.0, 60.0, 64.0], &[62.0, 65.0, 69.0], &[64.0, 68.0, 71.0], &[57.0, 60.0, 64.0]]);
        let harmony = analyze(&minor, 11_025.0);
        assert_eq!(harmony.key, Key { root: 9, mode: Some(Mode::Minor) });
        assert!(harmony.outside < 0.1);
        assert!(harmony.peakiness > 0.7);
    }
}
