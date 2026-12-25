//! Onsets, how regular they are, and the tempo of loops.

use super::spectrum::{MEL_BANDS, Spectra};

pub struct Rhythm {
    /// Seconds from the start of the sound.
    pub onsets: Vec<f32>,
    /// Per second of analysed sound.
    pub density: f32,
    /// How well the onset strength repeats, 0 to 1.
    pub periodicity: f32,
    /// Spread of the gaps between onsets relative to their average.
    pub irregularity: f32,
    /// Tempo, if this could be a loop, and how sure that is (0 to 1).
    pub bpm: Option<(f32, f32)>,
    /// The tempos it was chosen from.
    pub candidates: Vec<Candidate>,
    /// Average change of timbre from frame to frame (0 to 1).
    pub flux: f32,
    /// Average change of timbre from one onset to the next (0 to 1).
    pub onset_contrast: f32,
    /// Sudden drops to (near) silence per second, as in stutters and gated sounds.
    pub cuts: f32,
}

pub fn analyze(spectra: &Spectra, duration: f32) -> Rhythm {
    let frames = &spectra.frames;
    let hop = spectra.hop;
    let strength: Vec<f32> = std::iter::once(0.0)
        .chain(frames.windows(2).map(|w| {
            let rise: f32 = w[0].mel.iter().zip(&w[1].mel).map(|(a, b)| (b.max(-60.0) - a.max(-60.0)).max(0.0)).sum();
            rise / MEL_BANDS as f32
        }))
        .collect();

    // An onset is a local maximum well above what's around it.
    let reach = ((0.1 / hop) as usize).max(2);
    let near = ((0.03 / hop) as usize).max(1);
    let mut onsets = vec![0.0f32];
    for i in 1..strength.len() {
        let value = strength[i];
        if value < 2.0 {
            continue;
        }
        let window = &strength[i.saturating_sub(reach)..(i + reach + 1).min(strength.len())];
        let mean = window.iter().sum::<f32>() / window.len() as f32;
        let close = &strength[i.saturating_sub(near)..(i + near + 1).min(strength.len())];
        let time = i as f32 * hop;
        if value >= close.iter().fold(0f32, |m, v| m.max(*v))
            && value > mean * 1.6 + 1.0
            && time - onsets.last().copied().unwrap_or(-1.0) > 0.045
        {
            onsets.push(time);
        }
    }

    let length = (frames.len() as f32 * hop).max(0.05);
    let gaps: Vec<f32> = onsets.windows(2).map(|w| w[1] - w[0]).collect();
    let irregularity = if gaps.len() >= 2 {
        let mean = gaps.iter().sum::<f32>() / gaps.len() as f32;
        (gaps.iter().map(|g| (g - mean).powi(2)).sum::<f32>() / gaps.len() as f32).sqrt() / mean
    } else {
        0.0
    };

    let distance = |a: usize, b: usize| {
        let (a, b) = (&frames[a].mel, &frames[b].mel);
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / MEL_BANDS as f32 / 80.0
    };
    let flux = if frames.len() > 1 {
        (1..frames.len()).map(|i| distance(i - 1, i)).sum::<f32>() / (frames.len() - 1) as f32
    } else {
        0.0
    };
    let after = |time: f32| ((time / hop) as usize + 1).min(frames.len() - 1);
    let onset_contrast = if onsets.len() > 1 {
        onsets.windows(2).map(|w| distance(after(w[0]), after(w[1]))).sum::<f32>() / (onsets.len() - 1) as f32
    } else {
        0.0
    };
    let loudest = frames.iter().fold(1e-12f32, |m, f| m.max(f.power));
    let step = ((0.02 / hop) as usize).max(1);
    let cuts = (step..frames.len())
        .filter(|i| frames[i - step].power > loudest * 0.02 && frames[*i].power < frames[i - step].power * 0.001)
        .count() as f32
        / length;

    let (periodicity, bpm, candidates) = tempo(&strength, hop, duration, onsets.len());
    Rhythm {
        density: onsets.len() as f32 / length,
        onsets,
        periodicity,
        irregularity,
        bpm,
        candidates,
        flux,
        onset_contrast,
        cuts,
    }
}

/// What's known about a tempo a loop could have.
pub const CLUES: usize = 19;

/// A possible tempo, and the clues that speak for or against it.
pub struct Candidate {
    pub bpm: f32,
    pub clues: [f32; CLUES],
}

/// Tempos the [`Candidate`] clues tell apart, a third of an octave from each other or less.
const TEMPOS: [f32; 9] = [58.0, 72.0, 84.0, 96.0, 112.0, 128.0, 145.0, 165.0, 190.0];

/// How well the onset strength matches itself when it's shifted, for each shift in frames.
fn repeats(strength: &[f32], hop: f32) -> Vec<f32> {
    let mean = strength.iter().sum::<f32>() / strength.len().max(1) as f32;
    let centered: Vec<f32> = strength.iter().map(|s| s - mean).collect();
    let energy: f32 = centered.iter().map(|s| s * s).sum::<f32>().max(1e-6);
    let longest = ((8.4 / hop) as usize).min(centered.len());
    (0..longest)
        .map(|lag| {
            let overlap = centered.len() as f32 / (centered.len() - lag) as f32;
            centered.iter().zip(&centered[lag..]).map(|(a, b)| a * b).sum::<f32>() / energy * overlap.min(3.0)
        })
        .collect()
}

