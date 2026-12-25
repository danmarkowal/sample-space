//! Plays one sample at a time, straight away. Starting another fades the current one out over a few
//! milliseconds, so sweeping over the map doesn't click.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream};
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};

use super::decode;

/// Longer files are only played this far. Decoding all of a long recording would delay its start.
const MAX_SECONDS: f64 = 45.0;
const FADE_SECONDS: f32 = 0.006;

struct Clip {
    left: Vec<f32>,
    right: Vec<f32>,
    rate: f32,
    /// Seconds of the whole file, which the reported position relates to.
    duration: f32,
    gain: f32,
    ticket: u64,
}

struct Request {
    path: PathBuf,
    gain: f32,
    ticket: u64,
}

/// What the audio thread and the interface tell each other without waiting.
#[derive(Default)]
struct Shared {
    volume: AtomicU32,
    /// Position in the file, 0 to 1, as bits. Negative when nothing plays.
    position: AtomicU32,
    /// The ticket of the latest request. Older clips are out of date.
    ticket: AtomicU64,
    /// The ticket of the clip that's playing or was last played.
    playing: AtomicU64,
    stop: AtomicBool,
    broken: AtomicBool,
    failed: AtomicU64,
}

pub struct Player {
    requests: Sender<Request>,
    clips: Receiver<Box<Clip>>,
    shared: Arc<Shared>,
    /// `None` until something is played, and after the device went away.
    stream: Option<Stream>,
}

impl Player {
    pub fn new() -> Self {
        let (requests, queue) = unbounded::<Request>();
        let (ready, clips) = bounded(4);
        let shared = Arc::new(Shared::default());
        shared.volume.store(1f32.to_bits(), Ordering::Relaxed);
        shared.position.store((-1f32).to_bits(), Ordering::Relaxed);
        let state = shared.clone();
        thread::Builder::new()
            .name("decoder".into())
            .spawn(move || {
                while let Ok(mut request) = queue.recv() {
                    // Sweeping over the map asks for more than anyone can hear.
                    while let Ok(newer) = queue.try_recv() {
                        request = newer;
                    }
                    match load(&request) {
                        Some(clip) => {
                            if clip.ticket == state.ticket.load(Ordering::Relaxed) {
                                let _ = ready.send_timeout(Box::new(clip), std::time::Duration::from_millis(200));
                            }
                        }
                        None => state.failed.store(request.ticket, Ordering::Relaxed),
                    }
                }
            })
            .expect("threads can be started");
        Self { requests, clips, shared, stream: None }
    }

    /// Starts playing the file from the beginning. Fails if there's no way to play audio.
    pub fn play(&mut self, path: &Path, gain: f32) -> Result<(), String> {
        if self.shared.broken.swap(false, Ordering::Relaxed) {
            self.stream = None;
        }
        if self.stream.is_none() {
            self.stream = Some(open(self.clips.clone(), self.shared.clone())?);
        }
        let ticket = self.shared.ticket.fetch_add(1, Ordering::Relaxed) + 1;
        self.shared.stop.store(false, Ordering::Relaxed);
        let _ = self.requests.send(Request { path: path.to_owned(), gain, ticket });
        Ok(())
    }

    pub fn stop(&mut self) {
        self.shared.ticket.fetch_add(1, Ordering::Relaxed);
        self.shared.stop.store(true, Ordering::Relaxed);
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared.volume.store(volume.to_bits(), Ordering::Relaxed);
    }

    /// How far into the file the playback is, 0 to 1, while something plays.
    pub fn position(&self) -> Option<f32> {
        let position = f32::from_bits(self.shared.position.load(Ordering::Relaxed));
        let current = self.shared.playing.load(Ordering::Relaxed) == self.shared.ticket.load(Ordering::Relaxed);
        (current && position >= 0.0).then_some(position)
    }

    /// Whether the last request is still being loaded.
    pub fn is_loading(&self) -> bool {
        let ticket = self.shared.ticket.load(Ordering::Relaxed);
        self.stream.is_some()
            && !self.shared.stop.load(Ordering::Relaxed)
            && self.shared.playing.load(Ordering::Relaxed) != ticket
            && self.shared.failed.load(Ordering::Relaxed) != ticket
    }

