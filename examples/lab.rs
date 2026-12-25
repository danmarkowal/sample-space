//! Development tool: analyses a library, measures how good the analysis is, and bundles the
//! classifier that `training/` makes. See `cargo run --release --example lab`.

use std::path::{Path, PathBuf};
use std::time::Instant;

use rayon::prelude::*;
use sample_space::analysis::{self, Descriptors};
use sample_space::audio::decode::{self, Decoded};
use sample_space::classify::model::{Layer, Model, activate};
use sample_space::index::layout::{NEIGHBOURS, Point, arrange, extent, spread};
use sample_space::index::vectors::{DIMENSIONS, Embedding, VectorIndex};
use sample_space::classify::names::{self, NameHints};
use sample_space::classify::taxonomy::{Form, Kind};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Row {
    path: String,
    descriptors: Descriptors,
    features: Vec<f32>,
    fingerprint: u64,
    chroma: [[f32; 12]; 3],
}

struct Lab {
    root: PathBuf,
    rows: Vec<Row>,
    hints: Vec<NameHints>,
    /// Index of the pack each row is from.
    packs: Vec<usize>,
    pack_names: Vec<String>,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["export", root, cache, out] => export(&load(root, cache), Path::new(out)),
        ["library", database] => library(Path::new(database)),
        ["analyze", root, cache] => analyze(Path::new(root), Path::new(cache)),
        ["pitch", root, cache] => pitch(&load(root, cache)),
        ["bundle", root, cache, network, out] => bundle(&load(root, cache), Path::new(network), Path::new(out)),
        ["map", root, cache, picture] => map(&load(root, cache), Path::new(picture)),
        ["keys", root, cache] => keys(&load(root, cache)),
        ["labels", root, cache] => labels(&load(root, cache)),
        ["inspect", root, cache, text] => inspect(&load(root, cache), text),
        ["names"] => read_names(),
        ["tempos", root, list, out] => tempos(Path::new(root), Path::new(list), Path::new(out)),
        ["vary", root, cache, out, copies] => vary(&load(root, cache), Path::new(out), copies.parse().unwrap()),
        _ => eprintln!(
            "lab analyze|pitch|keys|labels <samples> <cache>\nlab export|map <samples> <cache> <out>\nlab inspect <samples> <cache> <text>\nlab bundle <samples> <cache> <network> <model>\nlab vary <samples> <cache> <out> <copies>\nlab library <database>\nlab names\nlab tempos <samples> <list> <out>"
        ),
    }
}

fn analyze(root: &Path, cache: &Path) {
    let started = Instant::now();
    let files: Vec<PathBuf> = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file() && !e.file_name().to_string_lossy().starts_with("._"))
        .map(|e| e.into_path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| sample_space::audio::decode::EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        })
        .collect();
    println!("{} files found in {:?}", files.len(), started.elapsed());
    let started = Instant::now();
    let results: Vec<_> = files.par_iter().map(|path| (path, analysis::analyze_file(path))).collect();
    let mut failures = std::collections::BTreeMap::<String, usize>::new();
    let mut rows = Vec::new();
    for (path, result) in results {
        match result {
            Ok(a) => rows.push(Row {
                path: path.to_string_lossy().into_owned(),
                descriptors: a.descriptors,
                features: a.features,
                fingerprint: a.fingerprint,
                chroma: a.chroma,
            }),
            Err(error) => *failures.entry(error.to_string()).or_default() += 1,
        }
    }
    println!("{} analysed in {:?}, failures: {failures:?}", rows.len(), started.elapsed());
    std::fs::write(cache, postcard::to_stdvec(&rows).unwrap()).unwrap();
}

fn load(root: &str, cache: &str) -> Lab {
    let rows: Vec<Row> = postcard::from_bytes(&std::fs::read(cache).unwrap()).unwrap();
    let root = PathBuf::from(root);
    let hints = rows.iter().map(|row| names::read(Path::new(&row.path), &root)).collect();
    // A pack is a folder two levels down: vendor, then pack.
    let mut pack_names = Vec::new();
    let packs = rows
        .iter()
        .map(|row| {
            let relative = Path::new(&row.path).strip_prefix(&root).unwrap();
            let name: Vec<_> = relative.parent().unwrap().components().take(2).map(|c| c.as_os_str().to_string_lossy()).collect();
            let name = name.join("/");
            pack_names.iter().position(|p| *p == name).unwrap_or_else(|| {
                pack_names.push(name);
                pack_names.len() - 1
            })
        })
        .collect();
    Lab { root, rows, hints, packs, pack_names }
}

