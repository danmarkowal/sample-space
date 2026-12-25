//! The genres sounds are used in. Packs often say which one they're for, and what those packs sound
//! like says which other sounds would fit (see [`by_ear`](super::by_ear)). A sound can have any
//! number of them: the same snare works in trap and in future bass.

use std::path::Path;

use super::names::{find, mentioned, words};
use super::taxonomy::Kind;

macro_rules! genres {
    ($($variant:ident, $label:literal, $parent:expr, [$($name:literal),*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Genre { $($variant,)* }

        impl Genre {
            /// Every genre, parents before their children.
            pub const ALL: &'static [Genre] = &[$(Genre::$variant,)*];

            pub fn label(self) -> &'static str {
                match self { $(Genre::$variant => $label,)* }
            }

            pub const fn parent(self) -> Option<Genre> {
                match self { $(Genre::$variant => $parent,)* }
            }

            /// What it's called, as [`words`] splits it.
            fn names(self) -> &'static [&'static str] {
                match self { $(Genre::$variant => &[$($name),*],)* }
            }
        }
    };
}

use Genre::*;

genres! {
    HipHop, "Hip hop", None, ["hip hop", "hiphop", "rap", "west coast", "east coast"];
    Trap, "Trap", Some(HipHop), ["trap"];
    Drill, "Drill", Some(HipHop), ["drill"];
    BoomBap, "Boom bap", Some(HipHop), ["boom bap", "boombap"];
    LoFi, "Lo-fi", Some(HipHop), ["lo fi", "lofi"];
    Phonk, "Phonk", Some(HipHop), ["phonk"];
    RnB, "R&B", None, ["r b", "rnb", "rn b", "r n b"];
    House, "House", None, ["house"];
    DeepHouse, "Deep house", Some(House), ["deep house"];
    TechHouse, "Tech house", Some(House), ["tech house"];
    FutureHouse, "Future house", Some(House), ["future house"];
    BassHouse, "Bass house", Some(House), ["bass house"];
    ProgressiveHouse, "Progressive house", Some(House), ["progressive house", "prog house"];
    ElectroHouse, "Electro house", Some(House), ["electro house"];
    Techno, "Techno", None, ["techno"];
    Trance, "Trance", None, ["trance"];
    Psytrance, "Psytrance", Some(Trance), ["psytrance", "psy trance", "psy"];
    Edm, "EDM", None, ["edm", "big room", "bigroom"];
    FutureBass, "Future bass", None, ["future bass"];
    Dubstep, "Dubstep", None, ["dubstep", "dub step", "riddim", "brostep"];
    DrumAndBass, "Drum and bass", None, ["drum and bass", "drum n bass", "drum bass", "dnb", "dn b", "d n b", "d b", "neurofunk"];
    Jungle, "Jungle", Some(DrumAndBass), ["jungle"];
    Breakbeat, "Breakbeat", None, ["breakbeat", "break beat", "big beat"];
    Garage, "Garage", None, ["uk garage", "ukg", "garage", "2 step", "speed garage"];
    Grime, "Grime", None, ["grime"];
    Hardstyle, "Hardstyle", None, ["hardstyle", "hard style"];
    Hardcore, "Hardcore", None, ["hardcore", "gabber"];
    Synthwave, "Synthwave", None, ["synthwave", "synth wave", "retrowave"];
    Electro, "Electro", None, ["electro"];
    Disco, "Disco", None, ["disco"];
    Funk, "Funk", None, ["funk"];
    Soul, "Soul", None, ["soul"];
    Jazz, "Jazz", None, ["jazz"];
    Rock, "Rock", None, ["rock"];
    Pop, "Pop", None, ["pop"];
    Reggae, "Reggae", None, ["reggae"];
    Dancehall, "Dancehall", None, ["dancehall"];
    Reggaeton, "Reggaeton", None, ["reggaeton", "dembow", "moombahton"];
    Afrobeats, "Afrobeats", None, ["afrobeat", "afro"];
    Amapiano, "Amapiano", None, ["amapiano"];
    Latin, "Latin", None, ["latin"];
    Chill, "Chill", None, ["chill", "chillout", "chill out", "chillwave"];
    Ambient, "Ambient", None, ["ambient"];
    Cinematic, "Cinematic", None, ["cinematic"];
}

/// Pack codes and famous breaks. They say it in a name, but aren't what anyone calls the genre.
const TELLTALES: &[(&str, Genre)] = &[
    ("vdub", Dubstep),
    ("veh", House),
    ("vedm", Edm),
    ("amen", Jungle),
    ("think break", Jungle),
];

/// Names of genres in things that have nothing to do with them. Here lo-fi is the sound of a voice.
const NOT_GENRES: &[&str] = &[
    "lofi vocal", "lo fi vocal", "lofi phrase", "lo fi phrase", "lofi word", "lo fi word", "lofi shot", "lo fi shot", "lofi goldmine",
    "lo fi goldmine", "trap door", "drill bit",
];

impl Genre {
    pub fn bit(self) -> u64 {
        1 << self as u8
    }

    /// Also a word for something else, or one that turns up in titles and lyrics.
    fn is_ambiguous(self) -> bool {
        matches!(self, House | Garage | Rock | Pop | Drill | Jungle | Soul | Funk | Disco | Ambient | Chill | Latin | Hardcore | Cinematic)
    }

