//! What a sample's file and folder names say about it: its type, whether it's a loop, its tempo
//! and its key. Pack makers label nearly everything, just never the same way twice.

use std::path::Path;

use super::taxonomy::{Form, Kind};
use crate::analysis::key::{Key, Mode};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NameHints {
    /// Every type the file and its folders mention, with how much each mention says. A word in a
    /// name is only a hint: "Break Your Body" is a song, and so is "Skull Snaps".
    pub mentions: Vec<(Kind, f32)>,
    /// Set when the names say so, either way.
    pub form: Option<Form>,
    pub bpm: Option<f32>,
    pub key: Option<Key>,
}

/// Phrases and the type they stand for. Longer phrases are looked for first, and use up their words:
/// "bass drum" says kick, and nothing about basses.
const PHRASES: &[(&str, Kind)] = &[
    // Things that contain the names of other things.
    ("reverse cymbal", Kind::Reverse),
    ("reverse crash", Kind::Reverse),
    ("reverse fx", Kind::Reverse),
    ("vocal reverse fx", Kind::Reverse),
    ("reversed", Kind::Reverse),
    ("reverse", Kind::Reverse),
    ("drum fill", Kind::Fill),
    ("tom fill", Kind::Fill),
    ("snare fill", Kind::Fill),
    ("snare roll", Kind::Fill),
    ("fill in", Kind::Fill),
    ("fill", Kind::Fill),
    ("buildup drum", Kind::Fill),
    ("amen break", Kind::Break),
    ("breakbeat", Kind::Break),
    ("break beat", Kind::Break),
    ("break", Kind::Break),
    ("amen", Kind::Break),
    ("top loop", Kind::TopLoop),
    ("top drum loop", Kind::TopLoop),
    ("loop top", Kind::TopLoop),
    ("hihat loop", Kind::TopLoop),
    ("hi hat loop", Kind::TopLoop),
    ("hat loop", Kind::TopLoop),
    ("shaker loop", Kind::TopLoop),
    ("hihat roll", Kind::TopLoop),
    ("percussion loop", Kind::TopLoop),
    ("percussive loop", Kind::TopLoop),
    ("perc loop", Kind::TopLoop),
    ("ride loop", Kind::TopLoop),
    ("drum loop", Kind::DrumLoop),
    ("full drum loop", Kind::DrumLoop),
    ("drumloop", Kind::DrumLoop),
    ("schlagzeug", Kind::DrumLoop),
    ("batterie", Kind::DrumLoop),
    ("beat loop", Kind::DrumLoop),
    ("house loop", Kind::DrumLoop),
    ("houseloop", Kind::DrumLoop),
    ("housebeat", Kind::DrumLoop),
    ("kick loop", Kind::DrumLoop),
    ("clap loop", Kind::DrumLoop),
    ("snare loop", Kind::DrumLoop),
    // Cymbals.
    ("closed hihat", Kind::ClosedHat),
    ("closed hi hat", Kind::ClosedHat),
    ("closed hat", Kind::ClosedHat),
    ("hihat closed", Kind::ClosedHat),
    ("hi hat closed", Kind::ClosedHat),
    ("hat closed", Kind::ClosedHat),
    ("closed hh", Kind::ClosedHat),
    ("clhat", Kind::ClosedHat),
    ("chh", Kind::ClosedHat),
    ("hhc", Kind::ClosedHat),
    ("open hihat", Kind::OpenHat),
    ("open hi hat", Kind::OpenHat),
    ("open hat", Kind::OpenHat),
    ("hihat open", Kind::OpenHat),
    ("hi hat open", Kind::OpenHat),
    ("hat open", Kind::OpenHat),
    ("open hh", Kind::OpenHat),
    ("ophat", Kind::OpenHat),
    ("ohh", Kind::OpenHat),
    ("hho", Kind::OpenHat),
    ("hihat", Kind::Hat),
    ("hi hat", Kind::Hat),
    ("hat", Kind::Hat),
    ("hh", Kind::Hat),
    ("ride cymbal", Kind::Ride),
    ("ride", Kind::Ride),
    ("crash cymbal", Kind::Crash),
    ("crash", Kind::Crash),
    ("splash", Kind::Crash),
    ("cymbal", Kind::Cymbal),
    ("cym", Kind::Cymbal),
    ("cymb", Kind::Cymbal),
    ("gong", Kind::Cymbal),
    // Drums.
    ("kick", Kind::Kick),
    ("kik", Kind::Kick),
    ("bassdrum", Kind::Kick),
    ("bass drum", Kind::Kick),
    ("bd", Kind::Kick),
    ("kickdrum", Kind::Kick),
    ("kick drum", Kind::Kick),
    ("hardkick", Kind::Kick),
    ("grosse caisse", Kind::Kick),
    ("bombo", Kind::Kick),
    ("rimshot", Kind::Percussion),
    ("rim shot", Kind::Percussion),
    ("rim", Kind::Percussion),
    ("sidestick", Kind::Percussion),
    ("side stick", Kind::Percussion),
    ("snare", Kind::Snare),
    ("snr", Kind::Snare),
    ("sd", Kind::Snare),
    ("snaredrum", Kind::Snare),
    ("snare drum", Kind::Snare),
    ("caisse claire", Kind::Snare),
    ("caja", Kind::Snare),
    ("clap", Kind::Clap),
    ("handclap", Kind::Clap),
    ("hand clap", Kind::Clap),
    ("clp", Kind::Clap),
    ("finger snap", Kind::Percussion),
    ("snap", Kind::Percussion),
    ("tom", Kind::Percussion),
    ("shaker", Kind::Percussion),
    ("shake", Kind::Percussion),
    ("tambourine", Kind::Percussion),
    ("maraca", Kind::Percussion),
    ("cabasa", Kind::Percussion),
    ("bongo", Kind::Percussion),
    ("conga", Kind::Percussion),
    ("tabla", Kind::Percussion),
    ("djembe", Kind::Percussion),
    ("percussion", Kind::Percussion),
    ("percussive", Kind::Percussion),
    ("perc", Kind::Percussion),
    ("prc", Kind::Percussion),
    ("cowbell", Kind::Percussion),
    ("clave", Kind::Percussion),
    ("woodblock", Kind::Percussion),
    ("wood block", Kind::Percussion),
    ("timbale", Kind::Percussion),
    ("guiro", Kind::Percussion),
    ("vibraslap", Kind::Percussion),
    ("castanet", Kind::Percussion),
    ("agogo", Kind::Percussion),
    ("udu", Kind::Percussion),
    ("darbuka", Kind::Percussion),
    ("taiko", Kind::Percussion),
    ("cajon", Kind::Percussion),
    ("tamb", Kind::Percussion),
    ("triangle", Kind::Percussion),
    // Voices.
    ("oneshot phrase", Kind::Melodic),
    ("one shot phrase", Kind::Melodic),
    ("vocalloop", Kind::Vocal),
    ("vocal chop", Kind::Chop),
    ("vocal arp", Kind::Chop),
    ("vox chop", Kind::Chop),
    ("vocal cut", Kind::Chop),
    ("sung phrase", Kind::Sung),
    ("sung", Kind::Sung),
    ("gesang", Kind::Sung),
    ("singing", Kind::Sung),
    ("choir", Kind::Sung),
    ("spoken word", Kind::Spoken),
    ("spoken phrase", Kind::Spoken),
    ("preacher phrase", Kind::Spoken),
    ("spoken", Kind::Spoken),
    ("speech", Kind::Spoken),
    ("quote", Kind::Spoken),
    ("dialogue", Kind::Spoken),
    ("vocal phrase", Kind::Vocal),
    ("lofi phrase", Kind::Vocal),
    ("lo fi phrase", Kind::Vocal),
    ("lo fi word", Kind::Vocal),
    ("lo fi shot", Kind::Vocal),
    ("vocoder phrase", Kind::Vocoder),
    ("phrase", Kind::Vocal),
    ("acapella", Kind::Vocal),
    ("vocoder", Kind::Vocoder),
    ("vocoded", Kind::Vocoder),
    ("vocal", Kind::Vocal),
    ("vox", Kind::Vocal),
    ("voice", Kind::Vocal),
    ("stimme", Kind::Vocal),
    ("voix", Kind::Vocal),
    ("voz", Kind::Vocal),
    ("shout", Kind::Vocal),
    ("scream", Kind::Vocal),
    ("adlib", Kind::Vocal),
    ("lofi word", Kind::Vocal),
    // Effects.
    ("tonal riser", Kind::Riser),
    ("riser", Kind::Riser),
    ("uplifter", Kind::Riser),
    ("buildup fx", Kind::Riser),
    ("rise", Kind::Riser),
    ("downlifter", Kind::Downlifter),
    ("downsweep", Kind::Downlifter),
    ("faller", Kind::Downlifter),
    ("impact", Kind::Impact),
    ("subdrop", Kind::Impact),
    ("sub drop", Kind::Impact),
    ("boom", Kind::Impact),
    ("white noise", Kind::Ambience),
    ("vinyl crackle", Kind::Ambience),
    ("vinyl", Kind::Ambience),
    ("noise", Kind::Ambience),
    ("sweep", Kind::Effect),
    ("glitch", Kind::Effect),
    ("stutter", Kind::Effect),
    ("ambience", Kind::Ambience),
    ("ambient recording", Kind::Ambience),
    ("atmosphere", Kind::Ambience),
    ("athmosphere", Kind::Ambience),
    ("athmo", Kind::Ambience),
    ("atmos", Kind::Ambience),
    ("field recording", Kind::Ambience),
    ("drone", Kind::Ambience),
    ("foley", Kind::Effect),
    ("percussive fx", Kind::Percussion),
    ("short fx", Kind::Effect),
    ("vocal fx", Kind::Vocal),
    ("fx", Kind::Effect),
    ("sfx", Kind::Effect),
    ("effect", Kind::Effect),
    ("laser", Kind::Effect),
    ("zap", Kind::Effect),
    // Pitched things.
    ("bass guitar", Kind::Bass),
    ("sub bass", Kind::Sub),
    ("808", Kind::Sub),
    ("bass", Kind::Bass),
    ("reese", Kind::Bass),
    ("bassline", Kind::Bass),
    ("subby", Kind::Bass),
    ("wub", Kind::Bass),
    ("basse", Kind::Bass),
    ("growl", Kind::Bass),
    ("wobble", Kind::Bass),
    ("guitar", Kind::Guitar),
    ("gtr", Kind::Guitar),
    ("guit", Kind::Guitar),
    ("guitarra", Kind::Guitar),
    ("guitare", Kind::Guitar),
    ("gitarre", Kind::Guitar),
    ("piano", Kind::Keys),
    ("rhode", Kind::Keys),
    ("harpsichord", Kind::Keys),
    ("klavier", Kind::Keys),
    ("xylophone", Kind::Keys),
    ("organ", Kind::Keys),
    ("clav", Kind::Keys),
    ("epiano", Kind::Keys),
    ("key loop", Kind::Keys),
    ("bell", Kind::Keys),
    ("mallet", Kind::Keys),
    ("marimba", Kind::Keys),
    ("kalimba", Kind::Keys),
    ("vibraphone", Kind::Keys),
    ("glockenspiel", Kind::Keys),
    ("music box", Kind::Keys),
    ("string", Kind::Orchestral),
    ("violin", Kind::Orchestral),
    ("viola", Kind::Orchestral),
    ("fiddle", Kind::Orchestral),
    ("orchestral", Kind::Orchestral),
    ("pizzicato", Kind::Orchestral),
    ("harp", Kind::Orchestral),
    ("cello", Kind::Orchestral),
    ("brass", Kind::Orchestral),
    ("trumpet", Kind::Orchestral),
    ("horn", Kind::Orchestral),
    ("sax", Kind::Orchestral),
    ("saxophone", Kind::Orchestral),
    ("clarinet", Kind::Orchestral),
    ("trombone", Kind::Orchestral),
    ("oboe", Kind::Orchestral),
    ("bassoon", Kind::Orchestral),
    ("tuba", Kind::Orchestral),
    ("flute", Kind::Orchestral),
    ("arpeggio", Kind::Melodic),
    ("arp", Kind::Melodic),
    ("pluck", Kind::Synth),
    ("pad", Kind::Synth),
    ("chord", Kind::Melodic),
    ("stab", Kind::Melodic),
    ("supersaw", Kind::Synth),
    ("lead", Kind::Synth),
    ("synth", Kind::Synth),
    ("synthesizer", Kind::Synth),
    ("sawtooth", Kind::Synth),
    ("moog", Kind::Synth),
    ("melodic", Kind::Melodic),
    ("melody", Kind::Melodic),
    ("melodie", Kind::Melodic),
    ("riff", Kind::Melodic),
    ("drop loop", Kind::Melodic),
    ("drum", Kind::Drums),
];

