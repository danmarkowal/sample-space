//! Lays samples out in two dimensions so that similar ones are close together: the UMAP algorithm,
//! followed by a pass that spreads crowded areas so every dot can be reached.

use std::sync::atomic::{AtomicU32, Ordering};

use rayon::prelude::*;

use super::vectors::Neighbour;

pub type Point = [f32; 2];

pub const NEIGHBOURS: usize = 15;
/// The curve that turns distances on the map into similarity. These values belong to a minimum
/// distance of 0.4, which gives loose clouds rather than tight knots.
const A: f32 = 0.72;
const B: f32 = 1.22;
const NEGATIVES: usize = 5;

struct Edge {
    from: u32,
    to: u32,
    weight: f32,
}

/// Turns neighbour distances into weights that are comparable between dense and sparse areas.
fn edges(graph: &[Vec<Neighbour>], offset: usize) -> Vec<Edge> {
    let mut edges: Vec<Edge> = graph
        .par_iter()
        .enumerate()
        .flat_map_iter(|(i, neighbours)| {
            let nearest = neighbours.first().map_or(0.0, |n| n.distance);
            let target = (neighbours.len().max(2) as f32).log2();
            let (mut low, mut high) = (1e-4f32, 1e3f32);
            for _ in 0..32 {
                let middle = (low * high).sqrt();
                let sum: f32 = neighbours.iter().map(|n| (-(n.distance - nearest).max(0.0) / middle).exp()).sum();
                if sum > target { high = middle } else { low = middle }
            }
            neighbours.iter().map(move |n| {
                let own = (i + offset) as u32;
                let weight = (-(n.distance - nearest).max(0.0) / high).exp();
                Edge { from: own.min(n.index), to: own.max(n.index), weight }
            })
        })
        .collect();
    // Fold the two directions of an edge together: a + b - ab.
    edges.par_sort_unstable_by_key(|e| (e.from, e.to));
    edges.dedup_by(|b, a| {
        let same = a.from == b.from && a.to == b.to;
        if same {
            a.weight = a.weight + b.weight - a.weight * b.weight;
        }
        same
    });
    edges
}

/// Positions shared between threads. Updates may overwrite each other, which stochastic gradient
/// descent shrugs off.
struct Shared(Vec<[AtomicU32; 2]>);

impl Shared {
    fn get(&self, i: usize) -> Point {
        [0, 1].map(|d| f32::from_bits(self.0[i][d].load(Ordering::Relaxed)))
    }

