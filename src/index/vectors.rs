//! Nearest neighbours among the samples' embeddings.
//!
//! Vectors are grouped into cells around k-means centroids. A search visits the closest cells
//! first and leaves out every cell that can't hold anything closer than what it already found (by
//! the triangle inequality), so it's exact. Building the neighbour graph for the map caps the
//! number of cells instead, which keeps it fast for huge libraries at a negligible loss.

use rayon::prelude::*;

pub const DIMENSIONS: usize = 48;
pub type Embedding = [f32; DIMENSIONS];

/// Below this many vectors a plain scan is as fast as anything.
const FLAT_LIMIT: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neighbour {
    pub index: u32,
    pub distance: f32,
}

struct Cell {
    centroid: Embedding,
    radius: f32,
    members: Vec<u32>,
    /// The members' vectors, next to each other so a scan reads memory in order.
    vectors: Vec<Embedding>,
}

#[derive(Default)]
pub struct VectorIndex {
    cells: Vec<Cell>,
    len: usize,
    /// Size when the centroids were last computed.
    trained_for: usize,
}

pub fn distance_squared(a: &Embedding, b: &Embedding) -> f32 {
    let mut sums = [0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            let d = x[i] - y[i];
            sums[i] += d * d;
        }
    }
    sums.iter().sum()
}

/// The `k` closest so far, sorted. Insertion sort beats a heap for the small `k` in use.
struct Closest {
    k: usize,
    found: Vec<Neighbour>,
}

impl Closest {
    fn worst(&self) -> f32 {
        if self.found.len() < self.k { f32::INFINITY } else { self.found[self.k - 1].distance }
    }

    fn offer(&mut self, index: u32, distance: f32) {
        if distance >= self.worst() {
            return;
        }
        if self.found.len() == self.k {
            self.found.pop();
        }
        let at = self.found.partition_point(|n| n.distance <= distance);
        self.found.insert(at, Neighbour { index, distance });
    }
}

impl VectorIndex {
    pub fn build(vectors: &[Embedding]) -> Self {
        let mut index = VectorIndex { cells: Vec::new(), len: vectors.len(), trained_for: vectors.len() };
        if vectors.is_empty() {
            return index;
        }
        let centroids = if vectors.len() < FLAT_LIMIT { vec![mean(vectors.iter())] } else { cluster(vectors) };
        let nearest: Vec<u32> = vectors.par_iter().map(|v| closest_centroid(&centroids, v)).collect();
        index.cells = centroids
            .into_iter()
            .map(|centroid| Cell { centroid, radius: 0.0, members: Vec::new(), vectors: Vec::new() })
            .collect();
        for (i, (vector, cell)) in vectors.iter().zip(nearest).enumerate() {
            index.cells[cell as usize].push(i as u32, vector);
        }
        index
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Adds the vectors past the ones already in the index. Starts over when it has outgrown its
    /// centroids.
    pub fn extend_to(&mut self, vectors: &[Embedding]) {
        if self.cells.is_empty() || vectors.len() > self.trained_for * 2 || vectors.len() < self.len {
            *self = Self::build(vectors);
            return;
        }
        let from = self.len;
        let centroids: Vec<Embedding> = self.cells.iter().map(|c| c.centroid).collect();
        let nearest: Vec<u32> = vectors[from..].par_iter().map(|v| closest_centroid(&centroids, v)).collect();
        for (i, (vector, cell)) in vectors[from..].iter().zip(nearest).enumerate() {
            self.cells[cell as usize].push((from + i) as u32, vector);
        }
        self.len = vectors.len();
    }

    /// The `k` vectors closest to `query` among those `accept` lets through, closest first.
    /// Distances are Euclidean.
    pub fn nearest(&self, query: &Embedding, k: usize, accept: impl Fn(u32) -> bool) -> Vec<Neighbour> {
        self.search(query, k, usize::MAX, accept)
    }

    fn search(&self, query: &Embedding, k: usize, probes: usize, accept: impl Fn(u32) -> bool) -> Vec<Neighbour> {
        if k == 0 {
            return Vec::new();
        }
        let mut order: Vec<(f32, &Cell)> =
            self.cells.iter().map(|cell| (distance_squared(query, &cell.centroid).sqrt(), cell)).collect();
        order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut closest = Closest { k, found: Vec::with_capacity(k + 1) };
        for (distance, cell) in order.into_iter().take(probes) {
            let bound = (distance - cell.radius).max(0.0);
            if bound * bound >= closest.worst() {
                continue;
            }
            for (index, vector) in cell.members.iter().zip(&cell.vectors) {
                let distance = distance_squared(query, vector);
                if distance < closest.worst() && accept(*index) {
                    closest.offer(*index, distance);
                }
            }
        }
        closest.found.iter_mut().for_each(|n| n.distance = n.distance.sqrt());
        closest.found
    }

    /// The `k` nearest neighbours of the vectors from `from` on, leaving out themselves.
    pub fn graph(&self, vectors: &[Embedding], from: usize, k: usize) -> Vec<Vec<Neighbour>> {
        // Cells hold about sqrt(n) vectors, so this looks at a few thousand per query at most.
        let probes = 24;
        vectors[from..]
            .par_iter()
            .enumerate()
            .map(|(i, vector)| {
                let own = (from + i) as u32;
                self.search(vector, k, probes, |index| index != own)
            })
            .collect()
    }
}

impl Cell {
    fn push(&mut self, index: u32, vector: &Embedding) {
        self.radius = self.radius.max(distance_squared(&self.centroid, vector).sqrt());
        self.members.push(index);
        self.vectors.push(*vector);
    }
}

fn mean<'a>(vectors: impl Iterator<Item = &'a Embedding>) -> Embedding {
    let mut sum = [0f32; DIMENSIONS];
    let mut count = 0;
    for vector in vectors {
        sum.iter_mut().zip(vector).for_each(|(s, v)| *s += v);
        count += 1;
    }
    sum.map(|s| s / count.max(1) as f32)
}

