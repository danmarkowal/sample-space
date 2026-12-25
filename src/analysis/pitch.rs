//! Fundamental frequency tracking with the normalised square difference function (McLeod's pitch
//! method), on a copy of the sound resampled to about 11 kHz.

use std::cell::RefCell;

use realfft::RealFftPlanner;

const FRAME: usize = 1024;
const HOP: usize = 256;
const MIN_HZ: f32 = 28.0;
const MAX_HZ: f32 = 2200.0;
/// Pitch is followed for this long. It's a one-shot's note that matters, and that's at the start.
const MAX_SECONDS: f32 = 4.0;

pub struct PitchTrack {
    /// The sound at `low_rate`, for the harmony analysis to reuse.
    pub low: Vec<f32>,
    pub low_rate: f32,
    /// The note that stands out, as a MIDI number.
    pub note: Option<f32>,
    /// Share of the sound's energy that's clearly at that note.
    pub confidence: f32,
    /// Energy-weighted average clarity, 0 to 1.
    pub clarity: f32,
    /// Semitones between where the pitch starts and where it settles. Kicks fall by a lot.
    pub glide: f32,
    /// Spread of the pitch over time, in semitones.
    pub spread: f32,
}

thread_local! {
    static PLANNER: RefCell<RealFftPlanner<f32>> = RefCell::new(RealFftPlanner::new());
}

/// Averages down by a whole factor after a two-pole-ish smoothing, to around 11 kHz.
fn downsample(sound: &[f32], rate: f32) -> (Vec<f32>, f32) {
    let factor = (rate / 11_025.0).round().max(1.0) as usize;
    if factor == 1 {
        return (sound.to_vec(), rate);
    }
    // A windowed sinc, long enough to keep hats from folding down into the pitch range.
    let taps = factor * 8 + 1;
    let middle = (taps / 2) as f32;
    let cutoff = 0.45 / factor as f32;
    let window = super::spectrum::hann(taps + 1);
    let mut kernel: Vec<f32> = (0..taps)
        .map(|i| {
            let x = i as f32 - middle;
            let sinc = if x == 0.0 { 2.0 * cutoff } else { (2.0 * std::f32::consts::PI * cutoff * x).sin() / (std::f32::consts::PI * x) };
            sinc * window[i + 1]
        })
        .collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);
    let half = taps / 2;
    let out = (0..sound.len().div_ceil(factor))
        .map(|i| {
            let center = i * factor;
            if center >= half && center + half < sound.len() {
                let part = &sound[center - half..=center + half];
                kernel.iter().zip(part).map(|(k, s)| k * s).sum()
            } else {
                kernel
                    .iter()
                    .enumerate()
                    .filter_map(|(k, w)| Some(w * sound.get((center + k).checked_sub(half)?)?))
                    .sum()
            }
        })
        .collect();
    (out, rate / factor as f32)
}

struct Reading {
    note: f32,
    clarity: f32,
    energy: f32,
}

pub fn track(sound: &[f32], rate: f32) -> PitchTrack {
    let (low, low_rate) = downsample(sound, rate);
    let readings = PLANNER.with(|planner| read(&low, low_rate, &mut planner.borrow_mut()));
    let total: f32 = readings.iter().map(|r| r.energy).sum::<f32>().max(1e-12);
    let clarity = readings.iter().map(|r| r.energy * r.clarity).sum::<f32>() / total;

    // Vote for notes, half a semitone apart. Later frames count for more than their energy, since
    // that's where a drum settles on its pitch and where people hear it.
    let mut votes = vec![0f32; 2 * 128];
    let weight = |r: &Reading| if r.clarity > 0.75 { (r.energy / total).powf(0.3) * (r.clarity - 0.7) } else { 0.0 };
    for r in &readings {
        let slot = (r.note * 2.0).round() as isize;
        for (offset, share) in [(-1, 0.5), (0, 1.0), (1, 0.5)] {
            if let Some(vote) = votes.get_mut((slot + offset).max(0) as usize) {
                *vote += share * weight(r);
            }
        }
    }
    let (best, votes_for_best) = votes.iter().enumerate().fold((0, 0f32), |b, (i, v)| if *v > b.1 { (i, *v) } else { b });
    let mut note = None;
    let mut confidence = 0.0;
    let (mut glide, mut spread) = (0.0, 0.0);
    if votes_for_best > 0.0 {
        let around = best as f32 / 2.0;
        let (mut sum, mut weights, mut near_energy) = (0f32, 0f32, 0f32);
        for r in readings.iter().filter(|r| (r.note - around).abs() < 0.8 && r.clarity > 0.75) {
            sum += r.note * weight(r);
            weights += weight(r);
            near_energy += r.energy;
        }
        if weights > 0.0 {
            let average = sum / weights;
            confidence = (near_energy / total).clamp(0.0, 1.0) * clarity.clamp(0.0, 1.0);
            note = Some(average);
            let clear: Vec<&Reading> = readings.iter().filter(|r| r.clarity > 0.6).collect();
            if let Some(first) = clear.first() {
                glide = (first.note - average).clamp(-48.0, 48.0);
            }
            let sum: f32 = clear.iter().map(|r| r.energy).sum::<f32>().max(1e-12);
            spread = (clear.iter().map(|r| r.energy * (r.note - average).powi(2)).sum::<f32>() / sum).sqrt().min(36.0);
        }
    }
    PitchTrack { low, low_rate, note, confidence, clarity, glide, spread }
}

