//! The samples in memory, with everything derived from the analysis.

pub mod service;
pub mod store;
mod watch;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;

use crate::analysis::Descriptors;
use crate::analysis::key::{CERTAIN_ENOUGH, Key};
use crate::classify::model::{self, Model, Verdict};
use crate::classify::names;
use crate::classify::{by_ear, genre};
use crate::classify::taxonomy::{Form, Kind};
use crate::index::layout::Point;
use crate::index::vectors::{Embedding, VectorIndex};
use store::{Marks, Measured};

/// What a sound is like, whatever it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum Trait {
    Tonal,
    Atonal,
    Chromatic,
    Noisy,
    Glitchy,
    Evolving,
    Punchy,
    Soft,
    Bright,
    Dark,
    Wide,
    Rare,
}

impl Trait {
    pub const ALL: [Trait; 12] = [
        Trait::Tonal,
        Trait::Atonal,
        Trait::Chromatic,
        Trait::Noisy,
        Trait::Glitchy,
        Trait::Evolving,
        Trait::Punchy,
        Trait::Soft,
        Trait::Bright,
        Trait::Dark,
        Trait::Wide,
        Trait::Rare,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Trait::Tonal => "Tonal",
            Trait::Atonal => "Atonal",
            Trait::Chromatic => "Chromatic",
            Trait::Noisy => "Noisy",
            Trait::Glitchy => "Glitchy",
            Trait::Evolving => "Evolving",
            Trait::Punchy => "Punchy",
            Trait::Soft => "Soft",
            Trait::Bright => "Bright",
            Trait::Dark => "Dark",
            Trait::Wide => "Wide",
            Trait::Rare => "Unusual",
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            Trait::Tonal => "Has a clear pitch or chord",
            Trait::Atonal => "Has no pitch to speak of",
            Trait::Chromatic => "Uses notes from outside its key",
            Trait::Noisy => "Mostly noise",
            Trait::Glitchy => "Erratic, with cuts, stutters and jumps in timbre",
            Trait::Evolving => "Its timbre changes a lot over time",
            Trait::Punchy => "Hits harder than most sounds of its type",
            Trait::Soft => "Starts more gently than most sounds of its type",
            Trait::Bright => "Brighter than most sounds of its type",
            Trait::Dark => "Darker than most sounds of its type",
            Trait::Wide => "Strongly stereo",
            Trait::Rare => "Unlike nearly everything else in your library",
        }
    }

    pub fn bit(self) -> u16 {
        1 << self as u16
    }
}

pub struct Sample {
    pub path: PathBuf,
    pub name: String,
    /// `path` in lowercase, for searching.
    pub search: String,
    pub folder: u32,
    pub descriptors: Descriptors,
    pub verdict: Verdict,
    /// From the name if it says so, otherwise from the audio.
    pub key: Option<Key>,
    pub bpm: Option<f32>,
    pub wave: Vec<u8>,
    pub fingerprint: u64,
    pub marks: Marks,
    /// The genres its name and folders say, as [`genre::Genre::bit`]s.
    pub named_genres: u64,
    /// The ones it would fit, going by the packs of those genres.
    pub fitting_genres: u64,
    /// [`Trait::bit`]s.
    pub traits: u16,
    /// 0 for the most ordinary sound in the library, 1 for the most unusual.
    pub rarity: f32,
    /// Another sample has the same audio, and is shown instead.
    pub duplicate: bool,
}

impl Sample {
    pub fn kind(&self) -> Kind {
        self.marks.kind.unwrap_or(self.verdict.kind)
    }

    /// Every genre it's used in, as [`genre::Genre::bit`]s.
    pub fn genres(&self) -> u64 {
        self.named_genres | self.fitting_genres
    }

    pub fn is_loop(&self) -> bool {
        self.verdict.form == Form::Loop
    }

    pub fn has(&self, what: Trait) -> bool {
        self.traits & what.bit() != 0
    }
}

/// Where the samples are: folders with everything in them, except for the ones taken out again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roots {
    pub folders: Vec<PathBuf>,
    pub removed: Vec<PathBuf>,
}

impl Roots {
    /// The folder of the library a file belongs to: the innermost one it's in, unless it's in a
    /// removed one further in.
    pub fn of(&self, path: &Path) -> Option<&Path> {
        let innermost = |folders: &'_ [PathBuf]| {
            folders.iter().enumerate().filter(|(_, f)| path.starts_with(f)).max_by_key(|(_, f)| f.components().count()).map(|(i, _)| i)
        };
        let root = &self.folders[innermost(&self.folders)?];
        let out = innermost(&self.removed).is_some_and(|i| self.removed[i].starts_with(root));
        (!out).then_some(root)
    }

    /// Adds a folder with everything in it, also what was removed before. Returns whether that
    /// changes anything.
    pub fn add(&mut self, folder: PathBuf) -> bool {
        let before = self.clone();
        self.removed.retain(|removed| !removed.starts_with(&folder));
        if self.of(&folder).is_none() {
            // It takes the place of the ones inside it.
            self.folders.retain(|root| !root.starts_with(&folder));
            self.folders.push(folder);
        }
        *self != before
    }

    pub fn remove(&mut self, folder: &Path) {
        self.folders.retain(|root| !root.starts_with(folder));
        self.removed.retain(|removed| !removed.starts_with(folder));
        self.removed.push(folder.to_owned());
    }
}

