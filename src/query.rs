//! What was typed into the search field. Words are looked for in names, except that genres find
//! everything that's used in them: "trap snare" also finds the snares that would fit trap in packs
//! that never mention it.

use crate::classify::genre::Genre;
use crate::classify::names;
use crate::classify::taxonomy::Kind;
use crate::library::Sample;

#[derive(Clone, Debug, PartialEq)]
enum Term {
    /// In the path, anywhere.
    Text(String),
    Genre(Genre, String),
    /// Next to a genre, a type means the type rather than the word.
    Kind(Kind, String),
    Loop,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    with: Vec<Term>,
    without: Vec<Term>,
}

impl Query {
    /// `known` has the [`Genre::bit`]s of the genres there are samples of. The others are just words.
    pub fn new(text: &str, known: u64) -> Self {
        let text = text.to_lowercase();
        let (without, with): (Vec<&str>, Vec<&str>) = text.split_whitespace().partition(|w| w.starts_with('-'));
        let genre = |name: &[String]| Genre::called(name).filter(|g| known & g.bit() != 0);
        let without = without.iter().map(|w| &w[1..]).filter(|w| !w.is_empty()).flat_map(|word| terms(&[word], &genre, false)).collect();
        Self { with: terms(&with, &genre, true), without }
    }

    /// The genre that's asked for.
    pub fn genre(&self) -> Option<Genre> {
        self.with.iter().find_map(|term| if let Term::Genre(genre, _) = term { Some(*genre) } else { None })
    }

    pub fn matches(&self, sample: &Sample) -> bool {
        self.with.iter().all(|term| term.matches(sample)) && !self.without.iter().any(|term| term.matches(sample))
    }
}

/// Finds the genres in the words, and if there are any and it's asked for, the types.
fn terms(tokens: &[&str], genre: &dyn Fn(&[String]) -> Option<Genre>, types: bool) -> Vec<Term> {
    // "hip-hop" is one token and two words.
    let split: Vec<Vec<String>> = tokens.iter().map(|token| names::words(token)).collect();
    let mut found: Vec<Option<Term>> = vec![None; tokens.len()];
    let mut used = vec![false; tokens.len()];
    let mut look = |make: &dyn Fn(&[String], String) -> Option<Term>| {
        let mut any = false;
        for length in (1..=4.min(tokens.len())).rev() {
            for at in 0..=tokens.len() - length {
                if used[at..at + length].contains(&true) {
                    continue;
                }
                if let Some(term) = make(&split[at..at + length].concat(), tokens[at..at + length].join(" ")) {
                    found[at] = Some(term);
                    used[at..at + length].fill(true);
                    any = true;
                }
            }
        }
        any
    };
    if look(&|name, text| Some(Term::Genre(genre(name)?, text))) && types {
        look(&|name, text| match names::kind_called(name) {
            Some(kind) => Some(Term::Kind(kind, text)),
            None => (name == ["loop"]).then_some(Term::Loop),
        });
    }
    let rest = (0..tokens.len()).filter(|i| !used[*i]).map(|i| Term::Text(tokens[i].to_owned()));
    let rest: Vec<Term> = rest.collect();
    found.into_iter().flatten().chain(rest).collect()
}

impl Term {
    fn matches(&self, sample: &Sample) -> bool {
        match self {
            Term::Text(text) => sample.search.contains(text.as_str()),
            Term::Genre(genre, text) => sample.genres() & genre.bit() != 0 || has_word(&sample.search, text, true),
            Term::Kind(kind, text) => {
                let name = sample.search.rsplit(['/', '\\']).next().unwrap_or_default();
                sample.kind().is_within(*kind) || has_word(name, text, false)
            }
            Term::Loop => sample.is_loop() || sample.search.contains("loop"),
        }
    }
}

/// Whether a word starts with `word`, or `whole`, is it: "rap" isn't in "raptor".
fn has_word(text: &str, word: &str, whole: bool) -> bool {
    text.match_indices(word).any(|(at, _)| {
        !text[..at].ends_with(char::is_alphanumeric) && !(whole && text[at + word.len()..].starts_with(char::is_alphanumeric))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u64 = u64::MAX;

    #[test]
    fn genres_and_types_are_recognized() {
        let text = |t: &str| Term::Text(t.into());
        let genre = |g: Genre, t: &str| Term::Genre(g, t.into());
        let kind = |k: Kind, t: &str| Term::Kind(k, t.into());
        for (typed, with, without) in [
            ("trap snare", vec![genre(Genre::Trap, "trap"), kind(Kind::Snare, "snare")], vec![]),
            ("Snares  Hip-Hop", vec![kind(Kind::Snare, "snares"), genre(Genre::HipHop, "hip-hop")], vec![]),
            ("hip hop closed hats dusty", vec![genre(Genre::HipHop, "hip hop"), kind(Kind::ClosedHat, "closed hats"), text("dusty")], vec![]),
            ("drum & bass break", vec![genre(Genre::DrumAndBass, "drum & bass"), kind(Kind::Break, "break")], vec![]),
            ("d&b loop", vec![genre(Genre::DrumAndBass, "d&b"), Term::Loop], vec![]),
            ("future bass bass", vec![genre(Genre::FutureBass, "future bass"), kind(Kind::Bass, "bass")], vec![]),
            ("deep house kick -trap -808", vec![genre(Genre::DeepHouse, "deep house"), kind(Kind::Kick, "kick")], vec![genre(Genre::Trap, "trap"), text("808")]),
            // Without a genre nothing changes.
            ("kick -808", vec![text("kick")], vec![text("808")]),
            ("xyz3 snare", vec![text("xyz3"), text("snare")], vec![]),
            ("amen", vec![text("amen")], vec![]),
            ("-", vec![], vec![]),
            ("", vec![], vec![]),
        ] {
            assert_eq!(Query::new(typed, ALL), Query { with, without }, "{typed}");
        }
        assert_eq!(Query::new("trap snare", 0), Query { with: vec![text("trap"), text("snare")], without: vec![] });
    }

    #[test]
    fn genres_are_whole_words_in_names() {
        assert!(has_word("packs/rap vocals/a", "rap", true) && has_word("a_trap-01", "trap", true));
        assert!(!has_word("raptor kick", "rap", true) && !has_word("strap", "trap", true));
        assert!(has_word("snares 01", "snare", false) && !has_word("that thing", "hat", false));
    }
}
