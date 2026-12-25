//! Which genres a sound would fit, going by the packs that say what they're for. For every type of
//! sound and every genre this learns what sets the genre's packs apart, and it checks itself: each
//! pack is judged by what was learned from all the others. Only what holds up for packs it hasn't
//! heard is used, so a library with no trap packs has no opinion on trap, and where a genre can't be
//! heard at all, only the names count, including those of closely related genres.

use rayon::prelude::*;

use super::genre::Genre;
use super::taxonomy::Kind;
use crate::index::vectors::{DIMENSIONS, Embedding};

/// The embedding, and a constant.
const N: usize = DIMENSIONS + 1;
const GROUPS: usize = 9;
/// How many sounds of a pack count in full. Otherwise one big pack would be all there is to a genre.
const ENOUGH: f64 = 60.0;
/// Fewer sounds than this say nothing about a pack.
const FEWEST: usize = 5;
/// How many packs have to agree on what a genre sounds like.
const PACKS: usize = 3;
/// And how many sounds they have to have together.
const SOUNDS: usize = 50;
/// The most sounds from other genres' packs that may be taken for this one. That isn't always wrong,
/// the same sounds are used in different genres, but past this the genre says little.
const STRAYS: f64 = 0.12;
/// The same for packs by a maker who also has packs of this genre. Makers have a sound of their own,
/// which is easily mistaken for that of the genre.
const STRAYS_NEARBY: f64 = 0.2;
/// The fewest of a new pack's sounds that have to be recognized.
const CAUGHT: f64 = 0.5;
/// How strongly the weights are held back.
const RESTRAINT: f64 = 0.03;

pub struct Heard<'a> {
    pub embedding: &'a Embedding,
    pub kind: Kind,
    pub pack: u32,
    /// The folder the pack is in, which tends to be who made it.
    pub maker: u32,
    /// The genres its name and folders say, as [`Genre::bit`]s.
    pub named: u64,
    /// A copy of another sound, which shouldn't count twice.
    pub copy: bool,
}

/// Types that are compared with each other. Effects and voices aren't: a riser goes with anything, and
/// what sets packs of those apart is who made them.
fn group(kind: Kind) -> Option<usize> {
    const TYPES: [&[Kind]; GROUPS] = [
        &[Kind::Kick], &[Kind::Snare], &[Kind::Clap], &[Kind::Hat], &[Kind::Cymbal], &[Kind::DrumLoop], &[Kind::Drums, Kind::Percussion],
        &[Kind::Bass], &[Kind::Melodic],
    ];
    TYPES.iter().position(|kinds| kinds.iter().any(|k| kind.is_within(*k)))
}

/// The genres each sound fits, as [`Genre::bit`]s. What its name says isn't in there.
pub fn listen(sounds: &[Heard]) -> Vec<u64> {
    let mut groups = vec![Vec::new(); GROUPS];
    let mut unheard = Vec::new();
    for (i, sound) in sounds.iter().enumerate() {
        if let Some(group) = group(sound.kind) {
            groups[group].push(i);
        } else {
            unheard.push(i);
        }
    }
    let mut found = vec![0u64; sounds.len()];
    let heard: Vec<(usize, u64)> = groups
        .par_iter()
        .flat_map(|members| {
            let group = Group::new(sounds, members);
            Genre::ALL.par_iter().flat_map_iter(move |genre| {
                let fitting = group.fitting(*genre).unwrap_or_else(|| related(sounds, members, *genre));
                fitting.into_iter().map(|i| (i, genre.bit())).collect::<Vec<_>>()
            })
        })
        .collect();
    heard.into_iter().for_each(|(i, bit)| found[i] |= bit);
    for genre in Genre::ALL {
        related(sounds, &unheard, *genre).into_iter().for_each(|i| found[i] |= genre.bit());
    }
    found
}

/// The genres that a test picks, as a set.
fn family(test: impl Fn(Genre) -> bool) -> u64 {
    Genre::ALL.iter().filter(|g| test(**g)).fold(0, |all, g| all | g.bit())
}

/// Whether a sound is from a pack of a genre that's nearly the same. Lo-fi is hip hop too, but
/// nothing like drill.
fn is_related(named: u64, genre: Genre) -> bool {
    named & family(|g| g.is_kin(genre)) != 0 && named & family(|g| g.parent().is_some() && !g.is_kin(genre) && g != genre) == 0
}