/// A folder that holds samples, somewhere below.
#[derive(Clone, Debug)]
pub struct Folder {
    pub path: PathBuf,
    pub name: String,
    pub parent: Option<u32>,
}

/// A sample that's ready to go into the library, prepared off the UI thread.
pub struct Prepared {
    pub sample: Sample,
    pub embedding: Embedding,
    pub place: Point,
    /// The place was worked out by an earlier layout rather than guessed.
    pub settled: bool,
}

#[derive(Default)]
pub struct Library {
    pub samples: Vec<Sample>,
    pub embeddings: Vec<Embedding>,
    pub places: Vec<Point>,
    pub folders: Vec<Folder>,
    folder_ids: HashMap<PathBuf, u32>,
    pub index: Arc<VectorIndex>,
    by_path: HashMap<PathBuf, u32>,
    /// How many samples at the start of the list have been through the layout.
    pub settled: usize,
    /// The genres there are samples of, as [`genre::Genre::bit`]s.
    pub genres: u64,
    /// Goes up whenever samples are added, removed or changed.
    pub revision: u64,
}

pub fn prepare(path: &Path, root: &Path, measured: Measured, marks: Marks, place: Option<(Point, f32)>) -> Prepared {
    let model = Model::bundled();
    let prediction = model.predict(&measured.features);
    let hints = names::read(path, root);
    let descriptors = measured.descriptors;
    let verdict = model::decide(&prediction, &hints, descriptors.duration);
    let bpm = match (verdict.form, hints.bpm) {
        (_, Some(bpm)) => Some(bpm),
        (Form::Loop, None) => descriptors.bpm,
        (Form::OneShot, None) => None,
    };
    // Drums are rarely labelled with a key, and what's detected in a snare or a drum loop isn't
    // something to filter by.
    let trust_audio = match descriptors.key {
        Some(Key { mode: Some(_), .. }) => descriptors.key_confidence > CERTAIN_ENOUGH,
        _ => descriptors.key_confidence > 0.3 && descriptors.tonality > 0.25,
    };
    let key = hints.key.or(descriptors.key.filter(|_| trust_audio));
    Prepared {
        sample: Sample {
            name: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            search: path.strip_prefix(root.parent().unwrap_or(root)).unwrap_or(path).to_string_lossy().to_lowercase(),
            path: path.to_owned(),
            folder: 0,
            descriptors,
            verdict,
            key,
            bpm,
            wave: measured.wave,
            fingerprint: measured.fingerprint,
            marks,
            named_genres: genre::named(path, root),
            fitting_genres: 0,
            traits: 0,
            rarity: place.map_or(0.0, |p| p.1),
            duplicate: false,
        },
        embedding: prediction.embedding,
        place: place.map_or(prediction.place, |p| p.0),
        settled: place.is_some(),
    }
}

impl Library {
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn find(&self, path: &Path) -> Option<u32> {
        self.by_path.get(path).copied()
    }

    /// Adds samples, or replaces those whose file changed.
    pub fn add(&mut self, batch: Vec<Prepared>, roots: &[PathBuf]) {
        let whole = self.settled == self.samples.len();
        let all_settled = batch.iter().all(|p| p.settled);
        for mut prepared in batch {
            prepared.sample.folder = self.folder_of(&prepared.sample.path, roots);
            match self.by_path.get(&prepared.sample.path) {
                Some(&at) => {
                    let at = at as usize;
                    // These may have changed since the scan began.
                    prepared.sample.marks = self.samples[at].marks;
                    self.samples[at] = prepared.sample;
                    self.embeddings[at] = prepared.embedding;
                    // The index still has the old vector.
                    self.index = Arc::default();
                }
                None => {
                    self.by_path.insert(prepared.sample.path.clone(), self.samples.len() as u32);
                    self.samples.push(prepared.sample);
                    self.embeddings.push(prepared.embedding);
                    self.places.push(prepared.place);
                }
            }
        }
        if whole && all_settled {
            self.settled = self.samples.len();
        }
        self.revision += 1;
    }