fn read(low: &[f32], rate: f32, planner: &mut RealFftPlanner<f32>) -> Vec<Reading> {
    let size = FRAME * 2;
    let forward = planner.plan_fft_forward(size);
    let inverse = planner.plan_fft_inverse(size);
    let mut buffer = forward.make_input_vec();
    let mut spectrum = forward.make_output_vec();
    let mut autocorrelation = inverse.make_output_vec();
    let mut scratch = vec![Default::default(); forward.get_scratch_len().max(inverse.get_scratch_len())];
    let mut nsdf = vec![0f32; FRAME];
    let max_lag = ((rate / MIN_HZ) as usize).min(FRAME * 3 / 4);
    let min_lag = ((rate / MAX_HZ) as usize).max(2);

    let limit = low.len().min((MAX_SECONDS * rate) as usize);
    let mut readings = Vec::new();
    let mut at = 0;
    while at < limit {
        let part = &low[at..low.len().min(at + FRAME)];
        at += HOP;
        // The tail end of a sound is mostly zero padding, but very short sounds are all tail.
        if part.len() < FRAME / 2 && !readings.is_empty() {
            break;
        }
        let energy: f32 = part.iter().map(|s| s * s).sum();
        if energy < 1e-9 {
            readings.push(Reading { note: 0.0, clarity: 0.0, energy: 0.0 });
            continue;
        }
        buffer.fill(0.0);
        buffer[..part.len()].copy_from_slice(part);
        forward.process_with_scratch(&mut buffer, &mut spectrum, &mut scratch).expect("sizes match");
        for value in &mut spectrum {
            *value = realfft::num_complex::Complex32::new(value.norm_sqr(), 0.0);
        }
        inverse.process_with_scratch(&mut spectrum, &mut autocorrelation, &mut scratch).expect("sizes match");

        // NSDF: 2 r(lag) / (energy of both halves).
        let n = part.len();
        let mut norm = 2.0 * energy;
        let scale = 1.0 / size as f32;
        let lags = max_lag.min(n * 3 / 4);
        for lag in 0..lags {
            nsdf[lag] = if norm > 1e-9 { 2.0 * autocorrelation[lag] * scale / norm } else { 0.0 };
            norm -= part[lag] * part[lag] + part[n - 1 - lag] * part[n - 1 - lag];
        }
        if lags < min_lag + 3 {
            continue;
        }

        // Peaks between positive-going and negative-going zero crossings; take the first that's
        // nearly as high as the highest.
        let mut peaks: Vec<(usize, f32)> = Vec::new();
        let mut lag = 1;
        while lag < lags && nsdf[lag] > 0.0 {
            lag += 1;
        }
        let mut current: Option<(usize, f32)> = None;
        while lag + 1 < lags {
            if nsdf[lag] > 0.0 {
                if nsdf[lag] >= nsdf[lag - 1] && nsdf[lag] >= nsdf[lag + 1] && current.is_none_or(|c| nsdf[lag] > c.1) {
                    current = Some((lag, nsdf[lag]));
                }
            } else if let Some(peak) = current.take() {
                peaks.push(peak);
            }
            lag += 1;
        }
        peaks.extend(current);
        let highest = peaks.iter().fold(0f32, |m, p| m.max(p.1));
        let picked = peaks.iter().find(|p| p.0 >= min_lag && p.1 >= 0.88 * highest);
        let Some(&(lag, clarity)) = picked else {
            readings.push(Reading { note: 0.0, clarity: 0.0, energy });
            continue;
        };
        let (a, b, c) = (nsdf[lag - 1], nsdf[lag], nsdf[(lag + 1).min(lags - 1)]);
        let curve = a - 2.0 * b + c;
        let shift = if curve.abs() > 1e-6 { (0.5 * (a - c) / curve).clamp(-0.5, 0.5) } else { 0.0 };
        let hz = rate / (lag as f32 + shift);
        readings.push(Reading { note: 69.0 + 12.0 * (hz / 440.0).log2(), clarity: clarity.clamp(0.0, 1.0), energy });
    }
    readings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_note_of_simple_tones() {
        let rate = 44_100.0;
        for (hz, note) in [(55.0, 33.0), (220.0, 57.0), (523.25, 72.0), (1046.5, 84.0)] {
            // A saw-ish tone that fades, like a one-shot.
            let sound: Vec<f32> = (0..30_000)
                .map(|i| {
                    let t = i as f32 / rate;
                    (1..6).map(|h| (std::f32::consts::TAU * hz * h as f32 * t).sin() / h as f32).sum::<f32>() * (-3.0 * t).exp()
                })
                .collect();
            let track = track(&sound, rate);
            assert!((track.note.unwrap() - note).abs() < 0.3, "{hz} Hz read as {:?}", track.note);
            assert!(track.confidence > 0.7);
        }
    }

    #[test]
    fn noise_has_no_clear_pitch() {
        let mut state = 1u32;
        let noise: Vec<f32> = (0..20_000)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 8) as f32 / (1 << 23) as f32 - 1.0
            })
            .collect();
        assert!(track(&noise, 44_100.0).confidence < 0.2);
    }
}
