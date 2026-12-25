//! The bundled classifier: a small neural network over the feature vector. It names the type of a
//! sound, says whether it's a loop, and places it among the sounds it's like. It learned all three
//! by imitating a much bigger network; see `training/`.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::names::NameHints;
use super::taxonomy::{Form, Kind};
use crate::analysis::FEATURE_COUNT;
use crate::index::layout::Point;
use crate::index::vectors::{DIMENSIONS, Embedding};

static BYTES: &[u8] = include_bytes!("../../assets/model.bin");

/// Width of the last hidden layer.
pub const HIDDEN: usize = 128;

/// What `Model::voices` tells apart.
const VOICES: [Kind; 3] = [Kind::Vocal, Kind::Sung, Kind::Spoken];

/// A fully connected layer, weights stored row by row (one row per output).
#[derive(Clone, Serialize, Deserialize)]
pub struct Layer {
    pub inputs: usize,
    #[serde(with = "crate::halved")]
    pub weights: Vec<f32>,
    pub bias: Vec<f32>,
}

impl Layer {
    pub fn outputs(&self) -> usize {
        self.bias.len()
    }

    pub fn run(&self, input: &[f32], output: &mut Vec<f32>) {
        output.clear();
        output.extend(self.weights.chunks_exact(self.inputs).zip(&self.bias).map(|(row, bias)| dot(row, input) + bias));
    }
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    // Eight running sums let the compiler vectorise this.
    let mut sums = [0f32; 8];
    let (a_chunks, b_chunks) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = a_chunks.remainder().iter().zip(b_chunks.remainder()).map(|(x, y)| x * y).sum();
    for (x, y) in a_chunks.zip(b_chunks) {
        for i in 0..8 {
            sums[i] += x[i] * y[i];
        }
    }
    sums.iter().sum::<f32>() + rest
}

/// Rectifier with a small slope below zero, so no unit can die during training.
pub fn activate(values: &mut [f32]) {
    values.iter_mut().for_each(|v| {
        if *v < 0.0 {
            *v *= 0.05;
        }
    });
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Model {
    pub mean: Vec<f32>,
    /// One over the standard deviation.
    pub scale: Vec<f32>,
    pub first: Layer,
    pub second: Layer,
    pub kinds: Layer,
    pub form: Layer,
    /// Splits voices into plain, sung and spoken ones, straight from the features.
    pub voices: [Layer; 2],
    /// What each output of `kinds` stands for, by its key.
    pub classes: Vec<String>,
    /// From the hidden layer to the embedding similarity is measured in.
    pub embed: Layer,
    /// Guesses where a sound belongs on the map, so new samples show up in the right place before
    /// the layout has been worked out.
    pub place: [Layer; 2],
}

pub struct Prediction {
    /// A probability for every [`Kind`], zero for those the model doesn't know.
    pub kinds: [f32; Kind::COUNT],
    pub loop_chance: f32,
    pub hidden: Vec<f32>,
    pub embedding: Embedding,
    pub place: Point,
}

impl Model {
    /// The one that comes with the app.
    pub fn bundled() -> &'static Model {
        static MODEL: OnceLock<Model> = OnceLock::new();
        MODEL.get_or_init(|| postcard::from_bytes(BYTES).expect("the bundled model is valid"))
    }

    /// Differs between models, so that maps an earlier one made can be told apart.
    pub fn mark() -> u64 {
        BYTES.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ *byte as u64).wrapping_mul(0x0000_0100_0000_01b3))
    }

    pub fn standardize(&self, features: &[f32]) -> Vec<f32> {
        debug_assert_eq!(features.len(), FEATURE_COUNT);
        features.iter().zip(&self.mean).zip(&self.scale).map(|((x, m), s)| ((x - m) * s).clamp(-5.0, 5.0)).collect()
    }

    pub fn locate(&self, hidden: &[f32]) -> (Embedding, Point) {
        let mut embedding = [0f32; DIMENSIONS];
        if self.embed.weights.is_empty() {
            return (embedding, [0.0; 2]);
        }
        let (mut out, mut middle) = (Vec::new(), Vec::new());
        self.embed.run(hidden, &mut out);
        embedding.copy_from_slice(&out);
        self.place[0].run(&embedding, &mut middle);
        activate(&mut middle);
        self.place[1].run(&middle, &mut out);
        (embedding, [out[0], out[1]])
    }

    pub fn predict(&self, features: &[f32]) -> Prediction {
        let input = self.standardize(features);
        let (mut a, mut b, mut kinds, mut form) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        self.first.run(&input, &mut a);
        activate(&mut a);
        self.second.run(&a, &mut b);
        activate(&mut b);
        self.kinds.run(&b, &mut kinds);
        self.form.run(&b, &mut form);
        softmax(&mut kinds);
        softmax(&mut form);
        let mut chances = [0f32; Kind::COUNT];
        for (key, chance) in self.classes.iter().zip(&kinds) {
            if let Some(kind) = Kind::from_key(key) {
                chances[kind.index()] = *chance;
            }
        }
        self.voices[0].run(&input, &mut a);
        activate(&mut a);
        self.voices[1].run(&a, &mut kinds);
        softmax(&mut kinds);
        let voice: f32 = VOICES.iter().map(|kind| chances[kind.index()]).sum();
        for (kind, share) in VOICES.iter().zip(&kinds) {
            chances[kind.index()] = voice * share;
        }
        let (embedding, place) = self.locate(&b);
        Prediction { kinds: chances, loop_chance: form[1], hidden: b, embedding, place }
    }
}