/// What the names of files say, for a list of paths on standard input. A line of JSON for each.
fn read_names() {
    for path in std::io::stdin().lines().map_while(Result::ok) {
        let hint = names::read(Path::new(&path), Path::new(""));
        let line = serde_json::json!({
            "kind": hint.best().map(|k| k.key()),
            "form": hint.form.map(|f| (f == Form::Loop) as u8),
            "bpm": hint.bpm,
            "key": hint.key.map(|k| (k.root, k.mode.map(|m| (m == analysis::key::Mode::Minor) as u8))),
        });
        println!("{line}");
    }
}

/// How often the detected pitch, key and tempo match what's in the file names.
fn pitch(lab: &Lab) {
    let mut by_kind: std::collections::BTreeMap<&str, [usize; 4]> = Default::default();
    let (mut modes, mut exact, mut relative, mut fifth, mut parallel, mut root_only) = (0, 0, 0, 0, 0, 0);
    let (mut tempos, mut tempo_right, mut tempo_double, mut tempo_none) = (0, 0, 0, 0);
    for (row, hint) in lab.rows.iter().zip(&lab.hints) {
        let d = &row.descriptors;
        if let Some(key) = hint.key {
            match (key.mode, d.key) {
                (None, found) => {
                    let label = hint.best().map_or("?", |k| k.label());
                    let entry = by_kind.entry(label).or_default();
                    entry[0] += 1;
                    if let Some(found) = found {
                        entry[1] += 1;
                        entry[2] += (found.root == key.root) as usize;
                        entry[3] += ((found.root + 12 - key.root) % 12 == 7 || (found.root + 12 - key.root) % 12 == 5) as usize;
                    }
                }
                (Some(mode), Some(found)) if found.mode.is_some() => {
                    modes += 1;
                    let interval = (found.root + 12 - key.root) % 12;
                    if found.mode == Some(mode) {
                        exact += (interval == 0) as usize;
                        fifth += (interval == 7 || interval == 5) as usize;
                    } else {
                        parallel += (interval == 0) as usize;
                        let relative_interval = if mode == sample_space::analysis::key::Mode::Minor { 3 } else { 9 };
                        relative += (interval == relative_interval) as usize;
                    }
                }
                (Some(_), found) => {
                    modes += 1;
                    root_only += (found.map(|f| f.root) == Some(key.root)) as usize;
                }
            }
        }
        if let (Some(bpm), Some(Form::Loop)) = (hint.bpm, hint.form) {
            tempos += 1;
            match d.bpm {
                Some(found) if (found - bpm).abs() < 1.0 => tempo_right += 1,
                Some(found) if (found * 2.0 - bpm).abs() < 1.0 || (found / 2.0 - bpm).abs() < 1.0 => tempo_double += 1,
                None => tempo_none += 1,
                _ => {}
            }
        }
    }
    for wanted in [Kind::Kick, Kind::Synth, Kind::Bass] {
        let mut errors = [0; 12];
        for (row, hint) in lab.rows.iter().zip(&lab.hints) {
            if let (Some(key), Some(found), true) = (hint.key, row.descriptors.key, hint.best() == Some(wanted))
                && key.mode.is_none()
            {
                errors[((found.root + 12 - key.root) % 12) as usize] += 1;
            }
        }
        println!("{} is off by (semitones up) {errors:?}", wanted.label());
    }
    println!("one-shot notes (labelled, found, right, a fifth out):");
    for (kind, [n, found, right, fifths]) in by_kind {
        if n >= 10 {
            println!("  {kind:16} {n:5} {found:5} {right:5} ({:3.0}% of found) {fifths}", 100.0 * right as f32 / found.max(1) as f32);
        }
    }
    println!("keys: {modes} labelled, exact {exact}, relative {relative}, fifth {fifth}, parallel {parallel}, root only {root_only}");
    println!("tempo: {tempos} labelled, right {tempo_right}, half or double {tempo_double}, none {tempo_none}");
}

fn labels(lab: &Lab) {
    let mut counts = vec![0; Kind::COUNT];
    let mut none = std::collections::BTreeMap::<String, usize>::new();
    for (row, hint) in lab.rows.iter().zip(&lab.hints) {
        match hint.best() {
            Some(kind) => counts[kind.index()] += 1,
            None => {
                let folder = Path::new(&row.path).strip_prefix(&lab.root).unwrap().parent().unwrap().to_string_lossy().into_owned();
                *none.entry(folder).or_default() += 1;
            }
        }
    }
    for kind in Kind::ALL {
        println!("{}{} {}", "  ".repeat(kind.depth()), kind.label(), counts[kind.index()]);
    }
    let mut none: Vec<_> = none.into_iter().collect();
    none.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("unlabelled: {}", none.iter().map(|(_, n)| n).sum::<usize>());
    for (folder, n) in none.iter().take(25) {
        println!("  {n:4} {folder}");
    }
    println!("{} packs, {} features", lab.pack_names.len(), lab.rows[0].features.len());
    let _ = &lab.packs;
}

