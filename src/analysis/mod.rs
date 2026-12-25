//! Turns a decoded sound into numbers: descriptors people can read (pitch, key, brightness…) and
//! the feature vector the classifier and the similarity search work with.

pub mod features;
pub mod key;
pub mod pitch;
pub mod spectrum;
pub mod tempo;
pub mod texture;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::audio::decode::{self, DecodeError, Decoded};
use key::Key;
pub use features::FEATURE_COUNT;

/// Bump this when the analysis changes, so that libraries indexed earlier are analysed again.
pub const ANALYSIS_VERSION: u32 = 3;

/// Only the start of long files is analysed. It's plenty to tell what they are, and keeps field
/// recordings and full tracks from slowing a scan down.
pub const MAX_ANALYSIS_SECONDS: f64 = 12.0;

/// Columns in the waveform thumbnail.
pub const WAVE_COLUMNS: usize = 160;

/// Everything about a sound that's shown, filtered by or plotted.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Descriptors {
    /// Seconds, of the whole file.
    pub duration: f32,
    /// Seconds until the sound has died away, within the analysed part.
    pub active: f32,
    pub sample_rate: u32,
    pub channels: u16,
    /// RMS of the loudest part, in dBFS.
    pub loudness: f32,
    /// Spectral centroid in Hz.
    pub brightness: f32,
    /// 0 (pure tone) to 1 (white noise).
    pub noisiness: f32,
    /// 0 to 1: how much of the sound is made of steady partials.
    pub tonality: f32,
    /// Fundamental as a (fractional) MIDI note, if one stands out.
    pub pitch: Option<f32>,
    pub pitch_confidence: f32,
    pub key: Option<Key>,
    pub key_confidence: f32,
    /// 0 to 1: share of the pitched energy outside the best fitting scale.
    pub chromatic: f32,
    /// Seconds from the onset to the loudest point.
    pub attack: f32,
    /// How far the first 50 ms stand out from the rest, in dB.
    pub punch: f32,
    pub onsets: u16,
    /// Onsets per second.
    pub density: f32,
    pub bpm: Option<f32>,
    /// 0 to 1: how erratic the sound is, with cuts, stutters and jumps in timbre.
    pub glitch: f32,
    /// How much the timbre changes over time, 0 to 1.
    pub movement: f32,
    /// 0 (mono) to 1 (sides as loud as the middle).
    pub width: f32,
}

pub struct Analysis {
    pub descriptors: Descriptors,
    pub features: Vec<f32>,
    /// Peak level and brightness for each thumbnail column, interleaved, 0 to 255.
    pub wave: Vec<u8>,
    /// Same for files whose audio is the same, whatever their name or header.
    pub fingerprint: u64,
    /// Pitch class shares: overall, in the bass, and in the opening.
    pub chroma: [[f32; 12]; 3],
    /// The tempos it could have.
    pub tempos: Vec<tempo::Candidate>,
}

pub fn analyze_file(path: &Path) -> Result<Analysis, DecodeError> {
    analyze(&decode::decode(path, Some(MAX_ANALYSIS_SECONDS))?)
}

pub fn analyze(audio: &Decoded) -> Result<Analysis, DecodeError> {
    let mono = audio.mono();
    let rate = audio.sample_rate as f32;
    let peak = mono.iter().fold(0f32, |peak, s| peak.max(s.abs()));
    if peak < 1e-5 {
        return Err(DecodeError::Empty);
    }

    let sound = audible(&mono, rate, peak);
    let spectra = spectrum::analyze(sound, rate);
    let pitch = pitch::track(sound, rate);
    let harmony = key::analyze(&pitch.low, pitch.low_rate);
    let rhythm = tempo::analyze(&spectra, audio.duration() as f32);
    let (descriptors, features) = features::build(audio, sound, &spectra, &pitch, &harmony, &rhythm);

    Ok(Analysis {
        descriptors,
        features,
        wave: thumbnail(&mono, rate, peak),
        fingerprint: fingerprint(audio),
        chroma: [harmony.chroma, harmony.bass, harmony.opening],
        tempos: rhythm.candidates,
    })
}

/// The part between the first and last sample that's loud enough to hear.
fn audible(mono: &[f32], rate: f32, peak: f32) -> &[f32] {
    let first = mono.iter().position(|s| s.abs() > peak * 0.02).unwrap_or(0);
    let start = first.saturating_sub((rate * 0.001) as usize);
    let end = mono.iter().rposition(|s| s.abs() > peak * 0.002).map_or(mono.len(), |last| last + 1);
    &mono[start..end.max(start + 1)]
}

/// Peaks for drawing, each with how bright the sound is there (from its zero crossings).
fn thumbnail(mono: &[f32], rate: f32, peak: f32) -> Vec<u8> {
    let mut wave = Vec::with_capacity(WAVE_COLUMNS * 2);
    for column in 0..WAVE_COLUMNS {
        let from = column * mono.len() / WAVE_COLUMNS;
        let to = ((column + 1) * mono.len() / WAVE_COLUMNS).max(from + 1).min(mono.len());
        let part = &mono[from.min(to)..to];
        let level = part.iter().fold(0f32, |m, s| m.max(s.abs())) / peak;
        let crossings = part.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count() as f32;
        let hz = crossings * 0.5 * rate / part.len().max(1) as f32;
        let bright = ((hz.max(60.0) / 60.0).log2() / 7.5).clamp(0.0, 1.0);
        wave.push((level * 255.0).round() as u8);
        wave.push((bright * 255.0).round() as u8);
    }
    wave
}

/// FNV-1a over the audio at 16 bits, which survives a change of container or a rewritten header.
fn fingerprint(audio: &Decoded) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |value: u64| {
        hash ^= value;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    mix(audio.total_frames);
    mix(audio.sample_rate as u64);
    for channel in &audio.channels {
        for sample in channel.iter().take(audio.sample_rate as usize * 4) {
            mix((sample.clamp(-1.0, 1.0) * 32767.0) as i16 as u16 as u64);
        }
    }
    hash
}