/// The tempos a loop could have. Most loops are a whole number of beats long, which gives exact
/// ones. Those with a tail, or cut from something longer, only have their rhythm to go by.
fn candidates(repeats: &[f32], hop: f32, duration: f32, active: f32, onsets: usize) -> Vec<Candidate> {
    let at_lag = |seconds: f32| {
        // Take the best of the neighbouring lags, since hits can fall on either side of a frame.
        let whole = (seconds / hop) as usize;
        if whole + 2 >= repeats.len() || seconds > active * 0.8 {
            return 0.0;
        }
        repeats[whole.saturating_sub(1).max(1)..=whole + 2].iter().fold(0f32, |m, v| m.max(*v))
    };
    let mut found = Vec::new();
    let mut add = |bpm: f32, whole: f32, cut: bool, uneven: bool| {
        let beat = 60.0 / bpm;
        let mut clues = [0f32; CLUES];
        clues[0] = whole;
        clues[1] = cut as u8 as f32;
        clues[2] = uneven as u8 as f32;
        for (clue, beats) in clues[3..8].iter_mut().zip([0.5, 1.0, 2.0, 4.0, 8.0]) {
            *clue = at_lag(beat * beats);
        }
        let busy = (onsets as f32 * beat / active.max(0.1)).max(0.05).log2();
        clues[8] = busy;
        clues[9] = busy * busy;
        // Between two of the tempos, both count for a part.
        let above = TEMPOS.iter().position(|t| *t >= bpm).unwrap_or(TEMPOS.len() - 1);
        let below = above.saturating_sub(1);
        let part = if above == below { 1.0 } else { ((bpm / TEMPOS[below]).log2() / (TEMPOS[above] / TEMPOS[below]).log2()).clamp(0.0, 1.0) };
        clues[10 + below] += 1.0 - part;
        clues[10 + above] += part;
        found.push(Candidate { bpm, clues });
    };
    for beats in [2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0, 128.0f32] {
        let bpm = beats * 60.0 / duration;
        if (55.0..=200.0).contains(&bpm) {
            // Packs nearly always use whole numbers for tempos.
            let off = (bpm - bpm.round()).abs();
            let rounded = if off < 0.12 { bpm.round() } else { bpm };
            add(rounded, (1.0 - off / 0.06).max(0.0), false, beats % 3.0 == 0.0);
        }
    }
    for bpm in 55..=200 {
        add(bpm as f32, 0.0, true, false);
    }
    found
}

/// How much each clue counts, learned by `training/open/tempofit.py` from loops with a known tempo.
const WEIGHTS: [f32; CLUES] = [
    3.72, -1.23, -2.11, // how whole the tempo is, if it is from the rhythm, if the beats come in threes
    3.32, 3.94, 3.01, 4.26, 4.03, // repeats after half a beat, 1, 2, 4 and 8 beats
    -1.51, -0.22, // onsets per beat, and squared
    -0.47, -0.49, 0.82, 1.17, 0.31, 1.62, 0.46, -0.45, -2.86, // near each of TEMPOS
];
/// The same for having no tempo at all.
const NONE: f32 = 1.18;

/// The likeliest tempo and the chance that it's right.
fn choose(candidates: &[Candidate]) -> Option<(f32, f32)> {
    let scores: Vec<f32> = candidates.iter().map(|c| c.clues.iter().zip(&WEIGHTS).map(|(a, b)| a * b).sum()).collect();
    let (best, top) = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    let bpm = candidates[best].bpm;
    let total: f32 = scores.iter().map(|s| (s - top).exp()).sum::<f32>() + (NONE - top).exp();
    // Nearly the same tempo is the same answer.
    let near = candidates.iter().zip(&scores).filter(|(c, _)| (c.bpm / bpm - 1.0).abs() < 0.015);
    Some((bpm, near.map(|(_, s)| (s - top).exp()).sum::<f32>() / total))
}

fn tempo(strength: &[f32], hop: f32, duration: f32, onsets: usize) -> (f32, Option<(f32, f32)>, Vec<Candidate>) {
    let repeats = repeats(strength, hop);
    let at_lag = |seconds: f32| {
        let whole = (seconds / hop) as usize;
        (whole.saturating_sub(1)..=whole + 2).map(|lag| if lag == 0 { 0.0 } else { repeats.get(lag).copied().unwrap_or(0.0) }).fold(0f32, f32::max)
    };
    let periodicity = (1..40).map(|i| at_lag(0.1 + i as f32 * 0.02)).fold(0f32, f32::max).min(1.0);
    if duration < 1.0 || onsets < 2 {
        return (periodicity, None, Vec::new());
    }
    let candidates = candidates(&repeats, hop, duration, strength.len() as f32 * hop, onsets);
    (periodicity, choose(&candidates), candidates)
}