    /// Whether the last file asked for couldn't be played. Says so once.
    pub fn take_failure(&self) -> bool {
        let ticket = self.shared.ticket.load(Ordering::Relaxed);
        ticket > 0 && self.shared.failed.compare_exchange(ticket, u64::MAX, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    }
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

fn load(request: &Request) -> Option<Clip> {
    let mut audio = decode::decode(&request.path, Some(MAX_SECONDS)).ok()?;
    let duration = audio.duration() as f32;
    let left = std::mem::take(&mut audio.channels[0]);
    let right = if audio.channels.len() > 1 { std::mem::take(&mut audio.channels[1]) } else { left.clone() };
    Some(Clip { left, right, rate: audio.sample_rate as f32, duration, gain: request.gain, ticket: request.ticket })
}

fn open(clips: Receiver<Box<Clip>>, shared: Arc<Shared>) -> Result<Stream, String> {
    let device = cpal::default_host().default_output_device().ok_or("There's no audio output")?;
    let config = device.default_output_config().map_err(|error| error.to_string())?;
    match config.sample_format() {
        SampleFormat::F32 => run::<f32>(&device, config.into(), clips, shared),
        SampleFormat::I16 => run::<i16>(&device, config.into(), clips, shared),
        SampleFormat::I32 => run::<i32>(&device, config.into(), clips, shared),
        SampleFormat::U16 => run::<u16>(&device, config.into(), clips, shared),
        other => Err(format!("The audio output uses an unsupported format ({other})")),
    }
}

struct Voice {
    clip: Box<Clip>,
    /// In frames of the clip.
    at: f64,
    level: f32,
}

fn run<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    clips: Receiver<Box<Clip>>,
    shared: Arc<Shared>,
) -> Result<Stream, String> {
    let mut mixer = Mixer::new(clips, shared.clone(), config.sample_rate as f32, config.channels.max(1) as usize)?;
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| mixer.fill(data),
            move |_| shared.broken.store(true, Ordering::Relaxed),
            None,
        )
        .map_err(|error| error.to_string())?;
    stream.play().map_err(|error| error.to_string())?;
    Ok(stream)
}

/// What runs on the audio thread. It never waits, and never allocates or frees memory.
struct Mixer {
    clips: Receiver<Box<Clip>>,
    shared: Arc<Shared>,
    rate: f32,
    channels: usize,
    current: Option<Voice>,
    /// The one before, while it fades out.
    leaving: Option<Voice>,
    volume: f32,
    /// Freeing memory can block, so finished clips are thrown away on a thread of their own.
    bin: Sender<Box<Clip>>,
}

impl Mixer {
    fn new(clips: Receiver<Box<Clip>>, shared: Arc<Shared>, rate: f32, channels: usize) -> Result<Self, String> {
        let (bin, garbage) = bounded::<Box<Clip>>(32);
        thread::Builder::new().name("clip bin".into()).spawn(move || garbage.iter().for_each(drop)).map_err(|e| e.to_string())?;
        // Starting at the right volume keeps the attack of the first sample whole.
        let volume = f32::from_bits(shared.volume.load(Ordering::Relaxed));
        Ok(Self { clips, shared, rate, channels, current: None, leaving: None, volume, bin })
    }

    fn discard(&self, voice: Option<Voice>) {
        if let Some(voice) = voice {
            let _ = self.bin.try_send(voice.clip);
        }
    }

    fn fill<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T]) {
        while let Ok(clip) = self.clips.try_recv() {
            let voice = Voice { clip, at: 0.0, level: 1.0 };
            if voice.clip.ticket != self.shared.ticket.load(Ordering::Relaxed) {
                self.discard(Some(voice));
                continue;
            }
            self.shared.playing.store(voice.clip.ticket, Ordering::Relaxed);
            let before = self.leaving.take();
            self.discard(before);
            self.leaving = self.current.replace(voice);
        }
        if self.shared.stop.load(Ordering::Relaxed) && self.current.is_some() {
            let before = self.leaving.take();
            self.discard(before);
            self.leaving = self.current.take();
        }
        let fade = 1.0 / (FADE_SECONDS * self.rate);
        let wanted = f32::from_bits(self.shared.volume.load(Ordering::Relaxed));
        for frame in data.chunks_mut(self.channels) {
            self.volume += (wanted - self.volume) * 0.002;
            if let Some(leaving) = &mut self.leaving {
                leaving.level -= fade;
            }
            let (mut left, mut right) = (0f32, 0f32);
            for slot in 0..2 {
                let voice = if slot == 0 { &mut self.current } else { &mut self.leaving };
                let Some(playing) = voice else {
                    continue;
                };
                match next(playing, self.rate) {
                    Some((l, r)) if playing.level > 0.0 => {
                        left += l * playing.level;
                        right += r * playing.level;
                    }
                    _ => {
                        let done = voice.take();
                        self.discard(done);
                    }
                }
            }
            let (left, right) = (left * self.volume, right * self.volume);
            if self.channels == 1 {
                frame[0] = T::from_sample((0.5 * (left + right)).clamp(-1.0, 1.0));
            } else {
                for (channel, slot) in frame.iter_mut().enumerate() {
                    let value = [left, right].get(channel).copied().unwrap_or(0.0);
                    *slot = T::from_sample(value.clamp(-1.0, 1.0));
                }
            }
        }
        let position = self.current.as_ref().map_or(-1.0, |v| (v.at as f32 / v.clip.rate / v.clip.duration.max(1e-3)).min(1.0));
        self.shared.position.store(position.to_bits(), Ordering::Relaxed);
    }
}

