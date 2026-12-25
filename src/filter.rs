//! Which samples are shown. Types and folders are trees whose branches can be shown or hidden at
//! any level; the closest rule wins, so "drums, but no hats, except open ones" is three clicks.

use std::collections::{HashMap, HashSet};

use crate::analysis::key::Mode;
use crate::classify::taxonomy::Kind;
use crate::library::{Library, Sample, Trait};
use crate::property::Property;
use crate::query::Query;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Show,
    Hide,
}

/// Show and hide rules on the nodes of a tree. `N` identifies a node.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeRules<N: std::hash::Hash + Eq>(HashMap<N, Rule>);

impl<N: std::hash::Hash + Eq> Default for TreeRules<N> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<N: std::hash::Hash + Eq + Copy> TreeRules<N> {
    pub fn get(&self, node: N) -> Option<Rule> {
        self.0.get(&node).copied()
    }

    /// Sets the rule, or takes it away if it was already there.
    pub fn toggle(&mut self, node: N, rule: Rule) {
        if self.0.insert(node, rule) == Some(rule) {
            self.0.remove(&node);
        }
    }

    /// The nodes got other ids, or are gone.
    pub fn follow(&mut self, to: impl Fn(N) -> Option<N>) {
        self.0 = self.0.drain().filter_map(|(node, rule)| Some((to(node)?, rule))).collect();
    }

    /// The nodes that have this rule, in no particular order.
    pub fn nodes(&self, rule: Rule) -> impl Iterator<Item = N> {
        self.0.iter().filter(move |(_, r)| **r == rule).map(|(node, _)| *node)
    }

