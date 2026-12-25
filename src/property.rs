//! The measurable properties that samples can be plotted, coloured and filtered by, and the
//! scales that turn them into positions.

use crate::analysis::key::{NOTE_NAMES, note_name};
use crate::library::{Sample, punchiness};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Property {
    Length,
    Pitch,
    Key,
    Tempo,
    Brightness,
    Tonality,
    Noisiness,
    Attack,
    Punch,
    Loudness,
    Density,
    Glitchiness,
    Movement,
    Width,
    Rarity,
}

impl Property {
    pub const ALL: [Property; 15] = [
        Property::Length,
        Property::Pitch,
        Property::Key,
        Property::Tempo,
        Property::Brightness,
        Property::Tonality,
        Property::Noisiness,
        Property::Attack,
        Property::Punch,
        Property::Loudness,
        Property::Density,
        Property::Glitchiness,
        Property::Movement,
        Property::Width,
        Property::Rarity,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Property::Length => "Length",
            Property::Pitch => "Pitch",
            Property::Key => "Key",
            Property::Tempo => "Tempo",
            Property::Brightness => "Brightness",
            Property::Tonality => "Tonality",
            Property::Noisiness => "Noisiness",
            Property::Attack => "Attack",
            Property::Punch => "Punch",
            Property::Loudness => "Loudness",
            Property::Density => "Busyness",
            Property::Glitchiness => "Glitchiness",
            Property::Movement => "Movement",
            Property::Width => "Stereo width",
            Property::Rarity => "Unusualness",
        }
    }

    /// In natural units. `None` when the sample doesn't have it, like the pitch of a hat.
    pub fn value(self, sample: &Sample) -> Option<f32> {
        let d = &sample.descriptors;
        Some(match self {
            Property::Length => d.duration,
            Property::Pitch => return d.pitch,
            Property::Key => return sample.key.map(|key| key.root as f32),
            Property::Tempo => return sample.bpm,
            Property::Brightness => d.brightness,
            Property::Tonality => d.tonality,
            Property::Noisiness => d.noisiness,
            Property::Attack => d.attack,
            Property::Punch => punchiness(d),
            Property::Loudness => d.loudness,
            Property::Density => d.density,
            Property::Glitchiness => d.glitch,
            Property::Movement => d.movement,
            Property::Width => d.width,
            Property::Rarity => sample.rarity,
        })
    }

    pub fn is_logarithmic(self) -> bool {
        matches!(self, Property::Length | Property::Brightness | Property::Attack)
    }

    pub fn format(self, value: f32) -> String {
        match self {
            Property::Length | Property::Attack if value < 0.9995 => format!("{:.0} ms", value * 1000.0),
            Property::Length | Property::Attack if value < 60.0 => format!("{} s", trimmed(value, 1)),
            Property::Length | Property::Attack => format!("{:.0}:{:02.0}", (value / 60.0).floor(), (value % 60.0).floor()),
            Property::Pitch => note_name(value),
            Property::Key => NOTE_NAMES[(value.round() as usize).min(11)].to_owned(),
            Property::Tempo => format!("{:.0} BPM", value),
            Property::Brightness if value < 1000.0 => format!("{:.0} Hz", value),
            Property::Brightness => format!("{} kHz", trimmed(value / 1000.0, 1)),
            Property::Loudness | Property::Punch => format!("{:.0} dB", value),
            Property::Density => format!("{}/s", trimmed(value, 1)),
            _ => format!("{:.0}%", value * 100.0),
        }
    }

    /// Round values worth a label on an axis.
    fn ticks(self) -> Vec<f32> {
        match self {
            Property::Length => vec![0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 300.0],
            Property::Attack => vec![0.005, 0.01, 0.05, 0.1, 0.5, 1.0, 5.0],
            Property::Pitch => (1..10).map(|octave| octave as f32 * 12.0 + 12.0).collect(),
            Property::Key => (0..12).map(|n| n as f32).collect(),
            Property::Tempo => vec![80.0, 100.0, 120.0, 128.0, 140.0, 150.0, 160.0, 174.0],
            Property::Brightness => vec![50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0, 15_000.0],
            Property::Loudness | Property::Punch => (-12..5).map(|n| n as f32 * 6.0).collect(),
            Property::Density => vec![1.0, 2.0, 4.0, 8.0, 16.0],
            _ => vec![0.0, 0.1, 0.25, 0.5, 0.75, 1.0],
        }
    }

    fn warp(self, value: f32) -> f32 {
        if self.is_logarithmic() { value.max(1e-3).ln() } else { value }
    }
}

fn trimmed(value: f32, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_owned() } else { text }
}

/// Maps a property to 0..1. Most properties bunch up around typical values, so the scale is halfway
/// between even steps in value and even numbers of samples: crowded stretches get more room, and
/// the labels move with them.
pub struct Scale {
    property: Property,
    /// (warped value, position), both increasing.
    knots: Vec<(f32, f32)>,
}