/// The next frame at the output's sample rate, interpolated with a cubic through four samples.
fn next(voice: &mut Voice, rate: f32) -> Option<(f32, f32)> {
    let clip = &voice.clip;
    let at = voice.at as usize;
    if at >= clip.left.len() {
        return None;
    }
    let t = voice.at.fract() as f32;
    let read = |channel: &[f32]| {
        let sample = |offset: isize| at.checked_add_signed(offset).and_then(|i| channel.get(i)).copied().unwrap_or(0.0);
        let (a, b, c, d) = (sample(-1), sample(0), sample(1), sample(2));
        let slope_b = 0.5 * (c - a);
        let slope_c = 0.5 * (d - b);
        let e = b - c;
        b + t * (slope_b + t * (-3.0 * e - 2.0 * slope_b - slope_c + t * (2.0 * e + slope_b + slope_c)))
    };
    let frame = (read(&clip.left) * clip.gain, read(&clip.right) * clip.gain);
    voice.at += (clip.rate / rate) as f64;
    Some(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    struct Rig {
        mixer: Mixer,
        clips: Sender<Box<Clip>>,
        shared: Arc<Shared>,
    }

    fn rig(volume: f32) -> Rig {
        let shared = Arc::new(Shared::default());
        shared.volume.store(volume.to_bits(), Ordering::Relaxed);
        let (clips, queue) = bounded(4);
        Rig { mixer: Mixer::new(queue, shared.clone(), RATE, 2).unwrap(), clips, shared }
    }

    impl Rig {
        /// A sine on the left, and silence on the right.
        fn play(&mut self, pitch: f32, rate: f32, seconds: f32, gain: f32) {
            let left: Vec<f32> =
                (0..(rate * seconds) as usize).map(|i| (std::f32::consts::TAU * pitch * i as f32 / rate).sin() * 0.5).collect();
            let ticket = self.shared.ticket.fetch_add(1, Ordering::Relaxed) + 1;
            let right = vec![0.0; left.len()];
            assert!(self.clips.try_send(Box::new(Clip { left, right, rate, duration: seconds, gain, ticket })).is_ok());
        }

        fn listen(&mut self, seconds: f32) -> (Vec<f32>, Vec<f32>) {
            let mut out = Vec::new();
            // In small blocks, like a device asks for them.
            for _ in 0..(seconds * RATE / 256.0) as usize {
                let mut block = [0f32; 512];
                self.mixer.fill(&mut block);
                out.extend(block);
            }
            (out.iter().step_by(2).copied().collect(), out.iter().skip(1).step_by(2).copied().collect())
        }
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |peak, v| peak.max(v.abs()))
    }

    #[test]
    fn plays_at_the_right_pitch_level_and_length() {
        let mut rig = rig(0.5);
        rig.play(440.0, 44_100.0, 0.5, 1.2);
        let (left, right) = rig.listen(1.0);
        let rises = left.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((219..=221).contains(&rises), "{rises} periods of 440 Hz in half a second");
        assert!((peak(&left) - 0.5 * 0.5 * 1.2).abs() < 0.005, "volume and gain apply: {}", peak(&left));
        assert!(peak(&left[..60]) > 0.25, "the attack isn't faded in");
        assert_eq!(peak(&right), 0.0);
        assert_eq!(peak(&left[(0.51 * RATE) as usize..]), 0.0, "it ends when the file does");
    }

    #[test]
    fn switching_and_stopping_doesnt_click() {
        let mut rig = rig(1.0);
        rig.play(200.0, RATE, 2.0, 1.0);
        let mut heard = rig.listen(0.1013).0;
        rig.play(200.0, RATE, 2.0, 1.0);
        heard.extend(rig.listen(0.1).0);
        rig.shared.stop.store(true, Ordering::Relaxed);
        let after = rig.listen(0.1).0;
        heard.extend(&after);
        // The steepest step of the two sines together.
        let steepest = 2.0 * 0.5 * std::f32::consts::TAU * 200.0 / RATE;
        let jump = heard.windows(2).fold(0f32, |j, w| j.max((w[1] - w[0]).abs()));
        assert!(jump < steepest * 1.1, "a jump of {jump}");
        assert_eq!(peak(&after[(0.02 * RATE) as usize..]), 0.0, "stopping stops");
    }

    #[test]
    fn only_the_latest_request_is_heard() {
        let mut rig = rig(1.0);
        rig.play(200.0, RATE, 1.0, 1.0);
        rig.play(200.0, RATE, 1.0, 0.1);
        let (left, _) = rig.listen(0.5);
        assert!(peak(&left) < 0.06);
    }
}