    /// A sample's file is somewhere else now. Everything about its sound stays as it is; the folders
    /// have to be worked out again. Returns where it is in the list.
    pub fn move_to(&mut self, from: &Path, prepared: Prepared) -> Option<u32> {
        let at = self.by_path.remove(from)?;
        let sample = &mut self.samples[at as usize];
        *sample = Sample { marks: sample.marks, rarity: sample.rarity, folder: sample.folder, ..prepared.sample };
        self.by_path.insert(sample.path.clone(), at);
        self.revision += 1;
        Some(at)
    }

    /// Drops the samples `keep` says no to. Returns where every sample went.
    pub fn retain(&mut self, keep: impl Fn(&Sample) -> bool) -> Vec<Option<u32>> {
        let mut moved = Vec::with_capacity(self.samples.len());
        let mut next = 0;
        let mut settled = 0;
        for (i, sample) in self.samples.iter().enumerate() {
            let stays = keep(sample);
            moved.push(stays.then_some(next));
            next += stays as u32;
            settled += (stays && i < self.settled) as usize;
        }
        let mut order = moved.iter();
        self.samples.retain(|_| order.next().unwrap().is_some());
        let mut order = moved.iter();
        self.embeddings.retain(|_| order.next().unwrap().is_some());
        let mut order = moved.iter();
        self.places.retain(|_| order.next().unwrap().is_some());
        self.settled = settled;
        self.by_path = self.samples.iter().enumerate().map(|(i, s)| (s.path.clone(), i as u32)).collect();
        self.index = Arc::default();
        self.revision += 1;
        moved
    }

    /// Works the folders out again after some were added, removed or `renamed`. Returns where each
    /// one went.
    pub fn refolder(&mut self, roots: &[PathBuf], renamed: impl Fn(&Path) -> Option<PathBuf>) -> Vec<Option<u32>> {
        let before = std::mem::take(&mut self.folders);
        self.folder_ids.clear();
        for i in 0..self.samples.len() {
            let path = std::mem::take(&mut self.samples[i].path);
            self.samples[i].folder = self.folder_of(&path, roots);
            self.samples[i].path = path;
        }
        self.revision += 1;
        before
            .iter()
            .map(|folder| self.folder_ids.get(&folder.path).or_else(|| self.folder_ids.get(&renamed(&folder.path)?)).copied())
            .collect()
    }

    /// Finds or adds a sample's folder, and every folder up to the root it's in.
    fn folder_of(&mut self, path: &Path, roots: &[PathBuf]) -> u32 {
        let folder = path.parent().unwrap_or(path);
        if let Some(id) = self.folder_ids.get(folder) {
            return *id;
        }
        let is_root = roots.iter().any(|root| root == folder);
        let parent = if is_root || folder.parent().is_none() { None } else { Some(self.folder_of(folder, roots)) };
        let id = self.folders.len() as u32;
        self.folders.push(Folder {
            path: folder.to_owned(),
            name: folder.file_name().map_or_else(|| folder.to_string_lossy(), |n| n.to_string_lossy()).into_owned(),
            parent,
        });
        self.folder_ids.insert(folder.to_owned(), id);
        id
    }

    /// Works out what depends on the library as a whole: duplicates, and the traits that compare
    /// a sound with others of its type.
    pub fn refresh(&mut self) {
        let mut seen = HashMap::<u64, usize>::with_capacity(self.samples.len());
        for i in 0..self.samples.len() {
            // The one that's a favourite stands for the rest.
            match seen.get(&self.samples[i].fingerprint).copied() {
                Some(first) if self.samples[i].marks.favourite && !self.samples[first].marks.favourite => {
                    self.samples[first].duplicate = true;
                    self.samples[i].duplicate = false;
                    seen.insert(self.samples[i].fingerprint, i);
                }
                Some(_) => self.samples[i].duplicate = true,
                None => {
                    self.samples[i].duplicate = false;
                    seen.insert(self.samples[i].fingerprint, i);
                }
            }
        }

        let mut groups: Vec<Vec<u32>> = vec![Vec::new(); Kind::COUNT];
        for (i, sample) in self.samples.iter().enumerate() {
            groups[sample.kind().index()].push(i as u32);
        }
        // Per type: the limits for bright, dark, punchy and soft.
        let limits: Vec<[f32; 4]> = groups
            .par_iter()
            .map(|group| {
                let quantiles = |value: &dyn Fn(&Descriptors) -> f32, low: f32, high: f32| {
                    let mut values: Vec<f32> = group.iter().map(|i| value(&self.samples[*i as usize].descriptors)).collect();
                    values.sort_unstable_by(f32::total_cmp);
                    let at = |q: f32| values.get(((values.len().max(1) - 1) as f32 * q) as usize).copied().unwrap_or(0.0);
                    (at(low), at(high))
                };
                let (dark, bright) = quantiles(&|d| d.brightness, 0.2, 0.8);
                let (soft, punchy) = quantiles(&punchiness, 0.2, 0.8);
                [bright, dark, punchy, soft]
            })
            .collect();
        self.samples.par_iter_mut().for_each(|sample| {
            let d = &sample.descriptors;
            let [bright, dark, punchy, soft] = limits[sample.kind().index()];
            let mut traits = 0;
            let mut set = |what: Trait, on: bool| traits |= if on { what.bit() } else { 0 };
            set(Trait::Tonal, d.tonality > 0.45);
            set(Trait::Atonal, d.tonality < 0.15);
            set(Trait::Chromatic, d.chromatic > 0.35);
            set(Trait::Noisy, d.noisiness > 0.6);
            set(Trait::Glitchy, d.glitch > 0.3);
            set(Trait::Evolving, d.movement > 0.5);
            set(Trait::Punchy, punchiness(d) > punchy);
            set(Trait::Soft, punchiness(d) < soft);
            set(Trait::Bright, d.brightness > bright);
            set(Trait::Dark, d.brightness < dark);
            set(Trait::Wide, d.width > 0.35);
            set(Trait::Rare, sample.rarity > 0.95);
            sample.traits = traits;
        });
        self.listen();
        self.revision += 1;
    }

