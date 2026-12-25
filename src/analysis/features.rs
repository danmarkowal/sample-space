//! Builds the descriptors and the feature vector from the measurements.

use super::Descriptors;
use super::key::{CERTAIN_ENOUGH, Harmony, Key};
use super::pitch::PitchTrack;
use super::spectrum::{FLOOR_DB, MEL_BANDS, Spectra};
use super::tempo::Rhythm;
use super::texture;
use crate::audio::decode::Decoded;

/// Where the time slices of the timbre patch end, in seconds after the onset. They get longer
/// further in, like hearing: what happens in the first milliseconds makes a drum.
const SLICES: [f32; 8] = [0.012, 0.035, 0.08, 0.16, 0.35, 0.8, 2.0, f32::INFINITY];
const PATCH_COEFFICIENTS: usize = 14;
const SPREAD_BANDS: usize = 10;
const SCALARS: usize = 34;

pub const FEATURE_COUNT: usize = SLICES.len() * PATCH_COEFFICIENTS + MEL_BANDS + SPREAD_BANDS + SCALARS + texture::COUNT;

pub(super) fn build(
    audio: &Decoded,
    sound: &[f32],
    spectra: &Spectra,
    pitch: &PitchTrack,
    harmony: &Harmony,
    rhythm: &Rhythm,
) -> (Descriptors, Vec<f32>) {
    let rate = audio.sample_rate as f32;
    let frames = &spectra.frames;
    let duration = audio.duration() as f32;
    let active = sound.len() as f32 / rate;
    let total_power: f32 = frames.iter().map(|f| f.power).sum::<f32>().max(1e-12);
    let average = |value: &dyn Fn(&super::spectrum::Frame) -> f32| {
        frames.iter().map(|f| f.power * value(f)).sum::<f32>() / total_power
    };

    let centroid = average(&|f| f.centroid.max(20.0).log2());
    let centroid_spread = average(&|f| (f.centroid.max(20.0).log2() - centroid).powi(2)).sqrt();
    let flatness = average(&|f| f.flatness);
    let low = average(&|f| f.low);
    let high = average(&|f| f.high);

    // Level over time, from short blocks.
    let block = ((rate * 0.004) as usize).max(1);
    let levels: Vec<f32> = sound.chunks(block).map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt()).collect();
    let block_seconds = block as f32 / rate;
    let (loudest_at, loudest) = levels.iter().enumerate().fold((0, 1e-9f32), |b, (i, l)| if *l > b.1 { (i, *l) } else { b });
    let attack = levels.iter().position(|l| *l > loudest * 0.7).unwrap_or(0) as f32 * block_seconds;
    let fall_time = |ratio: f32| {
        levels[loudest_at..].iter().position(|l| *l < loudest * ratio).unwrap_or(levels.len() - loudest_at) as f32 * block_seconds
    };
    let (fall_10, fall_30) = (fall_time(0.316), fall_time(0.0316));
    let level_sum: f32 = levels.iter().sum::<f32>().max(1e-9);
    let center_of_time = levels.iter().enumerate().map(|(i, l)| i as f32 * l).sum::<f32>() / level_sum * block_seconds;
    let rms = |part: &[f32]| (part.iter().map(|s| s * s).sum::<f32>() / part.len().max(1) as f32).sqrt().max(1e-6);
    let split = ((rate * 0.05) as usize).min(sound.len());
    let punch = 20.0 * (rms(&sound[..split]) / rms(sound)).log10();
    let peak = sound.iter().fold(1e-9f32, |m, s| m.max(s.abs()));
    let crest = 20.0 * (peak / rms(sound)).log10();
    let quiet = levels.iter().filter(|l| **l < loudest * 0.01).count() as f32 / levels.len() as f32;
    let crossings = sound.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count() as f32 / sound.len() as f32 * rate;
    // Rising or falling overall: where the second half's level is relative to the first's.
    let half = levels.len() / 2;
    let slope = if half > 0 { ((rms(&levels[half..]) / rms(&levels[..half])).log10() * 20.0).clamp(-60.0, 60.0) } else { -60.0 };
    let (bright_early, bright_late) = {
        let half = frames.len() / 2;
        let of = |part: &[super::spectrum::Frame]| {
            let power: f32 = part.iter().map(|f| f.power).sum::<f32>().max(1e-12);
            part.iter().map(|f| f.power * f.centroid.max(20.0).log2()).sum::<f32>() / power
        };
        if half > 0 { (of(&frames[..half]), of(&frames[half..])) } else { (centroid, centroid) }
    };

    let width = match audio.channels.as_slice() {
        [left, right] => {
            let (mut middle, mut side) = (0f32, 0f32);
            for (l, r) in left.iter().zip(right) {
                middle += (l + r).powi(2);
                side += (l - r).powi(2);
            }
            (side / middle.max(1e-9)).sqrt().min(1.0)
        }
        _ => 0.0,
    };

    // Steady partials show up as a clear periodicity (single notes) or as a peaky spectrum (chords).
    // Hats and cymbals have peaks too, but hardly any energy in the range where pitch is heard.
    let audible = (1.0 - ((high - 0.55) / 0.35).clamp(0.0, 1.0)) * (1.0 - (flatness * 2.5).min(1.0));
    let noisiness = (flatness * 2.2).clamp(0.0, 1.0).max(0.6 * (1.0 - harmony.peakiness));
    let steady = 1.0 - (pitch.spread / 18.0).clamp(0.0, 1.0) * (1.0 - harmony.peakiness);
    let tonality = (pitch.confidence.max(0.85 * harmony.peakiness * harmony.peakiness) * audible * steady).clamp(0.0, 1.0);

    let movement = (rhythm.flux * 3.0 + centroid_spread * 0.35).clamp(0.0, 1.0);
    let erratic = (rhythm.irregularity - 0.35).clamp(0.0, 1.0) * ((rhythm.density - 3.0) / 6.0).clamp(0.0, 1.0);
    let jumps = ((rhythm.onset_contrast - 0.10) / 0.15).clamp(0.0, 1.0) * ((rhythm.density - 2.0) / 8.0).clamp(0.0, 1.0);
    let cuts = (rhythm.cuts / 6.0).min(1.0);
    let restless = ((rhythm.flux - 0.05) / 0.08).clamp(0.0, 1.0);
    let enough = (rhythm.onsets.len() as f32 / 4.0).min(1.0);
    let glitch = (enough * (0.35 * erratic + 0.35 * jumps + 0.25 * cuts + 0.25 * restless * jumps.max(erratic))).clamp(0.0, 1.0);

    let harmonic = tonality > 0.3;
    // A single note has a root. It takes several to make a mode.
    let has_mode = harmony.classes >= 3 && harmony.entropy > 0.45 && active > 0.7;
    let certainty = harmony.certainty(flatness, active);
    let (key, key_confidence) = if has_mode && (harmonic || certainty > CERTAIN_ENOUGH) {
        (Some(harmony.key), certainty)
    } else if !harmonic && pitch.confidence < 0.3 {
        (None, 0.0)
    } else if let Some(note) = pitch.note.filter(|_| pitch.confidence > 0.3) {
        (Some(Key { root: (note.round() as i32).rem_euclid(12) as u8, mode: None }), pitch.confidence)
    } else if harmonic {
        let root = harmony.chroma.iter().enumerate().fold((0, 0f32), |b, (i, c)| if *c > b.1 { (i, *c) } else { b }).0;
        (Some(Key { root: root as u8, mode: None }), harmony.confidence * tonality)
    } else {
        (None, 0.0)
    };
    let chromatic = if harmonic && harmony.classes >= 4 { (harmony.outside * 3.2 * tonality.sqrt()).clamp(0.0, 1.0) } else { 0.0 };

    let descriptors = Descriptors {
        duration,
        active,
        sample_rate: audio.sample_rate,
        channels: audio.source_channels,
        loudness: 20.0 * loudest.log10(),
        brightness: centroid.exp2(),
        noisiness,
        tonality,
        pitch: pitch.note.filter(|_| pitch.confidence > 0.3),
        pitch_confidence: pitch.confidence,
        key,
        key_confidence,
        chromatic,
        attack,
        punch,
        onsets: rhythm.onsets.len() as u16,
        density: rhythm.density,
        bpm: rhythm.bpm.filter(|(_, sure)| *sure > 0.3).map(|(bpm, _)| bpm),
        glitch,
        movement,
        width,
    };

    let mut features = Vec::with_capacity(FEATURE_COUNT);
    patch(spectra, &mut features);
    // The average spectrum, relative to its loudest band.
    let mut mean = [0f32; MEL_BANDS];
    for frame in frames {
        for (sum, db) in mean.iter_mut().zip(&frame.mel) {
            *sum += 10f32.powf(db / 10.0);
        }
    }
    let top = mean.iter().fold(1e-12f32, |m, v| m.max(*v));
    features.extend(mean.iter().map(|v| (10.0 * (v / top).max(1e-12).log10()).max(FLOOR_DB)));
    // How much each part of the spectrum moves.
    for group in 0..SPREAD_BANDS {
        let bands = group * MEL_BANDS / SPREAD_BANDS..(group + 1) * MEL_BANDS / SPREAD_BANDS;
        let values: Vec<f32> = frames.iter().map(|f| f.mel[bands.clone()].iter().sum::<f32>() / bands.len() as f32).collect();
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        features.push((values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / values.len() as f32).sqrt());
    }
    let log = |x: f32| (x + 1e-3).ln();
    let note = pitch.note.unwrap_or(50.0);
    let scalars: [f32; SCALARS] = [
        log(duration),
        log(active),
        log(attack),
        log(fall_10),
        log(fall_30),
        log(center_of_time),
        center_of_time / active.max(1e-3),
        punch,
        crest,
        quiet,
        slope,
        centroid,
        centroid_spread,
        bright_late - bright_early,
        flatness,
        low,
        high,
        log(crossings / 1000.0),
        note * pitch.confidence,
        pitch.confidence,
        pitch.clarity,
        pitch.glide,
        pitch.spread,
        harmony.peakiness,
        harmony.entropy,
        harmony.outside,
        harmony.confidence,
        log(rhythm.density),
        rhythm.periodicity,
        rhythm.irregularity,
        rhythm.flux,
        rhythm.onset_contrast,
        rhythm.cuts,
        width,
    ];
    features.extend(scalars);
    texture::build(spectra, &mut features);
    debug_assert_eq!(features.len(), FEATURE_COUNT);
    features.iter_mut().for_each(|f| {
        if !f.is_finite() {
            *f = 0.0;
        }
    });
    (descriptors, features)
}