    /// Whether there's a rule somewhere below a node.
    pub fn below(&self, node: N, parent: impl Fn(N) -> Option<N>) -> bool {
        self.0.keys().any(|k| std::iter::successors(parent(*k), |n| parent(*n)).any(|n| n == node))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Whether each of `count` nodes is shown. Parents must come before their children, or have a
    /// path to the root through `parent`.
    ///
    /// Without a rule of its own a node follows the closest one above it. If there's none, it's
    /// shown, unless a "show" rule that isn't just an exception to a "hide" says to show only
    /// certain things.
    pub fn resolve(&self, nodes: impl Iterator<Item = N>, parent: impl Fn(N) -> Option<N>) -> Vec<bool> {
        let above = |node: N| std::iter::successors(parent(node), |n| parent(*n)).find_map(|n| self.get(n));
        let only = self.0.iter().any(|(node, rule)| *rule == Rule::Show && above(*node).is_none());
        nodes.map(|node| self.get(node).or_else(|| above(node)).map_or(!only, |rule| rule == Rule::Show)).collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FormFilter {
    #[default]
    All,
    OneShots,
    Loops,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub kinds: TreeRules<Kind>,
    /// By folder id.
    pub folders: TreeRules<u32>,
    pub traits: HashMap<Trait, Rule>,
    /// Pitch classes to show. Empty shows everything.
    pub roots: Vec<u8>,
    pub mode: Option<Mode>,
    pub form: FormFilter,
    /// Inclusive limits. Samples without a value are left out.
    pub ranges: HashMap<Property, (f32, f32)>,
    /// Words that must all be in the path, and genres (see [`Query`]). A minus in front means the
    /// opposite.
    pub text: String,
    pub favourites: bool,
    pub unplayed: bool,
    pub show_duplicates: bool,
}

pub struct Outcome {
    pub visible: Vec<bool>,
    /// Without the filters: everything that isn't excluded, nor a copy of something else.
    pub present: Vec<bool>,
    pub count: usize,
    /// How many samples each type and trait would have, with every other filter applied.
    pub kind_counts: [u32; Kind::COUNT],
    pub trait_counts: [u32; Trait::ALL.len()],
    pub root_counts: [u32; 12],
}

impl Filter {
    /// Whether anything is being filtered out on request.
    pub fn is_active(&self) -> bool {
        *self != Filter { show_duplicates: self.show_duplicates, ..Filter::default() }
    }

    pub fn clear(&mut self) {
        *self = Filter { show_duplicates: self.show_duplicates, ..Filter::default() };
    }

    /// `excluded` says it for each folder.
    pub fn apply(&self, library: &Library, excluded: &[bool]) -> Outcome {
        const KIND: u8 = 1;
        const TRAIT: u8 = 2;
        const KEY: u8 = 4;
        const REST: u8 = 8;
        let kinds = self.kinds.resolve(Kind::ALL.iter().copied(), Kind::parent);
        let folders = self.folders.resolve(0..library.folders.len() as u32, |id| library.folders[id as usize].parent);
        let (mut wanted, mut unwanted) = (0u16, 0u16);
        for (what, rule) in &self.traits {
            match rule {
                Rule::Show => wanted |= what.bit(),
                Rule::Hide => unwanted |= what.bit(),
            }
        }
        let query = Query::new(&self.text, library.genres);

        let rest = |sample: &Sample| {
            folders[sample.folder as usize]
                && (!self.favourites || sample.marks.favourite)
                && (!self.unplayed || sample.marks.plays == 0)
                && match self.form {
                    FormFilter::All => true,
                    FormFilter::OneShots => !sample.is_loop(),
                    FormFilter::Loops => sample.is_loop(),
                }
                && self.ranges.iter().all(|(property, (low, high))| {
                    property.value(sample).is_some_and(|value| value >= *low && value <= *high)
                })
                && query.matches(sample)
        };
        let key = |sample: &Sample| {
            if self.roots.is_empty() && self.mode.is_none() {
                return true;
            }
            sample.key.is_some_and(|key| {
                (self.roots.is_empty() || self.roots.contains(&key.root)) && (self.mode.is_none() || key.mode == self.mode)
            })
        };

        let mut outcome = Outcome {
            visible: Vec::with_capacity(library.len()),
            present: Vec::with_capacity(library.len()),
            count: 0,
            kind_counts: [0; Kind::COUNT],
            trait_counts: [0; Trait::ALL.len()],
            root_counts: [0; 12],
        };
        // A sound whose first copy is excluded is still there if another copy isn't.
        let mut there: HashSet<u64> = HashSet::new();
        let some_out = excluded.contains(&true);
        if some_out {
            there.extend(library.samples.iter().filter(|s| !s.duplicate && !excluded[s.folder as usize]).map(|s| s.fingerprint));
        }
        let mut stands_in = |sample: &Sample| some_out && there.insert(sample.fingerprint);
        for sample in &library.samples {
            let present =
                !excluded[sample.folder as usize] && (self.show_duplicates || !sample.duplicate || stands_in(sample));
            outcome.present.push(present);
            if !present {
                outcome.visible.push(false);
                continue;
            }
            let kind = sample.kind();
            let mut fails = 0;
            fails |= if kinds[kind.index()] { 0 } else { KIND };
            fails |= if sample.traits & wanted == wanted && sample.traits & unwanted == 0 { 0 } else { TRAIT };
            fails |= if key(sample) { 0 } else { KEY };
            fails |= if rest(sample) { 0 } else { REST };
            outcome.visible.push(fails == 0);
            outcome.count += (fails == 0) as usize;
            if fails & !KIND == 0 {
                kind.lineage().for_each(|k| outcome.kind_counts[k.index()] += 1);
            }
            if fails & !TRAIT == 0 {
                for (i, what) in Trait::ALL.iter().enumerate() {
                    outcome.trait_counts[i] += sample.has(*what) as u32;
                }
            }
            if fails & !KEY == 0
                && let Some(key) = sample.key
            {
                outcome.root_counts[key.root as usize % 12] += 1;
            }
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(rules: &[(Kind, Rule)]) -> impl Fn(Kind) -> bool + use<> {
        let mut tree = TreeRules::default();
        rules.iter().for_each(|(kind, rule)| tree.toggle(*kind, *rule));
        let resolved = tree.resolve(Kind::ALL.iter().copied(), Kind::parent);
        move |kind| resolved[kind.index()]
    }

    #[test]
    fn the_closest_rule_wins() {
        let everything = shown(&[]);
        assert!(Kind::ALL.iter().all(|k| everything(*k)));

        let drums_without_hats = shown(&[(Kind::Drums, Rule::Show), (Kind::Hat, Rule::Hide)]);
        assert!(drums_without_hats(Kind::Kick) && drums_without_hats(Kind::Crash) && drums_without_hats(Kind::Drums));
        assert!(!drums_without_hats(Kind::OpenHat) && !drums_without_hats(Kind::Hat) && !drums_without_hats(Kind::Bass));

        // An exception to "no hats" doesn't mean "only open hats".
        let no_closed = shown(&[(Kind::Hat, Rule::Hide), (Kind::OpenHat, Rule::Show)]);
        assert!(no_closed(Kind::OpenHat) && no_closed(Kind::Bass) && no_closed(Kind::Kick));
        assert!(!no_closed(Kind::ClosedHat) && !no_closed(Kind::Hat));

        let both = shown(&[(Kind::Drums, Rule::Show), (Kind::Hat, Rule::Hide), (Kind::OpenHat, Rule::Show)]);
        assert!(both(Kind::OpenHat) && both(Kind::Kick) && !both(Kind::ClosedHat) && !both(Kind::Vocal));
    }

    #[test]
    fn toggling_a_rule_twice_takes_it_away() {
        let mut tree = TreeRules::default();
        tree.toggle(Kind::Kick, Rule::Show);
        tree.toggle(Kind::Kick, Rule::Hide);
        assert_eq!(tree.get(Kind::Kick), Some(Rule::Hide));
        tree.toggle(Kind::Kick, Rule::Hide);
        assert!(tree.is_empty());
    }
}