/// Learns the key profiles: a score for each of the 24 keys that's linear in the chroma relative
/// to its root, trained as a softmax. Tested on packs that weren't trained on.
fn keys(lab: &Lab) {
    use sample_space::analysis::key::Mode;
    const N: usize = 37;
    type Weights = [[f64; N]; 2];
    let data: Vec<([[f32; 12]; 3], usize, usize)> = lab
        .rows
        .iter()
        .zip(&lab.hints)
        .zip(&lab.packs)
        .filter_map(|((row, hint), pack)| {
            let key = hint.key?;
            let mode = (key.mode? == Mode::Minor) as usize;
            (row.descriptors.tonality > 0.2).then_some((row.chroma, key.root as usize * 2 + mode, *pack))
        })
        .collect();
    let inputs = |chroma: &[[f32; 12]; 3], root: usize| {
        let mut x = [1f64; N];
        for i in 0..12 {
            x[i] = (chroma[0][(i + root) % 12] as f64).sqrt();
            x[12 + i] = (chroma[1][(i + root) % 12] as f64).sqrt();
            x[24 + i] = (chroma[2][(i + root) % 12] as f64).sqrt();
        }
        x
    };
    let scores = |w: &Weights, chroma: &[[f32; 12]; 3]| {
        let mut s = [0f64; 24];
        for (key, score) in s.iter_mut().enumerate() {
            *score = inputs(chroma, key / 2).iter().zip(&w[key % 2]).map(|(a, b)| a * b).sum();
        }
        s
    };
    let train = |data: &[&([[f32; 12]; 3], usize, usize)], boost: f64| {
        let mut w: Weights = [[0.0; N]; 2];
        let mut velocity: Weights = [[0.0; N]; 2];
        for _ in 0..600 {
            let gradient = data
                .par_iter()
                .fold(
                    || [[0f64; N]; 2],
                    |mut g, (chroma, truth, _)| {
                        let s = scores(&w, chroma);
                        let top = s.iter().cloned().fold(f64::MIN, f64::max);
                        let total: f64 = s.iter().map(|v| (v - top).exp()).sum();
                        for key in 0..24 {
                            let weight = if truth % 2 == 0 { boost } else { 1.0 };
                            let error = weight * ((s[key] - top).exp() / total - (key == *truth) as usize as f64);
                            for (slot, x) in g[key % 2].iter_mut().zip(inputs(chroma, key / 2)) {
                                *slot += error * x;
                            }
                        }
                        g
                    },
                )
                .reduce(
                    || [[0f64; N]; 2],
                    |mut a, b| {
                        a.iter_mut().flatten().zip(b.iter().flatten()).for_each(|(a, b)| *a += b);
                        a
                    },
                );
            for m in 0..2 {
                for i in 0..N {
                    velocity[m][i] = 0.9 * velocity[m][i] - 0.8 * (gradient[m][i] / data.len() as f64 + 1e-4 * w[m][i]);
                    w[m][i] += velocity[m][i];
                }
            }
        }
        w
    };
    // The library this learns from is mostly in minor keys. `boost` is how much more each major
    // example counts.
    for boost in [1.0, 1.5, 2.0, 2.5, 3.0, 4.0] {
        let folds: Vec<(Vec<_>, Weights)> = (0..5)
            .into_par_iter()
            .map(|fold| {
                let (test, rest): (Vec<_>, Vec<_>) = data.iter().partition(|d| d.2 % 5 == fold);
                (test, train(&rest, boost))
            })
            .collect();
        let mut totals = [0usize; 5];
        let mut major = [0usize; 2];
        for (test, w) in &folds {
            for (chroma, truth, _) in test {
                let s = scores(w, chroma);
                let best = (0..24).max_by(|a, b| s[*a].total_cmp(&s[*b])).unwrap();
                let interval = (best / 2 + 12 - truth / 2) % 12;
                totals[0] += 1;
                totals[1] += (best == *truth) as usize;
                totals[2] += (best % 2 != truth % 2 && interval == if truth % 2 == 1 { 3 } else { 9 }) as usize;
                totals[3] += (best % 2 == truth % 2 && (interval == 5 || interval == 7)) as usize;
                totals[4] += (best % 2 != truth % 2 && interval == 0) as usize;
                if truth % 2 == 0 {
                    major[0] += 1;
                    major[1] += (best == *truth) as usize;
                }
            }
        }
        println!(
            "boost {boost}: {} keys on held-out packs, exact {}, relative {}, fifth {}, parallel {}; major {} of {}",
            totals[0], totals[1], totals[2], totals[3], totals[4], major[1], major[0]
        );
    }
    let w = train(&data.iter().collect::<Vec<_>>(), 3.0);
    for (name, w) in ["MAJOR", "MINOR"].iter().zip(&w) {
        println!("const {name}: [f32; {N}] = {:.2?};", w);
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    fn normal(&mut self) -> f32 {
        (0..4).map(|_| self.next()).sum::<f32>() * 1.732 - 3.464
    }
}

fn backward(layer: &Layer, gradient: &mut (Vec<f32>, Vec<f32>), error: &[f32], input: &[f32], back: &mut [f32]) {
    for (row, e) in error.iter().enumerate() {
        if *e == 0.0 {
            continue;
        }
        let range = row * layer.inputs..(row + 1) * layer.inputs;
        gradient.0[range.clone()].iter_mut().zip(input).for_each(|(g, x)| *g += e * x);
        gradient.1[row] += e;
        back.iter_mut().zip(&layer.weights[range]).for_each(|(b, w)| *b += e * w);
    }
}

/// What `training/train.py` hands over.
#[derive(Deserialize)]
struct Network {
    mean: Vec<f32>,
    scale: Vec<f32>,
    classes: Vec<String>,
    first: Plain,
    second: Plain,
    kinds: Plain,
    form: Plain,
    voices: [Plain; 2],
    embed: Plain,
}

#[derive(Deserialize)]
struct Plain {
    inputs: usize,
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl From<Plain> for Layer {
    fn from(p: Plain) -> Layer {
        Layer { inputs: p.inputs, weights: p.weights, bias: p.bias }
    }
}

/// The tempos each of the listed files could have and the clues for them: for each file how many
/// there are, then the tempo and its clues, all as raw floats.
fn tempos(root: &Path, list: &Path, out: &Path) {
    let list = std::fs::read_to_string(list).unwrap();
    let paths: Vec<&str> = list.lines().collect();
    let found: Vec<Vec<f32>> = paths
        .par_iter()
        .map(|path| {
            let tempos = analysis::analyze_file(&root.join(path)).map(|a| a.tempos).unwrap_or_default();
            std::iter::once(tempos.len() as f32).chain(tempos.iter().flat_map(|t| std::iter::once(t.bpm).chain(t.clues))).collect()
        })
        .collect();
    std::fs::write(out, found.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
}

/// Measures altered copies of every file, so that training can tell what a sound is from how it
/// happened to be produced: `copies` rows of features for each file, one copy after another.
/// A copy that couldn't be made has the features of the original.
fn vary(lab: &Lab, out: &Path, copies: usize) {
    let mut file = std::io::BufWriter::new(std::fs::File::create(out.join("varied.f32")).unwrap());
    for copy in 0..copies {
        let features: Vec<Vec<f32>> = lab
            .rows
            .par_iter()
            .enumerate()
            .map(|(i, row)| {
                let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ ((i * copies + copy + 1) as u64).wrapping_mul(0x2545_F491_4F6C_DD1D));
                (0..8).for_each(|_| _ = rng.next());
                decode::decode(Path::new(&row.path), Some(analysis::MAX_ANALYSIS_SECONDS))
                    .ok()
                    .and_then(|audio| analysis::analyze(&altered(audio, &mut rng)).ok())
                    .map_or_else(|| row.features.clone(), |a| a.features)
            })
            .collect();
        for value in features.iter().flatten() {
            std::io::Write::write_all(&mut file, &value.to_le_bytes()).unwrap();
        }
    }
}

/// The same sound as if someone else had made it: tuned, equalised, filtered, driven, in a room,
/// with noise, in mono or cut short, each only some of the time.
fn altered(mut audio: Decoded, rng: &mut Rng) -> Decoded {
    let rate = audio.sample_rate as f32;
    let mut sometimes = |chance: f32| (rng.next() < chance).then(|| [rng.next(), rng.next(), rng.next()]);
    if let Some([a, ..]) = sometimes(0.6) {
        // Up or down by up to four semitones, tempo and all.
        let step = ((a * 2.0 - 1.0) * 4.0 / 12.0).exp2();
        for channel in &mut audio.channels {
            *channel = (0..(channel.len() as f32 / step) as usize)
                .map(|i| {
                    let at = i as f64 * step as f64;
                    let (whole, part) = (at as usize, at.fract() as f32);
                    let next = channel.get(whole + 1).copied().unwrap_or(0.0);
                    channel.get(whole).copied().unwrap_or(0.0) * (1.0 - part) + next * part
                })
                .collect();
        }
        audio.total_frames = (audio.total_frames as f32 / step) as u64;
    }
    if let Some([a, b, _]) = sometimes(0.3)
        && audio.duration() < 1.5
    {
        // Cut short, with a quick fade.
        let keep = (audio.frames() as f32 * (0.4 + 0.5 * a)) as usize;
        let fade = ((0.005 + 0.05 * b) * rate) as usize;
        for channel in &mut audio.channels {
            channel.truncate(keep);
            channel.iter_mut().rev().take(fade).enumerate().for_each(|(i, s)| *s *= i as f32 / fade as f32);
        }
        audio.total_frames = keep as u64;
    }
    if audio.channels.len() == 2 && sometimes(0.3).is_some() {
        audio.channels = vec![audio.mono()];
    }
    let equaliser = sometimes(0.6);
    let muffled = sometimes(0.35);
    let thinned = sometimes(0.15);
    let driven = sometimes(0.25);
    let room = sometimes(0.2);
    let hiss = sometimes(0.25);
    let mut noise = Rng((rng.next() * 1e9) as u64 + 77);
    let lowpass = |channel: &mut [f32], hz: f32, poles: usize| {
        let k = 1.0 - (-std::f32::consts::TAU * hz / rate).exp();
        for _ in 0..poles {
            let mut state = 0.0;
            channel.iter_mut().for_each(|s| {
                state += k * (*s - state);
                *s = state;
            });
        }
    };
    for channel in &mut audio.channels {
        if let Some([a, b, c]) = equaliser {
            // The part below and the part above some frequency, each up to 7 dB up or down.
            let mut low = channel.clone();
            lowpass(&mut low, 150.0 * (a * 5.0).exp2(), 1);
            let gains = [b, c].map(|g| 10f32.powf((g * 2.0 - 1.0) * 7.0 / 20.0));
            channel.iter_mut().zip(&low).for_each(|(s, l)| *s = l * gains[0] + (*s - l) * gains[1]);
        }
        if let Some([a, ..]) = muffled {
            // As from a low sample rate or a small file.
            lowpass(channel, 3500.0 * (a * 2.2).exp2(), 6);
        }
        if let Some([a, ..]) = thinned {
            let mut low = channel.clone();
            lowpass(&mut low, 40.0 * (a * 2.5).exp2(), 1);
            channel.iter_mut().zip(&low).for_each(|(s, l)| *s -= l);
        }
        let peak = channel.iter().fold(1e-6f32, |m, s| m.max(s.abs()));
        if let Some([a, ..]) = driven {
            let gain = (a * 3.5).exp2() / peak;
            channel.iter_mut().for_each(|s| *s = (*s * gain).tanh() * peak);
        }
        if let Some([a, b, c]) = room {
            // Four echoes that feed back, each at its own pace.
            let (wet, dry) = (0.08 + 0.3 * a, channel.clone());
            for (delay, decay) in [(0.0297, 0.8), (0.0371, 0.77), (0.0411, 0.75), (0.0437, 0.73)] {
                let (delay, decay) = ((delay * (0.5 + b) * rate) as usize, decay * (0.6 + 0.4 * c));
                let mut echo = dry.clone();
                for i in delay.max(1)..echo.len() {
                    echo[i] += decay * echo[i - delay.max(1)];
                }
                channel.iter_mut().zip(&echo).zip(&dry).for_each(|((s, e), d)| *s += wet * 0.5 * (e - d));
            }
        }
        if let Some([a, ..]) = hiss {
            let level = peak * 10f32.powf(-(65.0 - 25.0 * a) / 20.0);
            channel.iter_mut().for_each(|s| *s += (noise.next() * 2.0 - 1.0) * level);
        }
    }
    audio
}

/// Lays the library out with a trained network, teaches it the places, and writes the model.
fn bundle(lab: &Lab, network: &Path, out: &Path) {
    let n: Network = serde_json::from_slice(&std::fs::read(network).unwrap()).unwrap();
    let empty = |inputs: usize, outputs: usize| Layer { inputs, weights: vec![0.0; inputs * outputs], bias: vec![0.0; outputs] };
    let mut model = Model {
        mean: n.mean,
        scale: n.scale,
        first: n.first.into(),
        second: n.second.into(),
        kinds: n.kinds.into(),
        form: n.form.into(),
        voices: n.voices.map(Into::into),
        classes: n.classes,
        embed: n.embed.into(),
        place: [empty(DIMENSIONS, 4), empty(4, 2)],
    };
    let vectors: Vec<Embedding> = lab.rows.par_iter().map(|r| model.predict(&r.features).embedding).collect();
    let mut points: Vec<Point> = vectors.iter().map(|v| [v[0] * 3.0, v[1] * 3.0]).collect();
    lay_out(&vectors, &mut points);
    // Turn it so it's wider than tall, with the kicks on the left.
    let middle = [0, 1].map(|d| points.iter().map(|p| p[d]).sum::<f32>() / points.len() as f32);
    let (mut xx, mut xy, mut yy) = (0f32, 0f32, 0f32);
    for p in &points {
        let (x, y) = (p[0] - middle[0], p[1] - middle[1]);
        (xx, xy, yy) = (xx + x * x, xy + x * y, yy + y * y);
    }
    let mut angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    let kicks: f32 = points.iter().zip(&lab.hints).filter(|(_, h)| h.best() == Some(Kind::Kick)).map(|(p, _)| (p[0] - middle[0]) * angle.cos() + (p[1] - middle[1]) * angle.sin()).sum();
    if kicks > 0.0 {
        angle += std::f32::consts::PI;
    }
    points.iter_mut().for_each(|p| {
        let (x, y) = (p[0] - middle[0], p[1] - middle[1]);
        *p = [x * angle.cos() + y * angle.sin(), y * angle.cos() - x * angle.sin()];
    });
    // Centre it, and make the usual spread 1.
    let (low, high) = extent(&points, 0.02);
    let size = (high[0] - low[0]).max(high[1] - low[1]) / 2.0;
    points.iter_mut().for_each(|p| *p = [0, 1].map(|d| (p[d] - (low[d] + high[d]) / 2.0) / size));
    let started = Instant::now();
    fit_places(&mut model, &vectors, &points);
    // Back to the units the layout works in.
    model.place[1].weights.iter_mut().chain(&mut model.place[1].bias).for_each(|w| *w *= size);
    println!("places fitted in {:?}", started.elapsed());
    std::fs::write(out, postcard::to_stdvec(&model).unwrap()).unwrap();
    println!("{} bytes", std::fs::metadata(out).unwrap().len());
}

fn lay_out(vectors: &[Embedding], points: &mut [Point]) {
    let started = Instant::now();
    let index = VectorIndex::build(vectors);
    println!("index built in {:?}", started.elapsed());
    let started = Instant::now();
    let graph = index.graph(vectors, 0, NEIGHBOURS);
    println!("graph built in {:?}", started.elapsed());
    let started = Instant::now();
    arrange(points, &graph, 0, 0, 250);
    println!("arranged in {:?}", started.elapsed());
    let started = Instant::now();
    spread(points, 0.8, 24, [1.0; 2]);
    println!("spread in {:?}", started.elapsed());
}

/// Teaches a small network where the layout put each embedding.
fn fit_places(model: &mut Model, vectors: &[Embedding], points: &[Point]) {
    const WIDTH: usize = 96;
    let mut rng = Rng(4242);
    let mut layer = |inputs: usize, outputs: usize, gain: f32| Layer {
        inputs,
        weights: (0..inputs * outputs).map(|_| rng.normal() * gain).collect(),
        bias: (0..outputs).map(|_| rng.normal() * 0.5).collect(),
    };
    let mut layers = [layer(DIMENSIONS, WIDTH, 1.5), layer(WIDTH, 2, 0.05)];
    let zeros = || [0, 1].map(|i| if i == 0 { (vec![0f32; DIMENSIONS * WIDTH], vec![0f32; WIDTH]) } else { (vec![0f32; WIDTH * 2], vec![0f32; 2]) });
    let (mut moment, mut square, mut gradient) = (zeros(), zeros(), zeros());
    let mut rng = Rng(99);
    let steps = 9000;
    let (mut a, mut out) = (vec![], vec![]);
    for step in 1..=steps {
        gradient.iter_mut().for_each(|(w, b)| {
            w.fill(0.0);
            b.fill(0.0);
        });
        const BATCH: usize = 128;
        for _ in 0..BATCH {
            let i = (rng.next() * vectors.len() as f32) as usize % vectors.len();
            layers[0].run(&vectors[i], &mut a);
            activate(&mut a);
            layers[1].run(&a, &mut out);
            let error: Vec<f32> = (0..2).map(|d| (out[d] - points[i][d]).clamp(-0.5, 0.5)).collect();
            let mut back = vec![0f32; WIDTH];
            backward(&layers[1], &mut gradient[1], &error, &a, &mut back);
            back.iter_mut().zip(&a).for_each(|(e, v)| if *v < 0.0 { *e *= 0.05 });
            backward(&layers[0], &mut gradient[0], &back, &vectors[i], &mut []);
        }
        let rate = 0.004 * 0.5 * (1.0 + (std::f32::consts::PI * step as f32 / steps as f32).cos()) + 1e-5;
        let (c1, c2) = (1.0 - 0.9f32.powi(step), 1.0 - 0.999f32.powi(step));
        for (((layer, g), m), v) in layers.iter_mut().zip(&gradient).zip(&mut moment).zip(&mut square) {
            for (values, g, m, v) in [(&mut layer.weights, &g.0, &mut m.0, &mut v.0), (&mut layer.bias, &g.1, &mut m.1, &mut v.1)] {
                for (((value, g), m), v) in values.iter_mut().zip(g).zip(m).zip(v) {
                    let g = g / BATCH as f32;
                    *m = 0.9 * *m + 0.1 * g;
                    *v = 0.999 * *v + 0.001 * g * g;
                    *value -= rate * *m / c1 / ((*v / c2).sqrt() + 1e-8);
                }
            }
        }
    }
    model.place = layers;
    let mut errors: Vec<f32> = vectors
        .iter()
        .zip(points)
        .map(|(v, p)| {
            model.place[0].run(v, &mut a);
            activate(&mut a);
            model.place[1].run(&a, &mut out);
            ((out[0] - p[0]).powi(2) + (out[1] - p[1]).powi(2)).sqrt()
        })
        .collect();
    errors.sort_by(f32::total_cmp);
    println!("placed within {:.3} of the layout (median), {:.3} (90%)", errors[errors.len() / 2], errors[errors.len() * 9 / 10]);
}

/// How well neighbours agree on their labelled type, search speed, and a picture of the map.
fn map(lab: &Lab, picture: &Path) {
    let model = Model::bundled();
    let started = Instant::now();
    let predictions: Vec<_> = lab.rows.par_iter().map(|r| model.predict(&r.features)).collect();
    println!("{} predictions in {:?}", predictions.len(), started.elapsed());
    let vectors: Vec<Embedding> = predictions.iter().map(|p| p.embedding).collect();
    let mut points: Vec<Point> = predictions.iter().map(|p| p.place).collect();
    lay_out(&vectors, &mut points);
    let index = VectorIndex::build(&vectors);
    let started = Instant::now();
    let queries: Vec<usize> = (0..vectors.len()).step_by(vectors.len() / 2000).collect();
    let found: Vec<_> = queries.iter().map(|i| index.nearest(&vectors[*i], 11, |j| j as usize != *i)).collect();
    println!("{:?} per exact search", started.elapsed() / queries.len() as u32);
    let graph = index.graph(&vectors, 0, 11);
    let recall: usize = queries.iter().zip(&found).map(|(q, f)| graph[*q].iter().filter(|n| f.iter().any(|m| m.index == n.index)).count()).sum();
    println!("graph recall {:.1}%", 100.0 * recall as f32 / (queries.len() * 11) as f32);
    let (mut same, mut total) = (0, 0);
    for (q, f) in queries.iter().zip(&found) {
        if let Some(kind) = lab.hints[*q].best() {
            for n in f {
                if let Some(other) = lab.hints[n.index as usize].best() {
                    total += 1;
                    same += (kind == other) as usize;
                }
            }
        }
    }
    println!("{:.1}% of neighbours have the same labelled type", 100.0 * same as f32 / total as f32);
    let size = 1400usize;
    let mut pixels = vec![31u8; size * size * 3];
    let (low, high) = extent(&points, 0.0);
    let scale = (size as f32 - 40.0) / (high[0] - low[0]).max(high[1] - low[1]);
    for (point, hint) in points.iter().zip(&lab.hints) {
        let color: [u8; 3] = match hint.best() {
            Some(Kind::Kick) => [255, 77, 94],
            Some(Kind::Snare) => [64, 158, 245],
            Some(Kind::Clap) => [255, 140, 190],
            Some(Kind::ClosedHat) => [255, 210, 63],
            Some(Kind::OpenHat) => [120, 220, 90],
            Some(Kind::Crash | Kind::Ride | Kind::Cymbal) => [60, 190, 140],
            Some(k) if k.is_within(Kind::DrumLoop) => [150, 110, 80],
            Some(k) if k.is_within(Kind::Drums) => [255, 150, 60],
            Some(k) if k.is_within(Kind::Bass) => [140, 90, 255],
            Some(k) if k.is_within(Kind::Melodic) => [80, 220, 230],
            Some(k) if k.is_within(Kind::Vocal) => [225, 110, 235],
            Some(_) => [150, 160, 175],
            None => [80, 80, 80],
        };
        let (x, y) = (((point[0] - low[0]) * scale) as usize + 20, ((point[1] - low[1]) * scale) as usize + 20);
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let at = ((y + dy).min(size - 1) * size + (x + dx).min(size - 1)) * 3;
            pixels[at..at + 3].copy_from_slice(&color);
        }
    }
    let mut file = format!("P6 {size} {size} 255\n").into_bytes();
    file.extend(pixels);
    std::fs::write(picture, file).unwrap();
}

/// Why each file whose path contains `text` ended up as the type it did.
fn inspect(lab: &Lab, text: &str) {
    let mut totals = std::collections::BTreeMap::<&str, usize>::new();
    for (row, hint) in lab.rows.iter().zip(&lab.hints) {
        if !row.path.contains(text) {
            continue;
        }
        let prediction = Model::bundled().predict(&row.features);
        let verdict = sample_space::classify::model::decide(&prediction, hint, row.descriptors.duration);
        let mut top: Vec<Kind> = Kind::ALL.to_vec();
        top.sort_by(|a, b| prediction.kinds[b.index()].total_cmp(&prediction.kinds[a.index()]));
        let top: Vec<String> = top[..3].iter().map(|k| format!("{} {:.2}", k.key(), prediction.kinds[k.index()])).collect();
        *totals.entry(verdict.kind.key()).or_default() += 1;
        println!(
            "{:<12} name {:<12} sound [{}] {:.1}s {}",
            verdict.kind.key(),
            hint.best().map_or("-", |k| k.key()),
            top.join(", "),
            row.descriptors.duration,
            Path::new(&row.path).file_name().unwrap().to_string_lossy()
        );
    }
    println!("TOTAL {totals:?}");
}

/// What a library on disk looks like from inside the app: its folders, and what each one's
/// samples are shown as. Work on a copy: opening it can write to it.
fn library(database: &Path) {
    use sample_space::library::{Library, prepare, store::Store};
    let store = Store::open(database).unwrap();
    let roots: Vec<PathBuf> = store.setting("roots").unwrap_or_default();
    println!("roots {roots:?}");
    let marks = store.marks().unwrap();
    let mut library = Library::default();
    let entries = store.entries().unwrap();
    println!("{} entries, {} unreadable, {} corrected by hand", entries.len(), entries.iter().filter(|e| e.1.measured.is_none()).count(), marks.values().filter(|m| m.kind.is_some()).count());
    let prepared = entries
        .into_iter()
        .filter_map(|(path, entry)| {
            let file = Path::new(&path);
            let root = roots.iter().filter(|r| file.starts_with(r)).max_by_key(|r| r.as_os_str().len())?;
            Some(prepare(file, root, entry.measured?, marks.get(&path).copied().unwrap_or_default(), None))
        })
        .collect();
    library.add(prepared, &roots);
    library.refresh();
    let mut folders = std::collections::BTreeMap::<String, (usize, usize, std::collections::BTreeMap<&str, usize>)>::new();
    for sample in &library.samples {
        let path = sample.path.to_string_lossy();
        if !path.to_lowercase().contains("break") {
            continue;
        }
        let entry = folders.entry(sample.path.parent().unwrap().to_string_lossy().into_owned()).or_default();
        entry.0 += 1;
        entry.1 += sample.duplicate as usize;
        *entry.2.entry(sample.kind().key()).or_default() += 1;
    }
    for (folder, (count, duplicates, kinds)) in folders {
        println!("{count:4} ({duplicates} duplicates) {folder}: {kinds:?}");
    }
}

/// Everything the training scripts need: a line of JSON per file, and the features as raw floats.
fn export(lab: &Lab, out: &Path) {
    let mut lines = String::new();
    let mut features = Vec::new();
    for (i, (row, hint)) in lab.rows.iter().zip(&lab.hints).enumerate() {
        let d = &row.descriptors;
        let line = serde_json::json!({
            "path": Path::new(&row.path).strip_prefix(&lab.root).unwrap(),
            "pack": lab.pack_names[lab.packs[i]],
            "mentions": hint.mentions.iter().map(|(k, w)| (k.key(), w)).collect::<Vec<_>>(),
            "name": hint.best().map(|k| k.key()),
            "form": hint.form.map(|f| (f == Form::Loop) as u8),
            "duration": d.duration, "active": d.active, "onsets": d.onsets, "tonality": d.tonality,
            "named_bpm": hint.bpm,
            "named_key": hint.key.map(|k| (k.root, k.mode.map(|m| (m == analysis::key::Mode::Minor) as u8))),
            "bpm": d.bpm, "pitch": d.pitch, "key_confidence": d.key_confidence, "chroma": row.chroma,
            "key": d.key.map(|k| (k.root, k.mode.map(|m| (m == analysis::key::Mode::Minor) as u8))),
            "print": format!("{:016x}", row.fingerprint),
        });
        lines += &format!("{line}\n");
        features.extend(row.features.iter().flat_map(|f| f.to_le_bytes()));
    }
    let support: Vec<u8> = lab.hints.iter().flat_map(|h| h.support()).flat_map(f32::to_le_bytes).collect();
    std::fs::write(out.join("support.f32"), support).unwrap();
    std::fs::write(out.join("kinds.json"), serde_json::to_vec(&Kind::ALL.iter().map(|k| k.key()).collect::<Vec<_>>()).unwrap()).unwrap();
    std::fs::write(out.join("rows.jsonl"), lines).unwrap();
    std::fs::write(out.join("features.f32"), features).unwrap();
}