/// What can be said without listening.
fn related(sounds: &[Heard], members: &[usize], genre: Genre) -> Vec<usize> {
    members.iter().copied().filter(|i| sounds[*i].named != 0 && is_related(sounds[*i].named, genre)).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    /// From a pack of the genre, or one close to it.
    In,
    /// From a pack of another genre.
    Out,
    /// From a pack that doesn't say.
    Unknown,
}

/// Sums over some sounds, from which the weights can be worked out.
#[derive(Clone)]
struct Sums {
    products: Box<[[f64; N]; N]>,
    totals: [f64; N],
    weight: f64,
}

impl Sums {
    fn zero() -> Self {
        Self { products: Box::new([[0.0; N]; N]), totals: [0.0; N], weight: 0.0 }
    }

    fn add(&mut self, other: &Sums, times: f64) {
        self.products.iter_mut().flatten().zip(other.products.iter().flatten()).for_each(|(a, b)| *a += times * b);
        self.totals.iter_mut().zip(&other.totals).for_each(|(a, b)| *a += times * b);
        self.weight += times * other.weight;
    }
}

/// The sounds of one type, or a few related ones.
struct Group<'a> {
    sounds: &'a [Heard<'a>],
    /// The sounds in each pack.
    packs: Vec<Vec<usize>>,
    center: [f64; DIMENSIONS],
    scale: f64,
}

