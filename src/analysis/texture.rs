//! Statistics of the mel spectrogram over the whole sound: how its spectrum is spread, how fast it
//! moves, and which parts move together. They tell voices from synths and breaks from hats, where
//! the timbre patch only knows how a sound starts.

use super::spectrum::{FLOOR_DB, MEL_BANDS, Spectra};

const CEPSTRA: usize = 20;
const GROUPS: usize = 8;
const GROUP: usize = MEL_BANDS / GROUPS;
/// Frames between the values that are compared to see how fast something moves.
const LAGS: [usize; 7] = [1, 2, 4, 8, 16, 32, 64];
const PAIRS: usize = GROUPS * (GROUPS - 1) / 2;

pub const COUNT: usize = 3 * CEPSTRA + 3 * MEL_BANDS + LAGS.len() * GROUPS + PAIRS + 2 * GROUPS + PAIRS;

pub fn build(spectra: &Spectra, out: &mut Vec<f32>) {
    let start = out.len();
    let count = spectra.frames.len();
    let share = 1.0 / count as f32;
    // Decibels above the floor.
    let frames: Vec<[f32; MEL_BANDS]> = spectra.frames.iter().map(|f| f.mel.map(|db| db - FLOOR_DB)).collect();
    let groups: Vec<[f32; GROUPS]> = frames.iter().map(grouped).collect();

    let mut cosines = [[0f32; MEL_BANDS]; CEPSTRA];
    for (k, row) in cosines.iter_mut().enumerate() {
        for (n, value) in row.iter_mut().enumerate() {
            *value = (std::f32::consts::PI * k as f32 * (n as f32 + 0.5) / MEL_BANDS as f32).cos() / MEL_BANDS as f32;
        }
    }
    let cepstra: Vec<[f32; CEPSTRA]> =
        frames.iter().map(|frame| std::array::from_fn(|k| frame.iter().zip(&cosines[k]).map(|(x, c)| x * c).sum())).collect();
    let (mean, deviation) = spread(&cepstra);
    out.extend(mean);
    out.extend(deviation);
    out.extend(motion(&cepstra, 1));

    // The quiet, middling and loud end of every band.
    let mut bands: Vec<Vec<f32>> = (0..MEL_BANDS).map(|b| frames.iter().map(|f| f[b]).collect()).collect();
    bands.iter_mut().for_each(|band| band.sort_unstable_by(f32::total_cmp));
    for quantile in [0.1, 0.5, 0.9] {
        out.extend(bands.iter().map(|band| {
            let at = quantile * (count - 1) as f32;
            let (low, high) = (band[at as usize], band[(at as usize + 1).min(count - 1)]);
            low + (high - low) * at.fract()
        }));
    }

    LAGS.iter().for_each(|lag| out.extend(motion(&groups, *lag)));

    let shape: Vec<[f32; GROUPS]> = cepstra.iter().map(|c| std::array::from_fn(|k| c[k + 1])).collect();
    let (_, deviation) = spread(&shape);
    pairs(&shape, |a, b, product| product * share / ((deviation[a] + 0.5) * (deviation[b] + 0.5)), out);

    // Where the level jumps: what sounds there, and which bands jump.
    let rises: Vec<[f32; MEL_BANDS]> = (0..count)
        .map(|i| std::array::from_fn(|b| (frames[i][b] - if i > 0 { frames[i - 1][b] } else { 0.0 }).max(0.0)))
        .collect();
    let rising: Vec<[f32; GROUPS]> = rises.iter().map(grouped).collect();
    let strength: Vec<[f32; 1]> = rises.iter().map(|r| [r.iter().sum::<f32>() / MEL_BANDS as f32]).collect();
    let ([mean], [deviation]) = spread(&strength);
    let weights: Vec<f32> = strength.iter().map(|[s]| (s - mean - deviation).max(0.0)).collect();
    let total = weights.iter().sum::<f32>() + 1e-6;
    for values in [&groups, &rising] {
        out.extend((0..GROUPS).map(|g| values.iter().zip(&weights).map(|(v, w)| v[g] * w / total).sum::<f32>()));
    }

    // Whether the bands jump at the same time.
    let size = spread(&rising).1.map(|d| d * (count as f32).sqrt() + 1e-3);
    pairs(&rising, |a, b, product| product / (size[a] * size[b]), out);
    debug_assert_eq!(out.len() - start, COUNT);
}

fn grouped(frame: &[f32; MEL_BANDS]) -> [f32; GROUPS] {
    std::array::from_fn(|g| frame[g * GROUP..(g + 1) * GROUP].iter().sum::<f32>() / GROUP as f32)
}

/// Mean and standard deviation.
fn spread<const D: usize>(rows: &[[f32; D]]) -> ([f32; D], [f32; D]) {
    let share = 1.0 / rows.len() as f32;
    let (mut mean, mut square) = ([0f32; D], [0f32; D]);
    rows.iter().for_each(|row| (0..D).for_each(|d| mean[d] += row[d] * share));
    rows.iter().for_each(|row| (0..D).for_each(|d| square[d] += (row[d] - mean[d]).powi(2) * share));
    (mean, square.map(f32::sqrt))
}

/// The average change between frames `lag` apart.
fn motion<const D: usize>(rows: &[[f32; D]], lag: usize) -> [f32; D] {
    let mut sum = [0f32; D];
    if rows.len() > lag {
        rows.iter().zip(&rows[lag..]).for_each(|(a, b)| (0..D).for_each(|d| sum[d] += (b[d] - a[d]).abs()));
        sum = sum.map(|s| s / (rows.len() - lag) as f32);
    }
    sum
}

/// Every pair of columns: the sum of their products around the mean, passed through `scale`.
fn pairs(rows: &[[f32; GROUPS]], scale: impl Fn(usize, usize, f32) -> f32, out: &mut Vec<f32>) {
    let (mean, _) = spread(rows);
    for a in 0..GROUPS {
        for b in a + 1..GROUPS {
            out.push(scale(a, b, rows.iter().map(|r| (r[a] - mean[a]) * (r[b] - mean[b])).sum()));
        }
    }
}