    /// The genres in a set, the most telling ones only: trap, and not that it's hip hop too.
    pub fn listed(set: u64) -> impl Iterator<Item = Genre> {
        let above = Self::ALL.iter().filter(|g| set & g.bit() != 0).filter_map(|g| g.parent()).fold(0, |all, g| all | g.bit());
        Self::ALL.iter().copied().filter(move |g| set & g.bit() != 0 && above & g.bit() == 0)
    }

    /// Genres whose sounds are nearly the same, so packs of one also say something about the other.
    /// What's sold as hip hop today is mostly made for trap.
    pub fn is_kin(self, other: Genre) -> bool {
        let modern = |g| matches!(g, HipHop | Trap | Drill);
        self != other && modern(self) && modern(other)
    }

    /// The genre with exactly this name.
    pub fn called(name: &[String]) -> Option<Genre> {
        let name = name.join(" ");
        Self::ALL.iter().copied().find(|g| g.names().contains(&name.as_str()))
    }
}

/// What everyone knows without having heard it: an 808 bass is what trap is built on.
pub fn by_convention(kind: Kind, name: &str) -> u64 {
    if kind.is_within(Kind::Bass) && name.contains("808") { HipHop.bit() | Trap.bit() | Drill.bit() } else { 0 }
}

/// The genres a path names, each with the ones it's part of. `root` is the folder the user added.
pub fn named(path: &Path, root: &Path) -> u64 {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut found = in_name(&stem, true);
    for folder in relative.parent().into_iter().flat_map(|p| p.components()) {
        found |= in_name(&folder.as_os_str().to_string_lossy(), false);
    }
    found
}

fn in_name(name: &str, file: bool) -> u64 {
    let mut words = words(name);
    let mut found = 0;
    let voids = NOT_GENRES.iter().map(|name| (*name, None));
    let genres = Genre::ALL.iter().flat_map(|g| g.names().iter().map(|name| (*name, Some((*g, g.is_ambiguous())))));
    let telltales = TELLTALES.iter().map(|(name, genre)| (*name, Some((*genre, false))));
    let mut phrases: Vec<(&str, Option<(Genre, bool)>)> = voids.chain(genres).chain(telltales).collect();
    // "Future bass" before anything that's part of it.
    phrases.sort_by_key(|(name, _)| std::cmp::Reverse(name.split(' ').count()));
    for (phrase, genre) in phrases {
        while let Some(at) = find(&words, phrase) {
            let end = at + phrase.split(' ').count();
            if let Some((genre, ambiguous)) = genre {
                // "House Drum Loop 4" is for house, "In The House" and "Rock Skate Roll" are lyrics.
                let describes = || mentioned(&words[end..]).iter().any(|kind| !kind.is_within(Kind::Vocal));
                if !file || !ambiguous || describes() {
                    found |= std::iter::successors(Some(genre), |g| g.parent()).fold(0, |all, g| all | g.bit());
                }
            }
            words[at..end].iter_mut().for_each(|word| word.clear());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genres_come_from_files_and_folders() {
        for (path, expected) in [
            ("Maker - Trap Basics/Snares/Maker - Marble Snare.wav", vec![Trap]),
            ("Maker Big Hip Hop Bundle/Kick 3.wav", vec![HipHop]),
            ("Maker - Hip-Hop Tools/MHT - Clap 02.wav", vec![HipHop]),
            ("Meadow EDM Sample Pack/Snares/Meadow Trap Snare 1 - C.wav", vec![Trap, Edm]),
            ("Wooden Guitars/Wooden Guitars - Future Bass/Chord Loop 2.wav", vec![FutureBass]),
            ("Bundle/Meadow House Top Drum Loop 4 - 128 BPM.wav", vec![House]),
            ("VDUB9/VDUB9 Snares/VDUB9 Snare 12.wav", vec![Dubstep]),
            ("XY-Smooth-DNB-Kick-Sounds/3.wav", vec![DrumAndBass]),
            ("AMEN CUTS 170 BPM/3.wav", vec![Jungle]),
            ("Deep House Basics/Kick.wav", vec![DeepHouse]),
            // Not about the genre.
            ("Maker - Raptor Sounds/Raptor Kick 4.wav", vec![]),
            ("Breaks/Some Band And Friends - Rock, Jump, Slide, Turn Pt. 1.wav", vec![]),
            ("Vocals/Someone In The House.wav", vec![]),
            ("XYZ1/XYZ1 LoFi Vocals/XYZ1 LoFi Phrase 12.wav", vec![]),
        ] {
            let set = named(&Path::new("/packs").join(path), Path::new("/packs"));
            assert_eq!(Genre::listed(set).collect::<Vec<_>>(), expected, "{path}");
        }
        // Trap is hip hop, but the folder that was added is the user's own.
        assert_ne!(named(Path::new("/packs/Trap/a.wav"), Path::new("/packs")) & HipHop.bit(), 0);
        assert_eq!(named(Path::new("/house/a.wav"), Path::new("/house")), 0);
    }

    #[test]
    fn parents_come_first_and_everything_fits_in_a_set() {
        assert!(Genre::ALL.len() <= 64);
        assert!(Genre::ALL.iter().all(|g| g.parent().is_none_or(|p| (p as u8) < *g as u8)));
    }
}