impl<'a> Group<'a> {
    fn new(sounds: &'a [Heard<'a>], members: &[usize]) -> Self {
        let mut packs = std::collections::BTreeMap::<u32, Vec<usize>>::new();
        members.iter().for_each(|i| packs.entry(sounds[*i].pack).or_default().push(*i));
        let count = members.len().max(1) as f64;
        let mut center = [0.0; DIMENSIONS];
        for i in members {
            center.iter_mut().zip(sounds[*i].embedding).for_each(|(c, v)| *c += *v as f64 / count);
        }
        let spread: f64 = members.iter().map(|i| center.iter().zip(sounds[*i].embedding).map(|(c, v)| (*v as f64 - c).powi(2)).sum::<f64>()).sum();
        Self { sounds, packs: packs.into_values().collect(), center, scale: (spread / count / DIMENSIONS as f64).max(1e-12).sqrt().recip() }
    }

    fn input(&self, i: usize) -> [f64; N] {
        let mut x = [1.0; N];
        for d in 0..DIMENSIONS {
            x[d] = (self.sounds[i].embedding[d] as f64 - self.center[d]) * self.scale;
        }
        x
    }

    fn sums(&self, members: &[usize]) -> Sums {
        let mut sums = Sums::zero();
        let weight = (ENOUGH / members.len() as f64).min(1.0);
        for i in members {
            let x = self.input(*i);
            for (row, a) in sums.products.iter_mut().zip(&x) {
                row.iter_mut().zip(&x).for_each(|(sum, b)| *sum += weight * a * b);
            }
            sums.totals.iter_mut().zip(&x).for_each(|(sum, a)| *sum += weight * a);
            sums.weight += weight;
        }
        sums
    }

    /// The sounds that fit a genre, if that can be told.
    fn fitting(&self, genre: Genre) -> Option<Vec<usize>> {
        // What's only related is neither one nor the other.
        let related = family(|g| g.is_kin(genre) || g.parent() == Some(genre) || genre.parent() == Some(g) || (g.parent().is_some() && g.parent() == genre.parent()));
        let side = |i: usize| {
            let named = self.sounds[i].named;
            if self.sounds[i].copy {
                Side::Unknown
            } else if named & genre.bit() != 0 || is_related(named, genre) {
                Side::In
            } else if named != 0 && named & related == 0 {
                Side::Out
            } else {
                Side::Unknown
            }
        };
        // Not worth any more work if there aren't enough packs.
        let sides: Vec<[Vec<usize>; 2]> = self
            .packs
            .iter()
            .map(|pack| [Side::In, Side::Out].map(|wanted| pack.iter().copied().filter(|i| side(*i) == wanted).collect()))
            .collect();
        let own = self.packs.iter().any(|pack| pack.iter().filter(|i| self.sounds[**i].named & genre.bit() != 0).count() >= FEWEST);
        let counting = |which: usize| sides.iter().filter(|s| s[which].len() >= FEWEST).count();
        let sounds: usize = sides.iter().map(|s| s[0].len()).sum();
        if !own || sounds < SOUNDS || counting(0) < PACKS || counting(1) < PACKS {
            return None;
        }

        let sums: Vec<[Option<Sums>; 2]> =
            sides.iter().map(|s| [0, 1].map(|which| (!s[which].is_empty()).then(|| self.sums(&s[which])))).collect();
        let mut whole = [Sums::zero(), Sums::zero()];
        for pack in &sums {
            for (all, part) in whole.iter_mut().zip(pack) {
                part.iter().for_each(|part| all.add(part, 1.0));
            }
        }
        let general = weigh(&whole)?;
        let scores: Vec<Vec<f64>> = self
            .packs
            .par_iter()
            .zip(&sums)
            .map(|(pack, sums)| {
                // As if this pack weren't there.
                let without = sums.iter().any(Option::is_some).then(|| {
                    let mut rest = whole.clone();
                    for (all, part) in rest.iter_mut().zip(sums) {
                        part.iter().for_each(|part| all.add(part, -1.0));
                    }
                    weigh(&rest)
                });
                let weights = without.flatten().unwrap_or(general);
                pack.iter().map(|i| self.input(*i).iter().zip(&weights).map(|(x, w)| x * w).sum()).collect()
            })
            .collect();

        // The scores of the packs on either side, sorted, to try limits on.
        let judged = [Side::In, Side::Out].map(|wanted| {
            let of = |(pack, scores): (&Vec<usize>, &Vec<f64>)| {
                let mut of: Vec<f64> = pack.iter().zip(scores).filter(|(i, _)| side(**i) == wanted).map(|(_, s)| *s).collect();
                of.sort_unstable_by(f64::total_cmp);
                (of.len() >= FEWEST).then_some(of)
            };
            self.packs.iter().zip(&scores).filter_map(of).collect::<Vec<_>>()
        });
        let maker = |pack: &[usize]| self.sounds[pack[0]].maker;
        let makers: Vec<u32> = self.packs.iter().zip(&sides).filter(|(_, s)| s[0].len() >= FEWEST).map(|(pack, _)| maker(pack)).collect();
        let judged_nearby: Vec<Vec<f64>> = (self.packs.iter().zip(&sides).filter(|(_, s)| s[1].len() >= FEWEST).zip(&judged[1]))
            .filter(|((pack, _), _)| makers.contains(&maker(pack)))
            .map(|(_, scores)| scores.clone())
            .collect();
        let above = |packs: &[Vec<f64>], limit: f64| {
            packs.iter().map(|s| (s.len() - s.partition_point(|v| *v <= limit)) as f64 / s.len() as f64).sum::<f64>() / packs.len() as f64
        };
        let mut best: Option<(f64, f64)> = None;
        for limit in (-40..=60).map(|step| step as f64 / 40.0) {
            let (caught, strays) = (above(&judged[0], limit), above(&judged[1], limit));
            let worth = caught - 1.5 * strays;
            let nearby = if judged_nearby.len() < 2 { 0.0 } else { above(&judged_nearby, limit) };
            if strays <= STRAYS && nearby <= STRAYS_NEARBY && caught >= CAUGHT && best.is_none_or(|b| worth > b.0) {
                best = Some((worth, limit));
            }
        }
        let (_, limit) = best?;
        Some(self.packs.iter().flatten().zip(scores.iter().flatten()).filter(|(_, score)| **score > limit).map(|(i, _)| *i).collect())
    }
}

/// The weights that come closest to 1 for the first and to -1 for the second, both counting the same.
fn weigh(sides: &[Sums; 2]) -> Option<[f64; N]> {
    if sides.iter().any(|s| s.weight < 1.0) {
        return None;
    }
    let mut matrix = Box::new([[0.0; N]; N]);
    let mut right = [0.0; N];
    for (sums, wanted) in sides.iter().zip([1.0, -1.0]) {
        matrix.iter_mut().flatten().zip(sums.products.iter().flatten()).for_each(|(m, p)| *m += p / sums.weight);
        right.iter_mut().zip(&sums.totals).for_each(|(r, t)| *r += wanted * t / sums.weight);
    }
    for (d, row) in matrix.iter_mut().enumerate() {
        row[d] += if d < DIMENSIONS { RESTRAINT } else { RESTRAINT * 1e-3 };
    }
    solve(&mut matrix, right)
}