    fn nudge(&self, i: usize, by: Point) {
        for d in 0..2 {
            let slot = &self.0[i][d];
            slot.store((f32::from_bits(slot.load(Ordering::Relaxed)) + by[d]).to_bits(), Ordering::Relaxed);
        }
    }
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Finds a place for the points from `settled` on, next to the ones they're like. The others stay
/// exactly where they are.
pub fn fit_in(points: &mut [Point], graph: &[Vec<Neighbour>], settled: usize) {
    let (low, high) = extent(&points[..settled], 0.01);
    let area = ((high[0] - low[0]) * (high[1] - low[1])).max(1e-6);
    let reach = (area / settled as f32).sqrt();
    let square = |a: Point, b: Point| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
    // Those with a close relative on the map first, so the others can go by them.
    let mut placed = vec![false; points.len()];
    placed[..settled].fill(true);
    let mut left: Vec<usize> = (settled..points.len()).collect();
    left.sort_by(|a, b| graph[*a].first().map_or(0.0, |n| n.distance).total_cmp(&graph[*b].first().map_or(0.0, |n| n.distance)));
    let mut rng = Rng::new(settled as u64);
    while !left.is_empty() {
        let before = left.len();
        left.retain(|i| {
            let relatives: Vec<Point> = graph[*i].iter().filter(|n| placed[n.index as usize]).take(8).map(|n| points[n.index as usize]).collect();
            // The one among them that's closest to the rest: between two groups there's nothing.
            let apart = |p: &Point| relatives.iter().map(|q| square(*p, *q).sqrt()).sum::<f32>();
            let Some(middle) = relatives.iter().min_by(|a, b| apart(a).total_cmp(&apart(b))) else {
                return true;
            };
            let angle = rng.unit() * std::f32::consts::TAU;
            let away = reach * (0.3 + 0.4 * rng.unit());
            points[*i] = [middle[0] + angle.cos() * away, middle[1] + angle.sin() * away];
            placed[*i] = true;
            false
        });
        if left.len() == before {
            // Only like each other. The place that was guessed for the first one has to do.
            placed[left.remove(0)] = true;
        }
    }
}

/// Moves `points` until neighbours are close together. Points before `settled` were laid out
/// earlier; they give way by only a tenth as much, so the map people know stays recognisable.
/// `graph` holds the neighbours of the points from `offset` on.
pub fn arrange(points: &mut [Point], graph: &[Vec<Neighbour>], offset: usize, settled: usize, epochs: usize) {
    if points.len() < 3 {
        return;
    }
    let edges = edges(graph, offset);
    let count = points.len();
    let shared = Shared(points.iter().map(|p| p.map(|x| AtomicU32::new(x.to_bits()))).collect());
    let give = |i: usize| if i < settled { 0.1f32 } else { 1.0 };
    // Everything new is an endpoint of some edge, and only the areas around new points need work.
    for epoch in 0..epochs {
        let rate = 1.0 - epoch as f32 / epochs as f32;
        edges.par_chunks(4096).enumerate().for_each(|(chunk, edges)| {
            let mut rng = Rng::new((epoch * 1_000_003 + chunk) as u64 + 1);
            for edge in edges {
                if rng.unit() > edge.weight {
                    continue;
                }
                let (from, to) = (edge.from as usize, edge.to as usize);
                let (p, q) = (shared.get(from), shared.get(to));
                let d = [p[0] - q[0], p[1] - q[1]];
                let square = d[0] * d[0] + d[1] * d[1];
                if square > 1e-10 {
                    let power = square.powf(B);
                    let pull = -2.0 * A * B * power / square / (1.0 + A * power);
                    let step = d.map(|d| (pull * d).clamp(-4.0, 4.0) * rate);
                    shared.nudge(from, step.map(|s| s * give(from)));
                    shared.nudge(to, step.map(|s| -s * give(to)));
                }
                for _ in 0..NEGATIVES {
                    let other = rng.next() as usize % count;
                    if other == from || other == to {
                        continue;
                    }
                    let (p, q) = (shared.get(from), shared.get(other));
                    let d = [p[0] - q[0], p[1] - q[1]];
                    let square = d[0] * d[0] + d[1] * d[1];
                    let push = 2.0 * B / ((0.001 + square) * (1.0 + A * square.powf(B)));
                    let step = d.map(|d| (push * d).clamp(-4.0, 4.0) * rate);
                    shared.nudge(from, step.map(|s| s * give(from)));
                }
            }
        });
    }
    for (i, point) in points.iter_mut().enumerate() {
        *point = shared.get(i);
    }
}

/// Pushes points apart that are closer than their share of the area, so dense areas open up and no
/// dot hides another. Keeps the overall arrangement. With `share` at 1 the dots end up in an even
/// grid; lower values leave some of the texture. `give` is how freely points move along each axis.
pub fn spread(points: &mut [Point], share: f32, rounds: usize, give: [f32; 2]) {
    if points.len() < 3 {
        return;
    }
    let (low, high) = extent(points, 0.01);
    let area = ((high[0] - low[0]) * (high[1] - low[1])).max(1e-6);
    let reach = (area / points.len() as f32).sqrt() * share;
    for round in 0..rounds {
        let mut order: Vec<(i32, i32, u32)> = points
            .par_iter()
            .enumerate()
            .map(|(i, p)| ((p[1] / reach).floor() as i32, (p[0] / reach).floor() as i32, i as u32))
            .collect();
        order.par_sort_unstable();
        let before: &[Point] = points;
        let moves: Vec<Point> = (0..before.len())
            .into_par_iter()
            .map(|i| {
                let p = before[i];
                let (row, column) = ((p[1] / reach).floor() as i32, (p[0] / reach).floor() as i32);
                let mut shift = [0f32; 2];
                for y in row - 1..=row + 1 {
                    let start = order.partition_point(|c| (c.0, c.1) < (y, column - 1));
                    for (_, _, other) in order[start..].iter().take_while(|c| c.0 == y && c.1 <= column + 1) {
                        let q = before[*other as usize];
                        if *other as usize == i {
                            continue;
                        }
                        let mut d = [p[0] - q[0], p[1] - q[1]];
                        if d == [0.0, 0.0] {
                            // Exactly on top of each other: part in a direction of their own.
                            let angle = i as f32 * 2.4;
                            d = [angle.cos() * reach * 1e-3, angle.sin() * reach * 1e-3];
                        }
                        let distance = (d[0] * d[0] + d[1] * d[1]).sqrt();
                        if distance < reach {
                            let push = 0.5 * (reach - distance) / distance;
                            shift[0] += d[0] * push;
                            shift[1] += d[1] * push;
                        }
                    }
                }
                let length = (shift[0] * shift[0] + shift[1] * shift[1]).sqrt();
                let limit = reach * 0.6;
                if length > limit { shift.map(|s| s * limit / length) } else { shift }
            })
            .collect();
        let ease = if round + 5 > rounds { 0.35 } else { 0.7 };
        points.par_iter_mut().zip(moves).for_each(|(p, m)| {
            p[0] += m[0] * ease * give[0];
            p[1] += m[1] * ease * give[1];
        });
    }
}

/// Stretches the crowded parts of an axis and shrinks the empty ones, without changing the order
/// of anything on it.
pub struct Opened {
    /// The share of the values below each step from `low` to `high`.
    below: Vec<f32>,
    low: f32,
    high: f32,
    /// Where `low` and `high` end up.
    to: (f32, f32),
    amount: f32,
}

impl Opened {
    /// Made for `values`, which get `room` (0 to 1) of the axis or more. With an `amount` of 1 every
    /// stretch of the axis is equally crowded; with 0 it keeps its proportions.
    /// The outermost `trim` share on each side is squeezed into a little room outside that.
    pub fn new(values: &[f32], room: f32, amount: f32, trim: f32) -> Self {
        const STEPS: usize = 256;
        let mut sorted = values.to_vec();
        sorted.sort_unstable_by(f32::total_cmp);
        let cut = (values.len() as f32 * trim) as usize;
        let (low, high) = if values.is_empty() { (0.0, 0.0) } else { (sorted[cut], sorted[values.len() - 1 - cut]) };
        if high - low < 1e-6 {
            let at = if values.is_empty() { 0.0 } else { low };
            return Self { below: vec![0.0, 1.0], low: at - 0.5, high: at + 0.5, to: (at - 0.5, at + 0.5), amount: 0.0 };
        }
        let mut counts = vec![0f32; STEPS];
        for value in values {
            counts[(((value - low) / (high - low) * STEPS as f32).max(0.0) as usize).min(STEPS - 1)] += 1.0;
        }
        let mut below = vec![0f32];
        for count in &counts {
            below.push(below.last().unwrap() + count / values.len() as f32);
        }
        let size = room.max(high - low).min(1.0);
        let middle = ((low + high) / 2.0).clamp(size / 2.0, 1.0 - size / 2.0);
        Self { below, low, high, to: (middle - size / 2.0, middle + size / 2.0), amount }
    }

