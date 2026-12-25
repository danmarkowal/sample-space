//! The tree of sound types.

use serde::{Deserialize, Serialize};

macro_rules! kinds {
    ($($variant:ident, $key:literal, $label:literal, $parent:expr;)*) => {
        /// A type of sound. A sample can sit on any node: "Drum loop" is where loops go that are
        /// neither breaks, nor top loops, nor fills.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u8)]
        pub enum Kind { $($variant,)* }

        impl Kind {
            /// Every type, parents before their children.
            pub const ALL: &'static [Kind] = &[$(Kind::$variant,)*];

            pub const fn label(self) -> &'static str {
                match self { $(Kind::$variant => $label,)* }
            }

            /// A name that never changes, for files.
            pub const fn key(self) -> &'static str {
                match self { $(Kind::$variant => $key,)* }
            }

            pub const fn parent(self) -> Option<Kind> {
                match self { $(Kind::$variant => $parent,)* }
            }
        }
    };
}

// Only types that can be told apart by ear, checked on packs the classifier hadn't heard: with
// more of them ("pluck", "rim", "hand drum") it was the file names doing the sorting.
kinds! {
    Drums, "drums", "Drums", None;
    Kick, "kick", "Kick", Some(Kind::Drums);
    Snare, "snare", "Snare", Some(Kind::Drums);
    Clap, "clap", "Clap", Some(Kind::Drums);
    Hat, "hat", "Hat", Some(Kind::Drums);
    ClosedHat, "closed-hat", "Closed hat", Some(Kind::Hat);
    OpenHat, "open-hat", "Open hat", Some(Kind::Hat);
    Cymbal, "cymbal", "Cymbal", Some(Kind::Drums);
    Crash, "crash", "Crash", Some(Kind::Cymbal);
    Ride, "ride", "Ride", Some(Kind::Cymbal);
    Percussion, "percussion", "Percussion", Some(Kind::Drums);
    DrumLoop, "drum-loop", "Drum loop", Some(Kind::Drums);
    Break, "break", "Break", Some(Kind::DrumLoop);
    TopLoop, "top-loop", "Top loop", Some(Kind::DrumLoop);
    Fill, "fill", "Fill", Some(Kind::DrumLoop);
    Bass, "bass", "Bass", None;
    Sub, "sub", "808 and sub", Some(Kind::Bass);
    Melodic, "melodic", "Melodic", None;
    Synth, "synth", "Synth", Some(Kind::Melodic);
    Keys, "keys", "Keys and bells", Some(Kind::Melodic);
    Guitar, "guitar", "Guitar", Some(Kind::Melodic);
    Orchestral, "orchestral", "Strings and brass", Some(Kind::Melodic);
    Vocal, "vocal", "Vocal", None;
    Sung, "sung", "Sung", Some(Kind::Vocal);
    Spoken, "spoken", "Spoken", Some(Kind::Vocal);
    Chop, "chop", "Vocal chop", Some(Kind::Vocal);
    Vocoder, "vocoder", "Vocoder", Some(Kind::Vocal);
    Effect, "effect", "FX", None;
    Riser, "riser", "Riser", Some(Kind::Effect);
    Downlifter, "downlifter", "Downlifter", Some(Kind::Effect);
    Impact, "impact", "Impact", Some(Kind::Effect);
    Reverse, "reverse", "Reverse", Some(Kind::Effect);
    Ambience, "ambience", "Ambience and noise", Some(Kind::Effect);
}

/// Saved by key, so the tree can change without mixing up what's on disk.
impl Serialize for Kind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for Kind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?;
        Kind::from_key(&key).ok_or_else(|| serde::de::Error::custom(format!("there's no type called {key}")))
    }
}

impl Kind {
    pub const COUNT: usize = Kind::ALL.len();

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_key(key: &str) -> Option<Kind> {
        Kind::ALL.iter().copied().find(|kind| kind.key() == key)
    }

    /// Whether it only holds other types: every hat is a closed or an open one, but a vocal can be
    /// neither sung nor spoken.
    pub fn is_group(self) -> bool {
        matches!(self, Kind::Drums | Kind::Hat | Kind::Cymbal | Kind::Melodic)
    }

    /// The kind itself, its parent, and so on up.
    pub fn lineage(self) -> impl Iterator<Item = Kind> {
        std::iter::successors(Some(self), |kind| kind.parent())
    }

    pub fn is_within(self, ancestor: Kind) -> bool {
        self.lineage().any(|kind| kind == ancestor)
    }

    pub fn children(self) -> impl Iterator<Item = Kind> {
        Kind::ALL.iter().copied().filter(move |kind| kind.parent() == Some(self))
    }

    pub fn roots() -> impl Iterator<Item = Kind> {
        Kind::ALL.iter().copied().filter(|kind| kind.parent().is_none())
    }

    pub fn depth(self) -> usize {
        self.lineage().count() - 1
    }

    pub fn root(self) -> Kind {
        self.lineage().last().unwrap_or(self)
    }
}

/// Whether a sound plays once or is meant to repeat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Form {
    OneShot,
    Loop,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_is_sound() {
        for (index, kind) in Kind::ALL.iter().enumerate() {
            assert_eq!(kind.index(), index);
            assert_eq!(Kind::from_key(kind.key()), Some(*kind));
            assert!(kind.parent().is_none_or(|parent| parent.index() < index), "parents come first");
        }
        assert!(Kind::OpenHat.is_within(Kind::Drums) && !Kind::OpenHat.is_within(Kind::Cymbal));
        assert_eq!(Kind::OpenHat.depth(), 2);
        assert!(Kind::COUNT <= 64, "filters keep a set of kinds in a u64");
    }
}