/// The timbre patch: for each time slice, the first cosine coefficients of its mel spectrum.
/// Slices after the end of the sound read as silence.
fn patch(spectra: &Spectra, out: &mut Vec<f32>) {
    let frames = &spectra.frames;
    let mut from = 0f32;
    for to in &SLICES {
        let first = (from / spectra.hop).round() as usize;
        let last = if to.is_finite() { ((to / spectra.hop).round() as usize).max(first + 1) } else { usize::MAX };
        from = *to;
        let mut mean = [FLOOR_DB; MEL_BANDS];
        let part = frames.get(first..last.min(frames.len()).max(first)).unwrap_or(&[]);
        if !part.is_empty() {
            // Short sounds only fill a part of a long slice, and the rest is silent.
            let wanted = if to.is_finite() { last - first } else { part.len() } as f32;
            for (band, value) in mean.iter_mut().enumerate() {
                let sum: f32 = part.iter().map(|f| f.mel[band]).sum();
                *value = (sum + FLOOR_DB * (wanted - part.len() as f32)) / wanted;
            }
        }
        for k in 0..PATCH_COEFFICIENTS {
            let sum: f32 = mean
                .iter()
                .enumerate()
                .map(|(n, v)| v * (std::f32::consts::PI * k as f32 * (n as f32 + 0.5) / MEL_BANDS as f32).cos())
                .sum();
            out.push(sum / MEL_BANDS as f32);
        }
    }
}
