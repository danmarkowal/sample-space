//! Notices when something changes in the folders of the library, with the system's help. It only
//! says that there's something to look at: comparing the folders with the library finds out what.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, bounded};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use super::service::has_audio_extension;

/// How long it has to be quiet before the folders are looked at.
const QUIET: Duration = Duration::from_millis(500);
/// While something goes on for long, like copying a big pack, they're looked at this often.
const LONGEST: Duration = Duration::from_secs(10);

pub struct Watch {
    watcher: Option<RecommendedWatcher>,
    watched: BTreeSet<PathBuf>,
    /// Gets a message when something changed. There's never more than one waiting.
    pub changes: Receiver<()>,
}

impl Watch {
    pub fn new() -> Self {
        let (changed, changes) = bounded(1);
        let watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            // After an error something may have been missed.
            if !changed.is_full() && event.as_ref().map_or(true, matters) {
                let _ = changed.try_send(());
            }
        });
        Self { watcher: watcher.ok(), watched: BTreeSet::new(), changes }
    }

    /// Watches these folders with everything in them, and no others. Returns the ones among the
    /// new ones that can't be watched.
    pub fn set(&mut self, folders: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
        let all: BTreeSet<PathBuf> = folders.collect();
        // The folders inside another one come with it.
        let wanted: BTreeSet<PathBuf> = all.iter().filter(|f| !f.ancestors().skip(1).any(|a| all.contains(a))).cloned().collect();
        let mut failed = Vec::new();
        if let Some(watcher) = &mut self.watcher {
            for folder in self.watched.difference(&wanted) {
                // It may be gone already.
                let _ = watcher.unwatch(folder);
            }
            failed.extend(wanted.difference(&self.watched).filter(|f| watcher.watch(f, RecursiveMode::Recursive).is_err()).cloned());
        } else {
            failed.extend(wanted.difference(&self.watched).cloned());
        }
        self.watched = wanted;
        failed
    }
}

/// Whether an event can be about samples. The system's and other apps' own files come and go all
/// the time, like the ones the Finder and Ableton leave next to samples.
fn matters(event: &Event) -> bool {
    if event.need_rescan() || event.paths.is_empty() {
        return true;
    }
    let hidden = |path: &Path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'));
    // What isn't there can have been a folder.
    !matches!(event.kind, EventKind::Access(_)) && event.paths.iter().any(|path| !hidden(path) && (has_audio_extension(path) || !path.is_file()))
}

/// When to look at the folders after changes.
#[derive(Default)]
pub struct Due {
    first: Option<Instant>,
    last: Option<Instant>,
    /// Not before this, so that slow folders don't keep the app busy.
    rested: Option<Instant>,
}

impl Due {
    pub fn changed(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// The folders have been looked at, which took this long.
    pub fn looked(&mut self, now: Instant, took: Duration) {
        *self = Self { rested: Some(now + took * 4), ..Self::default() };
    }

    pub fn at(&self) -> Option<Instant> {
        let at = (self.last? + QUIET).min(self.first? + LONGEST);
        Some(self.rested.map_or(at, |rested| at.max(rested)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, RemoveKind};

    #[test]
    fn only_samples_and_folders_matter() {
        let folder = std::env::temp_dir().join(format!("sample-space-watch-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("Pack v1.2")).unwrap();
        for file in [".DS_Store", "Kick.wav.asd", "Cover.jpg", "Kick.WAV"] {
            std::fs::write(folder.join(file), b"x").unwrap();
        }
        let about = |kind: EventKind, name: &str| matters(&Event::new(kind).add_path(folder.join(name)));
        let created = EventKind::Create(CreateKind::Any);
        for name in [".DS_Store", "Kick.wav.asd", "Cover.jpg"] {
            assert!(!about(created, name), "{name}");
        }
        assert!(about(created, "Kick.WAV") && about(created, "Pack v1.2"));
        assert!(about(EventKind::Remove(RemoveKind::Any), "Gone v1.3"), "this may have been a folder");
        assert!(!about(EventKind::Access(AccessKind::Any), "Kick.WAV"), "listening isn't a change");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn it_waits_for_quiet_but_not_forever() {
        let start = Instant::now();
        let after = |ms: u64| start + Duration::from_millis(ms);
        let mut due = Due::default();
        assert!(due.at().is_none());
        due.changed(start);
        due.changed(after(300));
        assert_eq!(due.at(), Some(after(800)));
        (1..60).for_each(|i| due.changed(after(300 * i)));
        assert_eq!(due.at(), Some(after(10_000)));
        due.looked(after(10_000), Duration::from_secs(2));
        assert!(due.at().is_none());
        due.changed(after(10_100));
        assert_eq!(due.at(), Some(after(18_000)), "slow folders get a rest");
    }
}