impl Scale {
    pub fn new(property: Property, values: impl Iterator<Item = f32>) -> Self {
        if property == Property::Key {
            return Self { property, knots: vec![(-0.5, 0.0), (11.5, 1.0)] };
        }
        let mut values: Vec<f32> = values.map(|v| property.warp(v)).collect();
        values.sort_unstable_by(f32::total_cmp);
        let (Some(&low), Some(&high)) = (values.first(), values.last()) else {
            return Self { property, knots: vec![(0.0, 0.0), (1.0, 1.0)] };
        };
        if high - low < 1e-6 {
            return Self { property, knots: vec![(low - 0.5, 0.0), (low + 0.5, 1.0)] };
        }
        // Leave the few most extreme values out of the even part, so they don't squash the rest.
        let at = |q: f32| values[((values.len() - 1) as f32 * q) as usize];
        let (inner_low, inner_high) = (at(0.005), at(0.995).max(at(0.005) + (high - low) * 1e-3));
        const STEPS: usize = 32;
        let mut knots: Vec<(f32, f32)> = Vec::with_capacity(STEPS + 1);
        for i in 0..=STEPS {
            let q = i as f32 / STEPS as f32;
            let value = at(q);
            let even = ((value - inner_low) / (inner_high - inner_low)).clamp(0.0, 1.0);
            let position = 0.5 * even + 0.5 * q;
            match knots.last_mut() {
                // Many samples with the same value: one knot in the middle of their stretch.
                Some(last) if value - last.0 < 1e-6 => last.1 = 0.5 * (last.1 + position),
                _ => knots.push((value, position)),
            }
        }
        if knots.len() < 2 {
            knots = vec![(low, 0.0), (high, 1.0)];
        }
        Self { property, knots }
    }

    pub fn position(&self, value: f32) -> f32 {
        interpolate(&self.knots, self.property.warp(value), |k| k.0, |k| k.1)
    }

    /// The value at a position, the other way around.
    pub fn value(&self, position: f32) -> f32 {
        let warped = interpolate(&self.knots, position, |k| k.1, |k| k.0);
        if self.property.is_logarithmic() { warped.exp() } else { warped }
    }

    pub fn range(&self) -> (f32, f32) {
        let unwarp = |v: f32| if self.property.is_logarithmic() { v.exp() } else { v };
        (unwarp(self.knots[0].0), unwarp(self.knots[self.knots.len() - 1].0))
    }

    /// Positions and labels for the axis.
    pub fn ticks(&self) -> Vec<(f32, String)> {
        let (low, high) = self.range();
        self.property
            .ticks()
            .into_iter()
            .filter(|v| *v >= low && *v <= high)
            .map(|v| (self.position(v), self.property.format(v)))
            .collect()
    }
}

fn interpolate(knots: &[(f32, f32)], x: f32, from: impl Fn(&(f32, f32)) -> f32, to: impl Fn(&(f32, f32)) -> f32) -> f32 {
    let after = knots.partition_point(|k| from(k) < x);
    if after == 0 {
        return to(&knots[0]);
    }
    let Some(b) = knots.get(after) else {
        return to(&knots[knots.len() - 1]);
    };
    let a = &knots[after - 1];
    let t = (x - from(a)) / (from(b) - from(a)).max(1e-9);
    to(a) + (to(b) - to(a)) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_go_both_ways_and_keep_the_order() {
        // Mostly short sounds, and a few long ones.
        let lengths: Vec<f32> = (0..1000).map(|i| if i < 900 { 0.1 + i as f32 * 0.0005 } else { 1.0 + (i - 900) as f32 * 0.2 }).collect();
        let scale = Scale::new(Property::Length, lengths.iter().copied());
        for pair in lengths.windows(2) {
            assert!(scale.position(pair[0]) <= scale.position(pair[1]) + 1e-5);
        }
        for value in [0.12, 0.3, 0.5, 4.0, 15.0] {
            assert!((scale.value(scale.position(value)) / value - 1.0).abs() < 0.02, "{value}");
        }
        assert!(scale.position(0.55) > 0.55, "the crowded part gets most of the room");
        assert!(scale.ticks().windows(2).all(|t| t[0].0 < t[1].0));
    }

    #[test]
    fn odd_inputs_dont_break_scales() {
        for values in [vec![], vec![3.0], vec![2.0; 50]] {
            let scale = Scale::new(Property::Brightness, values.into_iter());
            assert!((0.0..=1.0).contains(&scale.position(2.0)));
        }
    }

    #[test]
    fn values_read_well() {
        assert_eq!(Property::Length.format(0.25), "250 ms");
        assert_eq!(Property::Length.format(2.0), "2 s");
        assert_eq!(Property::Length.format(125.0), "2:05");
        assert_eq!(Property::Pitch.format(36.0), "C2");
        assert_eq!(Property::Brightness.format(5000.0), "5 kHz");
    }
}