/// Genres and pack titles that mention instruments without meaning them.
const NOT_LABELS: &[&str] = &[
    "future bass", "drum and bass", "drum bass", "drum n bass", "bass house", "bass music", "drum for dubstep", "tonal kick",
    "vocal essential", "sound design", "drum rack", "voice memo", "tr 808", "808 kit", "808 drum",
];

/// Splits a name into lowercase words: "XYZ3 ClosedHihats_12" is `xyz`, `closed`, `hihat`, `12`.
pub(crate) fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut previous = ' ';
    for c in name.chars() {
        let boundary = !c.is_alphanumeric()
            || (c.is_uppercase() && previous.is_lowercase())
            || (c.is_ascii_digit() != previous.is_ascii_digit() && previous.is_alphanumeric());
        if boundary && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        }
        previous = c;
    }
    if !word.is_empty() {
        words.push(word);
    }
    for word in &mut words {
        // "Claps" to "clap", but not "bass" to "bas" or "brass" to "bras".
        if word.len() > 3 && word.ends_with("sses") {
            word.truncate(word.len() - 2);
        } else if word.len() > 3 && word.ends_with('s') && !word.ends_with("ss") && word != "atmos" {
            word.pop();
        }
    }
    words
}

pub(super) fn find(words: &[String], phrase: &str) -> Option<usize> {
    let count = phrase.split(' ').count();
    (0..(words.len() + 1).saturating_sub(count)).find(|at| phrase.split(' ').zip(&words[*at..]).all(|(a, b)| a == b))
}