/// Solves `matrix * x = right` for a symmetric, positive matrix (Cholesky).
fn solve(matrix: &mut [[f64; N]; N], right: [f64; N]) -> Option<[f64; N]> {
    for i in 0..N {
        for j in 0..=i {
            let known: f64 = matrix[i][..j].iter().zip(&matrix[j][..j]).map(|(a, b)| a * b).sum();
            let rest = matrix[i][j] - known;
            if i == j {
                if rest <= 0.0 || !rest.is_finite() {
                    return None;
                }
                matrix[i][i] = rest.sqrt();
            } else {
                matrix[i][j] = rest / matrix[j][j];
            }
        }
    }
    let mut x = right;
    for i in 0..N {
        let known: f64 = (0..i).map(|j| matrix[i][j] * x[j]).sum();
        x[i] = (x[i] - known) / matrix[i][i];
    }
    for i in (0..N).rev() {
        let known: f64 = (i + 1..N).map(|j| matrix[j][i] * x[j]).sum();
        x[i] = (x[i] - known) / matrix[i][i];
    }
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Packs of 30 snares. In each, `share` of the sounds lean to one side in a way that has to do
    /// with the genre, and all of them have something of the pack itself.
    fn packs(genres: &[(u64, f32)]) -> (Vec<Embedding>, Vec<(u32, u64)>) {
        let mut state = 7u64;
        let mut random = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32 - 0.5
        };
        let (mut embeddings, mut from) = (Vec::new(), Vec::new());
        for (pack, (named, lean)) in genres.iter().enumerate() {
            let own: Vec<f32> = (0..DIMENSIONS).map(|_| 0.5 * random()).collect();
            for _ in 0..30 {
                let mut embedding: Embedding = std::array::from_fn(|d| own[d] + random());
                embedding[3] += lean;
                embeddings.push(embedding);
                from.push((pack as u32, *named));
            }
        }
        (embeddings, from)
    }

    fn share(genres: &[(u64, f32)], genre: Genre) -> Vec<f32> {
        let (embeddings, from) = packs(genres);
        let sounds: Vec<Heard> =
            embeddings.iter().zip(&from).map(|(embedding, (pack, named))| Heard { embedding, kind: Kind::Snare, pack: *pack, maker: 0, named: *named, copy: false }).collect();
        let heard = listen(&sounds);
        heard.chunks(30).map(|pack| pack.iter().filter(|g| **g & genre.bit() != 0).count() as f32 / 30.0).collect()
    }

    #[test]
    fn sounds_like_those_of_a_genre_are_found_in_other_packs() {
        let (trap, house) = (Genre::Trap.bit() | Genre::HipHop.bit(), Genre::House.bit());
        let found = share(&[(trap, 1.0), (trap, 1.0), (trap, 1.0), (house, -1.0), (house, -1.0), (house, -1.0), (0, 1.0), (0, -1.0)], Genre::Trap);
        assert!(found[6] > 0.7, "a pack that doesn't say, but sounds like it: {found:?}");
        assert!(found[7] < 0.2 && found[3..6].iter().all(|s| *s < 0.3), "{found:?}");
    }

    #[test]
    fn what_cant_be_heard_isnt_guessed() {
        let (trap, house) = (Genre::Trap.bit(), Genre::House.bit());
        // The packs differ, but not in a way that has to do with the genre.
        let found = share(&[(trap, 0.0), (trap, 0.0), (trap, 0.0), (trap, 0.0), (house, 0.0), (house, 0.0), (house, 0.0), (house, 0.0), (0, 0.0)], Genre::Trap);
        assert!(found.iter().all(|s| *s == 0.0), "{found:?}");
        // One pack isn't enough to go by.
        let found = share(&[(trap, 1.0), (house, -1.0), (house, -1.0), (house, -1.0), (0, 1.0)], Genre::Trap);
        assert!(found.iter().all(|s| *s == 0.0), "{found:?}");
        assert!(listen(&[]).is_empty());
    }

    #[test]
    fn equations_are_solved() {
        let mut matrix = Box::new([[0.0; N]; N]);
        let wanted: [f64; N] = std::array::from_fn(|i| (i as f64 * 0.7).sin());
        for i in 0..N {
            for j in 0..N {
                matrix[i][j] = 0.5f64.powi(i.abs_diff(j) as i32);
            }
        }
        let right = std::array::from_fn(|i| (0..N).map(|j| matrix[i][j] * wanted[j]).sum());
        let found = solve(&mut matrix, right).unwrap();
        assert!(found.iter().zip(&wanted).all(|(a, b)| (a - b).abs() < 1e-9));
    }
}