pub fn softmax(values: &mut [f32]) {
    let top = values.iter().fold(f32::MIN, |m, v| m.max(*v));
    values.iter_mut().for_each(|v| *v = (*v - top).exp());
    let total: f32 = values.iter().sum();
    values.iter_mut().for_each(|v| *v /= total);
}

/// What a sample is taken for, from its audio and its name together.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub kind: Kind,
    /// 0 to 1.
    pub confidence: f32,
    /// Whether the name made a difference.
    pub named: bool,
    pub form: Form,
}

/// How much a name counts, as the logarithm of the odds. With a file and its folder in agreement
/// (a support of 1.5) the audio needs to be about 90 times as sure of something else.
const NAME_TRUST: f32 = 3.0;
/// Between types of one family a name counts for more. Whether a loop is a break or a hat is open
/// can be a matter of convention, and the people who named it knew.
const SIBLING_TRUST: f32 = 6.0;

/// The types a name is trusted to choose between: a break, a top loop and a fill are all drum loops.
fn family(kind: Kind) -> Kind {
    kind.parent().filter(|parent| *parent != Kind::Drums).unwrap_or(kind)
}

/// Weighs the names against what the model heard. Neither has the last word: a clear sound
/// overrules a misleading name, and a clear name settles a close call.
pub fn decide(prediction: &Prediction, hints: &NameHints, duration: f32) -> Verdict {
    let form = hints.form.unwrap_or(if prediction.loop_chance > 0.5 && duration > 0.8 { Form::Loop } else { Form::OneShot });
    let support = hints.support();
    let mut families = [0f32; Kind::COUNT];
    for kind in Kind::ALL.iter().filter(|kind| prediction.kinds[kind.index()] > 0.0) {
        let slot = &mut families[family(*kind).index()];
        *slot = slot.max(support[kind.index()]);
    }
    let mut chances = [0f32; Kind::COUNT];
    for kind in Kind::ALL {
        let heard = prediction.kinds[kind.index()];
        if heard > 0.0 {
            let shared = families[family(*kind).index()];
            chances[kind.index()] = heard.max(1e-6) * (NAME_TRUST * shared - SIBLING_TRUST * (shared - support[kind.index()])).exp();
        }
    }
    let total: f32 = chances.iter().sum::<f32>().max(1e-9);
    chances.iter_mut().for_each(|c| *c /= total);

    let within = |kind: Kind| -> f32 { Kind::ALL.iter().filter(|k| k.is_within(kind)).map(|k| chances[k.index()]).sum() };
    let top = |chances: &[f32; Kind::COUNT]| {
        Kind::ALL.iter().fold((Kind::Effect, 0f32), |best, k| if chances[k.index()] > best.1 { (*k, chances[k.index()]) } else { best }).0
    };
    let best = top(&chances);
    // When it could be one of several of a family, settle for the family.
    let mut kind = best;
    while within(kind) < 0.5
        && let Some(parent) = kind.parent().filter(|parent| *parent != Kind::Drums)
    {
        kind = parent;
    }
    Verdict { kind, confidence: within(kind), named: top(&prediction.kinds) != best, form }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::classify::names;

    /// The verdict on a file the model is `sure` is of a type.
    fn verdict(path: &str, heard: Kind, sure: f32, duration: f32) -> Verdict {
        let known: Vec<Kind> = Model::bundled().classes.iter().filter_map(|key| Kind::from_key(key)).collect();
        let mut kinds = [0f32; Kind::COUNT];
        known.iter().for_each(|kind| kinds[kind.index()] = (1.0 - sure) / (known.len() - 1) as f32);
        kinds[heard.index()] = sure;
        let prediction = Prediction { kinds, loop_chance: 0.5, hidden: vec![], embedding: [0.0; DIMENSIONS], place: [0.0; 2] };
        decide(&prediction, &names::read(Path::new(path), Path::new("/packs")), duration)
    }

    #[test]
    fn a_clear_sound_overrules_a_misleading_name() {
        let vocal = verdict("/packs/Maker/Meadow/Meadow Phrase Wet 1 - Break The Silence - 90 BPM.wav", Kind::Vocal, 0.9, 5.3);
        assert_eq!(vocal.kind, Kind::Vocal);
    }

    #[test]
    fn a_clear_name_settles_a_close_call() {
        let breakbeat = verdict("/packs/Old Records/Breaks/Some Band - It's a Long Way.wav", Kind::Break, 0.5, 5.0);
        assert_eq!(breakbeat.kind, Kind::Break);
        let ride = verdict("/packs/Old Records/Breaks/Some Band - Ride Away Ride.wav", Kind::Break, 0.5, 5.0);
        assert_eq!(ride.kind, Kind::Break);
        let kick = verdict("/packs/Maker/XYZ1 Kicks/XYZ1 Kick 01.wav", Kind::Percussion, 0.6, 0.3);
        assert!(kick.kind == Kind::Kick && kick.named);
    }

    #[test]
    fn the_model_fits_the_analysis() {
        let model = Model::bundled();
        assert_eq!((model.mean.len(), model.first.inputs), (FEATURE_COUNT, FEATURE_COUNT));
        assert_eq!((model.second.outputs(), model.embed.outputs()), (HIDDEN, DIMENSIONS));
        assert_eq!((model.voices[0].inputs, model.voices[1].outputs()), (FEATURE_COUNT, VOICES.len()));
        assert!(model.classes.iter().all(|key| Kind::from_key(key).is_some()), "a type was renamed: train it again");
    }
}