fn closest_centroid(centroids: &[Embedding], vector: &Embedding) -> u32 {
    let mut best = (0, f32::INFINITY);
    for (i, centroid) in centroids.iter().enumerate() {
        let distance = distance_squared(centroid, vector);
        if distance < best.1 {
            best = (i as u32, distance);
        }
    }
    best.0
}

/// A few rounds of k-means over an evenly spaced part of the vectors.
fn cluster(vectors: &[Embedding]) -> Vec<Embedding> {
    let count = (vectors.len() as f32).sqrt() as usize;
    let step = (vectors.len() / (count * 40)).max(1);
    let sample: Vec<&Embedding> = vectors.iter().step_by(step).collect();
    let mut centroids: Vec<Embedding> = (0..count).map(|i| *sample[i * sample.len() / count]).collect();
    for _ in 0..6 {
        let nearest: Vec<u32> = sample.par_iter().map(|v| closest_centroid(&centroids, v)).collect();
        let mut groups: Vec<Vec<&Embedding>> = vec![Vec::new(); count];
        for (vector, cell) in sample.iter().zip(nearest) {
            groups[cell as usize].push(vector);
        }
        for (centroid, group) in centroids.iter_mut().zip(&groups) {
            if !group.is_empty() {
                *centroid = mean(group.iter().copied());
            }
        }
    }
    centroids
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clouds(count: usize) -> Vec<Embedding> {
        let mut state = 9u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32 - 0.5
        };
        (0..count)
            .map(|i| {
                let mut v = [0f32; DIMENSIONS];
                v.iter_mut().enumerate().for_each(|(d, x)| *x = next() + if d % 7 == i % 7 { 3.0 } else { 0.0 });
                v
            })
            .collect()
    }

    fn brute(vectors: &[Embedding], query: &Embedding, k: usize, accept: impl Fn(u32) -> bool) -> Vec<u32> {
        let mut all: Vec<(f32, u32)> = vectors
            .iter()
            .enumerate()
            .filter(|(i, _)| accept(*i as u32))
            .map(|(i, v)| (distance_squared(query, v), i as u32))
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.iter().take(k).map(|(_, i)| *i).collect()
    }

    #[test]
    fn searches_are_exact_also_when_filtered_and_grown() {
        let vectors = clouds(6000);
        let mut index = VectorIndex::build(&vectors[..4000]);
        index.extend_to(&vectors);
        assert_eq!(index.len(), 6000);
        for query in vectors.iter().step_by(311) {
            for accept in [(|_| true) as fn(u32) -> bool, |i| i % 3 == 0] {
                let found: Vec<u32> = index.nearest(query, 12, accept).iter().map(|n| n.index).collect();
                assert_eq!(found, brute(&vectors, query, 12, accept));
            }
        }
    }

    #[test]
    fn the_graph_finds_nearly_every_neighbour() {
        let vectors = clouds(5000);
        let graph = VectorIndex::build(&vectors).graph(&vectors, 0, 10);
        let hits: usize = (0..5000)
            .step_by(97)
            .map(|i| {
                let truth = brute(&vectors, &vectors[i], 10, |j| j != i as u32);
                graph[i].iter().filter(|n| truth.contains(&n.index)).count()
            })
            .sum();
        assert!(hits as f32 / ((5000f32 / 97.0).ceil() * 10.0) > 0.9, "{hits}");
    }
}