/// The types a name mentions, in order.
pub(super) fn mentioned(words: &[String]) -> Vec<Kind> {
    let mut words = words.to_vec();
    let mut use_up = |phrase: &str| {
        let at = find(&words, phrase)?;
        words[at..at + phrase.split(' ').count()].iter_mut().for_each(|word| word.clear());
        Some(at)
    };
    let mut found: Vec<(usize, Kind)> = Vec::new();
    // "Tonal Kick" is a kick; the other titles say nothing about what's inside.
    for phrase in NOT_LABELS {
        if let Some(at) = use_up(phrase)
            && *phrase == "tonal kick"
        {
            found.push((at, Kind::Kick));
        }
    }
    for length in (1..=3).rev() {
        for (phrase, kind) in PHRASES.iter().filter(|(phrase, _)| phrase.split(' ').count() == length) {
            while let Some(at) = use_up(phrase) {
                found.push((at, *kind));
            }
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, kind)| kind).collect()
}

/// The type with exactly this name.
pub(crate) fn kind_called(name: &[String]) -> Option<Kind> {
    let name = name.join(" ");
    PHRASES.iter().find(|(phrase, _)| *phrase == name).map(|(_, kind)| *kind)
}

/// Reads the hints out of a path. `root` is the folder the user added: names above it are theirs
/// rather than the pack's, so they don't count.
pub fn read(path: &Path, root: &Path) -> NameHints {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut parts = vec![stem.clone()];
    parts.extend(
        relative.parent().into_iter().flat_map(|p| p.components().rev()).map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    let split: Vec<Vec<String>> = parts.iter().map(|part| words(part)).collect();

    let has = |words: &[String], options: &[&str]| words.iter().any(|w| options.contains(&w.as_str()));
    let says_bpm = split.iter().take(3).any(|words| has(words, &["bpm"]));
    let mut form = None;
    for words in split.iter().take(4) {
        let joined = |phrase: &str| find(words, phrase).is_some();
        if has(words, &["loop", "looped", "stem", "melodyloop", "hihatloop", "drumloop", "houseloop", "housebeat"]) {
            form = Some(Form::Loop);
        } else if has(words, &["oneshot", "shot", "hit", "single"]) || joined("one shot") {
            form = Some(Form::OneShot);
        }
        if form.is_some() {
            break;
        }
    }
    if form.is_none() && says_bpm {
        form = Some(Form::Loop);
    }

    let mut mentions: Vec<(Kind, f32)> = Vec::new();
    let (mut in_file, mut folder_weight) = (0, 0.8);
    for (depth, words) in split.iter().enumerate() {
        let mut kinds = mentioned(words);
        if kinds.is_empty() {
            continue;
        }
        // Drum loops are filed under loops, whichever drum they're made of.
        for kind in &mut kinds {
            if form == Some(Form::Loop) && kind.is_within(Kind::Drums) && !kind.is_within(Kind::DrumLoop) && *kind != Kind::Drums {
                let light = [Kind::Hat, Kind::Cymbal, Kind::Percussion].iter().any(|k| kind.is_within(*k));
                *kind = if light { Kind::TopLoop } else { Kind::DrumLoop };
            }
        }
        kinds.dedup();
        let last = kinds.len() - 1;
        for (i, kind) in kinds.into_iter().enumerate() {
            let weight = match depth {
                // "Vocal Break" is a break, and "Melody Loop 3 Bass" a bass: the last word is what it
                // is, the ones before describe it.
                0 => if i == last { 1.2 } else { 0.3 },
                // "Snares and Claps" could be either.
                _ => folder_weight / (last + 1) as f32,
            };
            // A folder in a folder of the same type doesn't say anything new.
            if depth < 2 || !mentions.iter().skip(in_file).any(|(known, _)| *known == kind) {
                mentions.push((kind, weight));
            }
        }
        if depth == 0 {
            in_file = mentions.len();
        } else {
            folder_weight *= 0.4;
        }
    }
    if mentions.iter().any(|(kind, weight)| kind.is_within(Kind::DrumLoop) && *weight >= 0.8) {
        form = form.or(Some(Form::Loop));
    }

    NameHints {
        mentions,
        form,
        bpm: split.iter().take(4).find_map(|words| bpm_in(words)),
        key: parts.iter().take(2).enumerate().find_map(|(depth, part)| key_in(part, depth > 0)),
    }
}

fn bpm_in(words: &[String]) -> Option<f32> {
    let at = words.iter().position(|w| w == "bpm")?;
    let number = |i: usize| words.get(i)?.parse::<f32>().ok().filter(|bpm| (50.0..=220.0).contains(bpm));
    at.checked_sub(1).and_then(number).or_else(|| number(at + 1))
}

/// "F# Min", "Amaj", "(C#)", "Root C", "- D#", "24 G". A lone letter has to look like a label,
/// since "Vocal A" and "Take B" aren't keys.
fn key_in(name: &str, folder: bool) -> Option<Key> {
    let tokens: Vec<&str> = name.split(|c: char| c.is_whitespace() || "_-.,()[]".contains(c)).filter(|t| !t.is_empty()).collect();
    let mode = |text: &str| match text.to_ascii_lowercase().as_str() {
        "maj" | "major" => Some(Mode::Major),
        "min" | "minor" => Some(Mode::Minor),
        _ if text == "m" => Some(Mode::Minor),
        _ => None,
    };
    let mut lone = None;
    for (i, token) in tokens.iter().enumerate() {
        let Some((root, rest)) = note(token) else {
            continue;
        };
        if let Some(mode) = mode(rest) {
            return Some(Key { root, mode: Some(mode) });
        }
        // An octave can follow the note: "F5".
        if !(rest.is_empty() || (rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit())) {
            continue;
        }
        if let Some(mode) = tokens.get(i + 1).and_then(|next| mode(next)) {
            return Some(Key { root, mode: Some(mode) });
        }
        let altered = token.contains('#');
        let after = i.checked_sub(1).map(|i| tokens[i].to_ascii_lowercase());
        let announced = after.as_deref().is_some_and(|w| ["root", "key", "note", "in"].contains(&w));
        let numbered = after.as_deref().is_some_and(|w| w.chars().all(|c| c.is_ascii_digit()));
        let bracketed = name.contains(&format!("({token})")) || name.contains(&format!("[{token}]"));
        let dashed = name.contains(&format!("- {token}"));
        let last = i + 1 == tokens.len();
        if announced || bracketed || (!folder && last && (altered || numbered || dashed || !rest.is_empty())) {
            lone = Some(Key { root, mode: None });
        }
    }
    lone
}

fn note(token: &str) -> Option<(u8, &str)> {
    let mut chars = token.chars();
    let letter = chars.next()?;
    let natural = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    if let Some(rest) = rest.strip_prefix(['#', '♯']) {
        Some(((natural + 1) % 12, rest))
    } else if let Some(rest) = rest.strip_prefix(['b', '♭']) {
        Some(((natural + 11) % 12, rest))
    } else {
        Some((natural, rest))
    }
}

/// A file and its folder that agree, without the pack's name adding to it.
pub const MOST_SUPPORT: f32 = 1.5;

/// How well a type fits a mention, 0 to 1.
fn agreement(mention: Kind, kind: Kind) -> f32 {
    // Names that say "vocal" don't mean that it's neither sung nor spoken.
    let unsaid = mention == Kind::Vocal && matches!(kind, Kind::Sung | Kind::Spoken);
    if kind == mention || unsaid || (kind.is_within(mention) && mention.is_group()) {
        1.0
    } else if kind.is_within(mention) {
        0.75
    } else if mention.is_within(kind) || (kind.is_within(Kind::Bass) && matches!(mention, Kind::Melodic | Kind::Synth)) {
        // Basses are filed under synths and melodies all the time.
        0.5
    } else {
        0.0
    }
}

impl NameHints {
    /// How strongly the names speak for each type, 0 to [`MOST_SUPPORT`].
    pub fn support(&self) -> [f32; Kind::COUNT] {
        let mut support = [0f32; Kind::COUNT];
        for (mention, weight) in &self.mentions {
            for kind in Kind::ALL {
                support[kind.index()] += weight * agreement(*mention, *kind);
            }
        }
        let most = support.iter().fold(0f32, |m, s| m.max(*s));
        if most > MOST_SUPPORT {
            support.iter_mut().for_each(|s| *s *= MOST_SUPPORT / most);
        }
        support
    }

    /// What the names alone would make of it.
    pub fn best(&self) -> Option<Kind> {
        let support = self.support();
        let mut best: Option<(Kind, f32)> = None;
        for (kind, _) in &self.mentions {
            // The more specific of two equals.
            let support = support[kind.index()] + 0.01 * kind.depth() as f32;
            if best.is_none_or(|b| support > b.1) {
                best = Some((*kind, support));
            }
        }
        best.map(|b| b.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hints(path: &str) -> NameHints {
        read(&Path::new("/packs").join(path), Path::new("/packs"))
    }

    #[test]
    fn types_come_from_files_and_folders() {
        for (path, kind) in [
            ("XYZ3/XYZ3 Kicks/XYZ3 Kick 165.wav", Some(Kind::Kick)),
            ("X/Cymbals/Hihats - Closed/Marble Hihat 3.wav", Some(Kind::ClosedHat)),
            ("Maker Future Bass Vol. 2/MFB2 - Reverse Cymbals/07.wav", Some(Kind::Reverse)),
            ("Maker - Future Bass Drums Vol 1/Claps/Maker Clap 030.wav", Some(Kind::Clap)),
            ("XYZ2/XYZ2 Bassdrums/XYZ2 Tonal Kick 14 5 (E).wav", Some(Kind::Kick)),
            ("Wooden/Loops/Wooden Percussion Loop 36 - 150 BPM.wav", Some(Kind::TopLoop)),
            ("Meadow/Hihat Loops/Meadow Hihat Loop 7.wav", Some(Kind::TopLoop)),
            ("Wooden Guitars/House/Chord Loops/House Chord Loop 21.wav", Some(Kind::Guitar)),
            ("XYZ2 Open Hihats - 088.wav", Some(Kind::OpenHat)),
            ("Future Bass Basics/Thing 4.wav", None),
            ("Breaks/Marble Vocal Break - 1A.wav", Some(Kind::Break)),
            ("Meadow/Melody Loops/Stems/Melody Loop 11 Stems/Meadow Melody Loop 11 - 140 BPM G# Min Vocals.wav", Some(Kind::Vocal)),
            ("Basics/Synths - One Shots/Marble Bass One Shot 39 - F.wav", Some(Kind::Bass)),
            ("Marble Edition/Cymbals/XYZ - OHH 01.wav", Some(Kind::OpenHat)),
            ("Drum Machines/TR-808 Extra/8080 0101.wav", Some(Kind::Drums)),
            ("Mein Kram/Gitarren/Gitarre 3.wav", Some(Kind::Guitar)),
            ("Batterie/Caisse Claire 2.wav", Some(Kind::Snare)),
            ("Shots/Timbales/timbales-1.wav", Some(Kind::Percussion)),
        ] {
            assert_eq!(hints(path).best(), kind, "{path}");
        }
    }

    #[test]
    fn keys_and_tempos_are_read() {
        let key = |root, mode| Some(Key { root, mode });
        for (name, expected) in [
            ("Meadow Simple Melody Loop 4 - 150 BPM C Min.wav", key(0, Some(Mode::Minor))),
            ("Marble Melody Loop 04 - 90BPM C#min.wav", key(1, Some(Mode::Minor))),
            ("Tonal Ambience 12 - Bmaj.wav", key(11, Some(Mode::Major))),
            ("XYZ2 Synth 038 (C#).wav", key(1, None)),
            ("XYZ2 - Snare 24 G.wav", key(7, None)),
            ("Marble Kick 17 - D#.wav", key(3, None)),
            ("Synth Shot 123 F5.wav", key(5, None)),
            ("Bass Bb.wav", None),
            ("Vocal Take A.wav", None),
            ("A Big Kick.wav", None),
        ] {
            assert_eq!(hints(name).key, expected, "{name}");
        }
        assert_eq!(hints("Loop 4 - 150 BPM C Min.wav").bpm, Some(150.0));
        assert_eq!(hints("XYZ2 Houseloops 128BPM/Houseloops - 184.wav").bpm, Some(128.0));
        assert_eq!(hints("X/Bass One Shots/Bass 3.wav").form, Some(Form::OneShot));
        assert_eq!(hints("X/Vocal Loops 128BPM/Vocal 3.wav").form, Some(Form::Loop));
    }
}
