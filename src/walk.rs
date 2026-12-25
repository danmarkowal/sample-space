//! The nudge: a step from one sample to a similar one in a random direction on the map.
//! Repeated, it collects sounds that belong together without being the same.

use crate::classify::taxonomy::Kind;
use crate::index::layout::Point;
use crate::library::Library;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Stride {
    /// 0 for the closest relatives, 1 for distant ones.
    pub reach: f32,
    /// Stay with the type of sound the walk is on.
    pub same_kind: bool,
}

impl Default for Stride {
    fn default() -> Self {
        Self { reach: 0.3, same_kind: true }
    }
}

/// The group a walk stays in: hats for a closed hat, percussion for a shaker. Types right below the
/// top of the tree are on their own, since drums as a whole would be no limit at all.
pub fn family(kind: Kind) -> Kind {
    match kind.parent() {
        Some(parent) if parent.parent().is_some() => parent,
        _ => kind,
    }
}

/// Picks the next sample, or `None` when there's nothing left that `accept`s. `random` gives
/// numbers from 0 to 1.
pub fn nudge(
    library: &Library,
    from: u32,
    stride: Stride,
    accept: impl Fn(u32) -> bool,
    mut random: impl FnMut() -> f32,
) -> Option<u32> {
    let start = library.samples.get(from as usize)?;
    let family = family(start.kind());
    let allowed = |i: u32| accept(i) && (!stride.same_kind || library.samples[i as usize].kind().is_within(family));
    // Similarity decides who's in reach. Then the direction decides who it is.
    let count = (8.0 * 30f32.powf(stride.reach.clamp(0.0, 1.0))) as usize;
    let candidates = library.similar(from, count, allowed);
    // With a longer stride, step over the ones next door.
    let skip = (candidates.len() as f32 * 0.4 * stride.reach) as usize;
    let candidates = &candidates[skip.min(candidates.len().saturating_sub(4))..];

    let angle = random() * std::f32::consts::TAU;
    let (dy, dx) = angle.sin_cos();
    let origin = library.places[from as usize];
    let alignment = |to: Point| {
        let (x, y) = (to[0] - origin[0], to[1] - origin[1]);
        let length = (x * x + y * y).sqrt();
        if length > 1e-6 { (x * dx + y * dy) / length } else { 0.0 }
    };
    let mut best: Option<(f32, u32)> = None;
    for &candidate in candidates {
        // The bit of chance keeps two nudges in the same direction from always agreeing.
        let score = alignment(library.places[candidate as usize]) + 0.5 * random();
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, candidate));
        }
    }
    best.map(|(_, candidate)| candidate)
}
