//! Short-time spectra: a mel spectrogram and a few measurements per frame.

use std::cell::RefCell;
use std::f32::consts::PI;
use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex32};

pub const MEL_BANDS: usize = 40;
/// Mel levels are relative to the loudest band of the sound, and stop here (dB).
pub const FLOOR_DB: f32 = -80.0;

pub struct Frame {
    /// dB relative to the loudest band anywhere in the sound.
    pub mel: [f32; MEL_BANDS],
    /// Sum of the power spectrum.
    pub power: f32,
    pub centroid: f32,
    pub flatness: f32,
    /// Shares of the power below 150 Hz and above 6 kHz.
    pub low: f32,
    pub high: f32,
}

pub struct Spectra {
    pub frames: Vec<Frame>,
    /// Seconds between frames. The first frame is centred on the start of the sound.
    pub hop: f32,
}

struct Plan {
    size: usize,
    rate: u32,
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    /// For each band, its first bin and the weights from there on.
    filters: Vec<(usize, Vec<f32>)>,
}

thread_local! {
    static PLAN: RefCell<Option<Plan>> = const { RefCell::new(None) };
}

fn hz_to_mel(hz: f32) -> f32 {
    2595.0 * (1.0 + hz / 700.0).log10()
}

fn mel_to_hz(mel: f32) -> f32 {
    700.0 * (10f32.powf(mel / 2595.0) - 1.0)
}

pub fn hann(size: usize) -> Vec<f32> {
    (0..size).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / size as f32).cos()).collect()
}

fn make_plan(rate: u32) -> Plan {
    let size = match rate {
        0..=25_000 => 1024,
        25_001..=50_000 => 2048,
        50_001..=100_000 => 4096,
        _ => 8192,
    };
    let bins = size / 2 + 1;
    let bin_hz = rate as f32 / size as f32;
    let (low, high) = (hz_to_mel(30.0), hz_to_mel(18_000.0));
    let edge = |i: usize| mel_to_hz(low + (high - low) * i as f32 / (MEL_BANDS + 1) as f32);
    let filters = (0..MEL_BANDS)
        .map(|band| {
            let (left, center, right) = (edge(band), edge(band + 1), edge(band + 2));
            // The lowest bands are narrower than a bin, so keep every triangle at least two wide.
            let (left, right) = (left.min(center - bin_hz), right.max(center + bin_hz));
            let first = ((left / bin_hz).ceil().max(1.0) as usize).min(bins);
            let last = ((right / bin_hz).floor() as usize).min(bins - 1);
            let weights: Vec<f32> = (first..=last.max(first))
                .take_while(|bin| *bin < bins)
                .map(|bin| {
                    let hz = bin as f32 * bin_hz;
                    let weight = if hz < center { (hz - left) / (center - left) } else { (right - hz) / (right - center) };
                    weight.max(0.0)
                })
                .collect();
            let total: f32 = weights.iter().sum::<f32>().max(1e-6);
            (first, weights.iter().map(|w| w / total).collect())
        })
        .collect();
    Plan { size, rate, fft: RealFftPlanner::new().plan_fft_forward(size), window: hann(size), filters }
}

pub fn analyze(sound: &[f32], rate: f32) -> Spectra {
    PLAN.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_none_or(|plan| plan.rate != rate as u32) {
            *slot = Some(make_plan(rate as u32));
        }
        run(slot.as_ref().unwrap(), sound, rate)
    })
}

fn run(plan: &Plan, sound: &[f32], rate: f32) -> Spectra {
    let size = plan.size;
    let hop = size / 4;
    let bins = size / 2 + 1;
    let bin_hz = rate / size as f32;
    let count = sound.len() / hop + 1;
    let mut input = plan.fft.make_input_vec();
    let mut output: Vec<Complex32> = plan.fft.make_output_vec();
    let mut scratch = plan.fft.make_scratch_vec();
    let mut power = vec![0f32; bins];
    let mut frames = Vec::with_capacity(count);
    let bin_at = |hz: f32| ((hz / bin_hz) as usize).clamp(1, bins - 1);
    let (low_bin, high_bin) = (bin_at(150.0), bin_at(6000.0));
    let (flat_from, flat_to) = (bin_at(100.0), bin_at(12_000.0));

    for index in 0..count {
        let begin = (index * hop) as isize - (size / 2) as isize;
        for (i, slot) in input.iter_mut().enumerate() {
            let at = begin + i as isize;
            let sample = if at >= 0 { sound.get(at as usize).copied().unwrap_or(0.0) } else { 0.0 };
            *slot = sample * plan.window[i];
        }
        plan.fft
            .process_with_scratch(&mut input, &mut output, &mut scratch)
            .expect("buffers come from the plan");
        let (mut total, mut weighted, mut low, mut high) = (0f32, 0f32, 0f32, 0f32);
        for (bin, value) in output.iter().enumerate().skip(1) {
            let p = value.norm_sqr();
            power[bin] = p;
            total += p;
            weighted += p * bin as f32;
            if bin < low_bin {
                low += p;
            } else if bin >= high_bin {
                high += p;
            }
        }
        let flat = &power[flat_from..=flat_to];
        let mean = flat.iter().sum::<f32>() / flat.len() as f32;
        let log_mean = flat.iter().map(|p| fast_log2(p + 1e-12)).sum::<f32>() / flat.len() as f32;
        let flatness = if mean > 1e-9 { (log_mean.exp2() / mean).clamp(0.0, 1.0) } else { 0.0 };

        let mut mel = [0f32; MEL_BANDS];
        for (band, (first, weights)) in mel.iter_mut().zip(&plan.filters) {
            *band = weights.iter().zip(&power[*first..]).map(|(w, p)| w * p).sum();
        }
        let safe = total.max(1e-12);
        frames.push(Frame {
            mel,
            power: total,
            centroid: weighted / safe * bin_hz,
            flatness,
            low: low / safe,
            high: high / safe,
        });
    }

    let loudest = frames.iter().flat_map(|f| f.mel.iter()).fold(1e-12f32, |m, p| m.max(*p));
    for frame in &mut frames {
        for band in &mut frame.mel {
            *band = (10.0 * (*band / loudest).max(1e-12).log10()).max(FLOOR_DB);
        }
    }
    Spectra { frames, hop: hop as f32 / rate }
}

/// Accurate to about 0.01, which is plenty for an average of logs.
pub fn fast_log2(x: f32) -> f32 {
    let bits = x.to_bits();
    let exponent = ((bits >> 23) & 0xff) as f32 - 127.0;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    exponent + (-1.7417939 + (2.8212026 + (-1.4699568 + (0.44717955 - 0.056570851 * m) * m) * m) * m)
}