    /// Works out which genres the samples would fit.
    fn listen(&mut self) {
        let packs = self.packs();
        let sounds: Vec<by_ear::Heard> = self
            .samples
            .iter()
            .zip(&self.embeddings)
            .map(|(sample, embedding)| by_ear::Heard {
                embedding,
                kind: sample.kind(),
                pack: packs[sample.folder as usize],
                maker: self.folders[packs[sample.folder as usize] as usize].parent.unwrap_or(u32::MAX),
                named: sample.named_genres,
                copy: sample.duplicate,
            })
            .collect();
        let heard = by_ear::listen(&sounds);
        self.genres = 0;
        for (sample, heard) in self.samples.iter_mut().zip(heard) {
            sample.fitting_genres = heard | genre::by_convention(sample.kind(), &sample.name);
            self.genres |= sample.genres();
        }
    }

    /// For each folder, the folder of the pack it belongs to: the third level, or the last one before
    /// samples start.
    pub fn packs(&self) -> Vec<u32> {
        (0..self.folders.len() as u32)
            .map(|i| {
                let mut line: Vec<u32> = std::iter::successors(Some(i), |f| self.folders[*f as usize].parent).collect();
                line.reverse();
                line[2.min(line.len() - 1)]
            })
            .collect()
    }

    /// The `k` most similar samples among those `accept` lets through, closest first, without
    /// the sample itself.
    pub fn similar(&self, to: u32, k: usize, accept: impl Fn(u32) -> bool) -> Vec<u32> {
        let Some(query) = self.embeddings.get(to as usize) else {
            return Vec::new();
        };
        if self.index.len() == self.embeddings.len() {
            return self.index.nearest(query, k, |i| i != to && accept(i)).iter().map(|n| n.index).collect();
        }
        // While a scan is running the index is behind, so look at everything.
        let mut all: Vec<(f32, u32)> = self
            .embeddings
            .par_iter()
            .enumerate()
            .filter(|(i, _)| *i as u32 != to)
            .map(|(i, v)| (crate::index::vectors::distance_squared(query, v), i as u32))
            .collect();
        all.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        all.into_iter().map(|(_, i)| i).filter(|i| accept(*i)).take(k).collect()
    }
}

/// How hard a sound hits: a strong start that comes quickly.
pub fn punchiness(d: &Descriptors) -> f32 {
    d.punch - 40.0 * d.attack.min(0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_come_and_go() {
        let file = Path::new("/s/Maker/Pack/Kicks/a.wav");
        let mut roots = Roots::default();
        assert!(roots.of(file).is_none());
        assert!(roots.add("/s".into()) && !roots.add("/s/Maker".into()), "it's in there already");
        assert_eq!(roots.of(file), Some(Path::new("/s")));
        roots.remove(Path::new("/s/Maker/Pack"));
        assert!(roots.of(file).is_none() && roots.of(Path::new("/s/Maker/Pack 2/a.wav")).is_some());
        // Only a part of what was removed.
        assert!(roots.add("/s/Maker/Pack/Kicks".into()));
        assert_eq!(roots.of(file), Some(Path::new("/s/Maker/Pack/Kicks")));
        assert!(roots.of(Path::new("/s/Maker/Pack/Hats/a.wav")).is_none());
        // Adding what's around it brings it all back.
        assert!(roots.add("/s/Maker".into()) && roots.removed.is_empty());
        assert_eq!(roots.of(Path::new("/s/Maker/Pack/Hats/a.wav")), Some(Path::new("/s")));
        roots.remove(Path::new("/s"));
        assert!(roots.folders.is_empty() && roots.of(file).is_none());
        assert!(roots.add("/s".into()) && roots.removed.is_empty() && roots.of(file).is_some());
    }
}