    pub fn place(&self, value: f32) -> f32 {
        let share = (value - self.low) / (self.high - self.low);
        let at = share.clamp(0.0, 1.0) * (self.below.len() - 1) as f32;
        let (step, rest) = (at as usize, at.fract());
        let next = self.below[(step + 1).min(self.below.len() - 1)];
        let even = self.below[step] + (next - self.below[step]) * rest;
        let outside = share - share.clamp(0.0, 1.0);
        let outside = 0.1 * (outside * 3.0).tanh();
        self.to.0 + (self.to.1 - self.to.0) * (share.clamp(0.0, 1.0) * (1.0 - self.amount) + even * self.amount + outside)
    }
}

/// How far points are from the one closest to them, in the more crowded parts.
pub fn spacing(points: &[Point]) -> f32 {
    if points.len() < 2 {
        return 1.0;
    }
    let step = (points.len() / 200).max(1);
    let mut nearest: Vec<f32> = (0..points.len())
        .step_by(step)
        .map(|i| {
            let p = points[i];
            let squares = points.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, q)| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2));
            squares.fold(f32::MAX, f32::min).sqrt()
        })
        .collect();
    nearest.sort_unstable_by(f32::total_cmp);
    nearest[nearest.len() / 4]
}

/// The box around all points but the outermost `trim` share on each side.
pub fn extent(points: &[Point], trim: f32) -> (Point, Point) {
    let (mut low, mut high) = ([0f32; 2], [0f32; 2]);
    for d in 0..2 {
        let mut values: Vec<f32> = points.iter().map(|p| p[d]).collect();
        if values.is_empty() {
            continue;
        }
        values.sort_unstable_by(f32::total_cmp);
        let cut = (values.len() as f32 * trim) as usize;
        low[d] = values[cut];
        high[d] = values[values.len() - 1 - cut];
    }
    (low, high)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::vectors::{DIMENSIONS, Embedding, VectorIndex};

    #[test]
    fn opening_an_axis_keeps_the_order_and_uses_the_room() {
        // Most values are in a tight bunch, a few are far away.
        let values: Vec<f32> = (0..1000).map(|i| if i < 900 { 0.2 + i as f32 * 1e-5 } else { 0.5 + (i - 900) as f32 * 1e-3 }).collect();
        let opened = Opened::new(&values, 1.0, 0.8, 0.0);
        let placed: Vec<f32> = values.iter().map(|v| opened.place(*v)).collect();
        assert!(placed.windows(2).all(|w| w[0] <= w[1]));
        assert!(placed[0].abs() < 1e-4 && (placed[999] - 1.0).abs() < 1e-4);
        assert!(placed[899] - placed[0] > 0.5, "the bunch got {} of the axis", placed[899] - placed[0]);
        let same = Opened::new(&[0.0, 0.3, 1.0], 1.0, 0.0, 0.0);
        assert!((same.place(0.3) - 0.3).abs() < 1e-5);
        assert!((Opened::new(&[0.4], 1.0, 0.5, 0.0).place(0.4) - 0.4).abs() < 1e-5);
    }

    #[test]
    fn a_few_new_points_dont_move_the_others() {
        let mut rng = Rng::new(9);
        let vectors: Vec<Embedding> = (0..620)
            .map(|i| {
                let mut v = [0f32; DIMENSIONS];
                v.iter_mut().enumerate().for_each(|(d, x)| *x = rng.unit() + if d % 3 == i % 3 { 4.0 } else { 0.0 });
                v
            })
            .collect();
        let graph = VectorIndex::build(&vectors).graph(&vectors, 0, NEIGHBOURS);
        // Three groups in three places, and guesses that are far off.
        let mut points: Vec<Point> = (0..620).map(|i| [(i % 3) as f32 * 10.0 + rng.unit(), rng.unit()]).collect();
        points[600..].fill([-50.0, 50.0]);
        let before = points.clone();
        fit_in(&mut points, &graph, 600);
        assert_eq!(points[..600], before[..600]);
        assert!((600..620).all(|i| (points[i][0] - (i % 3) as f32 * 10.0 - 0.5).abs() < 1.5 && points[i][1].abs() < 2.0), "{:?}", &points[600..]);
    }

    #[test]
    fn groups_stay_together_and_nothing_overlaps() {
        let mut rng = Rng::new(3);
        let vectors: Vec<Embedding> = (0..900)
            .map(|i| {
                let mut v = [0f32; DIMENSIONS];
                v.iter_mut().enumerate().for_each(|(d, x)| *x = rng.unit() + if d % 3 == i % 3 { 4.0 } else { 0.0 });
                v
            })
            .collect();
        let graph = VectorIndex::build(&vectors).graph(&vectors, 0, NEIGHBOURS);
        let mut points: Vec<Point> = (0..900).map(|_| [rng.unit() * 10.0, rng.unit() * 10.0]).collect();
        arrange(&mut points, &graph, 0, 0, 200);
        spread(&mut points, 0.9, 30, [1.0; 2]);
        let distance = |a: Point, b: Point| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
        let mut same = 0;
        for i in 0..900 {
            let nearest = (0..900).filter(|j| *j != i).min_by(|a, b| distance(points[i], points[*a]).total_cmp(&distance(points[i], points[*b]))).unwrap();
            same += (nearest % 3 == i % 3) as usize;
            assert!(distance(points[i], points[nearest]) > 1e-3);
        }
        assert!(same > 850, "{same} of 900 next to their own kind");
    }
}
