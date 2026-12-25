//! Decodes the start of an audio file (or all of it) to planar `f32`.

use std::fmt;
use std::fs::File;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// File extensions the scanner picks up.
pub const EXTENSIONS: [&str; 10] = ["wav", "wave", "aif", "aiff", "aifc", "flac", "mp3", "ogg", "m4a", "caf"];

/// A file with more channels than this is folded down to its first two.
const MAX_CHANNELS: usize = 2;

pub struct Decoded {
    /// One or two channels of equal length.
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: u32,
    /// Channels in the file, which can be more than were kept.
    pub source_channels: u16,
    /// Length of the whole file, even if only its start was decoded.
    pub total_frames: u64,
}

impl Decoded {
    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn duration(&self) -> f64 {
        self.total_frames as f64 / self.sample_rate as f64
    }

    /// The channels averaged. Falls back to the first one when they (nearly) cancel out.
    pub fn mono(&self) -> Vec<f32> {
        let first = &self.channels[0];
        let Some(second) = self.channels.get(1) else {
            return first.clone();
        };
        let mono: Vec<f32> = first.iter().zip(second).map(|(l, r)| 0.5 * (l + r)).collect();
        let energy = |x: &[f32]| x.iter().map(|s| s * s).sum::<f32>();
        if energy(&mono) < 0.02 * energy(first) { first.clone() } else { mono }
    }
}

#[derive(Debug)]
pub enum DecodeError {
    Io(std::io::Error),
    Unsupported(String),
    Empty,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::Io(error) => write!(f, "couldn't read the file: {error}"),
            DecodeError::Unsupported(reason) => write!(f, "couldn't decode the file: {reason}"),
            DecodeError::Empty => write!(f, "the file has no audio in it"),
        }
    }
}

impl std::error::Error for DecodeError {}

impl From<Error> for DecodeError {
    fn from(error: Error) -> Self {
        match error {
            Error::IoError(error) => DecodeError::Io(error),
            other => DecodeError::Unsupported(other.to_string()),
        }
    }
}

/// Decodes up to `max_seconds` from the start of the file, or everything.
pub fn decode(path: &Path, max_seconds: Option<f64>) -> Result<Decoded, DecodeError> {
    let file = File::open(path).map_err(DecodeError::Io)?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    let mut format =
        symphonia::default::get_probe().probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| DecodeError::Unsupported("no audio track".into()))?;
    let track_id = track.id;
    let known_frames = track.num_frames;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(|| DecodeError::Unsupported("unknown codec".into()))?;
    let mut decoder = symphonia::default::get_codecs().make_audio_decoder(params, &AudioDecoderOptions::default())?;

    let mut channels: Vec<Vec<f32>> = Vec::new();
    let mut sample_rate = 0;
    let mut source_channels = 0;
    let mut limit = usize::MAX;
    let mut seen: u64 = 0;
    let mut scratch: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            // Truncated files are common in old sample packs. Keep what there is.
            Err(_) if seen > 0 => break,
            Err(error) => return Err(error.into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        let buffer = match decoder.decode(&packet) {
            Ok(buffer) => buffer,
            Err(Error::DecodeError(_)) => continue,
            Err(_) if seen > 0 => break,
            Err(error) => return Err(error.into()),
        };
        let count = buffer.num_planes();
        if count == 0 || buffer.frames() == 0 {
            continue;
        }
        if channels.is_empty() {
            sample_rate = buffer.spec().rate();
            if sample_rate == 0 {
                return Err(DecodeError::Unsupported("no sample rate".into()));
            }
            source_channels = count as u16;
            channels = vec![Vec::new(); count.min(MAX_CHANNELS)];
            if let Some(seconds) = max_seconds {
                limit = (seconds * sample_rate as f64) as usize;
            }
            let expected = known_frames.map_or(0, |frames| frames as usize).min(limit).min(1 << 26);
            channels.iter_mut().for_each(|channel| channel.reserve(expected));
        }
        seen += buffer.frames() as u64;
        let have = channels[0].len();
        if have < limit && count == source_channels as usize {
            scratch.resize(buffer.samples_interleaved(), 0.0);
            buffer.copy_to_slice_interleaved(&mut scratch[..]);
            let take = buffer.frames().min(limit - have);
            for (index, channel) in channels.iter_mut().enumerate() {
                // Some float files hold NaNs, which would spread through everything downstream.
                channel.extend(
                    scratch.iter().skip(index).step_by(count).take(take).map(|s| if s.is_finite() { *s } else { 0.0 }),
                );
            }
        }
        if channels[0].len() >= limit && known_frames.is_some() {
            break;
        }
    }
    if channels.first().is_none_or(|channel| channel.is_empty()) {
        return Err(DecodeError::Empty);
    }
    let total_frames = known_frames.unwrap_or(seen).max(channels[0].len() as u64);
    // A header can claim more than the file holds.
    let total_frames = if channels[0].len() < limit { channels[0].len() as u64 } else { total_frames };
    Ok(Decoded { channels, sample_rate, source_channels, total_frames })
}
