//! The background work: loading the library, scanning folders, analysing what's new, and
//! laying out the map. The UI sends commands and picks up events whenever it draws a frame.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, select, unbounded};
use rayon::prelude::*;

use super::store::{Entry, Marks, Measured, Stamp, Store, StoreError};
use super::watch::{Due, Watch};
use super::{Prepared, Roots, prepare};
use crate::analysis::{self, ANALYSIS_VERSION};
use crate::classify::model::Model;
use crate::audio::decode::EXTENSIONS;
use crate::index::layout::{self, NEIGHBOURS, Point};
use crate::index::vectors::{Embedding, VectorIndex};

/// Files analysed between updates of the screen and the database.
const BATCH: usize = 192;
/// Between checks for folders that came or went as a whole, like the ones on a drive.
const CHECK: Duration = Duration::from_secs(5);
/// Files that changed a moment ago may still be on their way.
const SETTLING: Duration = Duration::from_millis(1500);

pub enum Event {
    /// The folders in the library: at the start, and when one was renamed.
    Roots(Roots),
    Added(Vec<Prepared>),
    /// These files are gone.
    Removed(Vec<PathBuf>),
    /// These samples have another path now, but are the same otherwise.
    Moved {
        samples: Vec<(PathBuf, Prepared)>,
        /// The folders that were renamed or moved as a whole.
        folders: Vec<(PathBuf, PathBuf)>,
    },
    /// A scan found `total` files to analyse.
    ScanStarted { total: usize },
    ScanProgress { done: usize },
    ScanFinished(Outcome),
    /// The folders that aren't there right now, like an unplugged drive. Their samples are kept.
    /// Sent when that changes, and when the user asks for a scan while there are some.
    Offline(Vec<PathBuf>),
    LaidOut(LaidOut),
    Failed(String),
}

/// What a scan did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outcome {
    pub added: usize,
    pub removed: usize,
    pub moved: usize,
    pub unreadable: usize,
    pub cancelled: bool,
}

pub struct LaidOut {
    /// For the first `points.len()` samples of the library at `revision`'s order.
    pub points: Vec<Point>,
    pub rarity: Vec<f32>,
    pub index: Arc<VectorIndex>,
    pub generation: u64,
}

enum Command {
    SetRoots(Roots),
    Rescan,
    SaveMarks(Vec<(String, Marks)>),
    SavePlaces(Vec<(String, (Point, f32))>),
}

pub struct Service {
    commands: Sender<Command>,
    layouts: Sender<LayoutJob>,
    pub events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
}

struct LayoutJob {
    embeddings: Vec<Embedding>,
    points: Vec<Point>,
    settled: usize,
    generation: u64,
}

/// Wakes the UI up when there's something new.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

impl Service {
    pub fn start(database: PathBuf, wake: Wake) -> Self {
        let (commands, command_queue) = unbounded();
        let (layouts, layout_queue) = unbounded::<LayoutJob>();
        let (events_in, events) = unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        // Apart from the UI's, and without every core, so the window stays smooth meanwhile.
        let cores = thread::available_parallelism().map_or(4, |n| n.get());
        let pool = rayon::ThreadPoolBuilder::new().num_threads(cores.saturating_sub(2).max(1)).thread_name(|i| format!("background {i}")).build();
        let pool = Arc::new(pool.expect("threads can be started"));

        let send = {
            let (events_in, wake) = (events_in.clone(), wake.clone());
            move |event| {
                let _ = events_in.send(event);
                wake();
            }
        };
        let worker = Worker { send, cancel: cancel.clone(), pool: pool.clone() };
        thread::Builder::new()
            .name("library".into())
            .spawn(move || worker.run(&database, command_queue))
            .expect("threads can be started");
        thread::Builder::new()
            .name("layout".into())
            .spawn(move || {
                while let Ok(mut job) = layout_queue.recv() {
                    // Only the latest request matters.
                    while let Ok(newer) = layout_queue.try_recv() {
                        job = newer;
                    }
                    let _ = events_in.send(Event::LaidOut(pool.install(|| lay_out(job))));
                    wake();
                }
            })
            .expect("threads can be started");
        Self { commands, layouts, events, cancel }
    }

    pub fn set_roots(&self, roots: Roots) {
        self.cancel.store(true, Ordering::Relaxed);
        let _ = self.commands.send(Command::SetRoots(roots));
    }

    pub fn rescan(&self) {
        let _ = self.commands.send(Command::Rescan);
    }

    /// Stops the scan. What's been analysed so far is kept.
    pub fn cancel_scan(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn save_marks(&self, marks: Vec<(String, Marks)>) {
        let _ = self.commands.send(Command::SaveMarks(marks));
    }

    pub fn save_places(&self, places: Vec<(String, (Point, f32))>) {
        let _ = self.commands.send(Command::SavePlaces(places));
    }

    pub fn lay_out(&self, embeddings: Vec<Embedding>, points: Vec<Point>, settled: usize, generation: u64) {
        let _ = self.layouts.send(LayoutJob { embeddings, points, settled, generation });
    }
}

fn lay_out(job: LayoutJob) -> LaidOut {
    let LayoutJob { embeddings, mut points, settled, generation } = job;
    let index = VectorIndex::build(&embeddings);
    let graph = index.graph(&embeddings, 0, NEIGHBOURS);
    let count = points.len();
    if settled < count && (count - settled) * 20 < count {
        // A few more samples find their place among the others, which stay where they are.
        layout::fit_in(&mut points, &graph, settled);
    } else if settled < count {
        // A lot of them reshape the map.
        let mostly_new = settled * 2 < count;
        let epochs = if mostly_new { 250 } else { 80 };
        layout::arrange(&mut points, &graph, 0, if mostly_new { 0 } else { settled }, epochs);
        layout::spread(&mut points, 0.8, if mostly_new { 24 } else { 10 }, [1.0; 2]);
    }

    // Rare sounds are far from even their closest neighbours. Exact copies don't count as company.
    let distances: Vec<f32> = graph
        .par_iter()
        .map(|neighbours| {
            let others: Vec<f32> = neighbours.iter().map(|n| n.distance).filter(|d| *d > 1e-4).take(8).collect();
            others.iter().sum::<f32>() / others.len().max(1) as f32
        })
        .collect();
    let mut order: Vec<u32> = (0..count as u32).collect();
    order.par_sort_unstable_by(|a, b| distances[*a as usize].total_cmp(&distances[*b as usize]));
    let mut rarity = vec![0f32; count];
    for (rank, i) in order.iter().enumerate() {
        rarity[*i as usize] = rank as f32 / (count.max(2) - 1) as f32;
    }
    LaidOut { points, rarity, index: Arc::new(index), generation }
}

struct Worker<F> {
    send: F,
    cancel: Arc<AtomicBool>,
    pool: Arc<rayon::ThreadPool>,
}

/// What the library's thread keeps track of.
struct Shelf {
    store: Store,
    roots: Roots,
    /// Every file that's been analysed.
    known: HashMap<String, Stamp>,
    /// What was left to do when the user stopped a scan. Only asking for it goes on with these.
    stopped: HashMap<PathBuf, Stamp>,
    offline: Vec<PathBuf>,
    watch: Watch,
    /// Folders elsewhere that links lead to.
    linked: Vec<PathBuf>,
    due: Due,
}

impl Shelf {
    fn offline(&self) -> Vec<PathBuf> {
        self.roots.folders.iter().filter(|root| !root.is_dir()).cloned().collect()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Reason {
    /// The user wants it, or the app has just started.
    Asked,
    Noticed,
}

impl<F: Fn(Event) + Sync> Worker<F> {
    fn run(&self, database: &Path, commands: Receiver<Command>) {
        let store = match Store::open(database) {
            Ok(store) => store,
            Err(error) => {
                (self.send)(Event::Failed(format!("Couldn't open the library: {error}")));
                return;
            }
        };
        let roots = Roots {
            folders: store.setting("roots").unwrap_or_default(),
            removed: store.setting("removed").unwrap_or_default(),
        };
        (self.send)(Event::Roots(roots.clone()));
        let known = self.pool.install(|| self.load(&store, &roots));
        let mut shelf = Shelf {
            store,
            roots,
            known,
            stopped: HashMap::new(),
            offline: Vec::new(),
            watch: Watch::new(),
            linked: Vec::new(),
            due: Due::default(),
        };
        self.scan(&mut shelf, Reason::Asked);

        loop {
            let wait = shelf.due.at().map_or(CHECK, |at| at.saturating_duration_since(Instant::now()).min(CHECK));
            select! {
                recv(commands) -> command => match command {
                    Ok(command) => self.follow(&mut shelf, command),
                    Err(_) => return,
                },
                recv(shelf.watch.changes) -> change => match change {
                    Ok(()) => shelf.due.changed(Instant::now()),
                    // There's nobody watching.
                    Err(_) => thread::sleep(wait),
                },
                default(wait) => {
                    if shelf.due.at().is_some_and(|at| at <= Instant::now()) {
                        self.scan(&mut shelf, Reason::Noticed);
                    } else if shelf.due.at().is_none() && shelf.offline() != shelf.offline {
                        shelf.due.changed(Instant::now());
                    }
                }
            }
        }
    }

    fn follow(&self, shelf: &mut Shelf, command: Command) {
        let result = match command {
            Command::SetRoots(new) => {
                let outside: Vec<String> = shelf.known.keys().filter(|path| new.of(Path::new(path)).is_none()).cloned().collect();
                outside.iter().for_each(|path| {
                    shelf.known.remove(path);
                });
                if !outside.is_empty() {
                    (self.send)(Event::Removed(outside.iter().map(PathBuf::from).collect()));
                }
                shelf.roots = new;
                let result = save_roots(&shelf.store, &shelf.roots).and_then(|()| shelf.store.remove_entries(&outside));
                self.scan(shelf, Reason::Asked);
                result
            }
            Command::Rescan => {
                self.scan(shelf, Reason::Asked);
                Ok(())
            }
            Command::SaveMarks(marks) => shelf.store.put_marks(&marks),
            Command::SavePlaces(places) => shelf.store.put_places(&places),
        };
        self.check(result);
    }

    fn check(&self, saved: Result<(), StoreError>) {
        if let Err(error) = saved {
            (self.send)(Event::Failed(format!("Couldn't save the library: {error}")));
        }
    }

    /// Everything that's been analysed before.
    fn load(&self, store: &Store, roots: &Roots) -> HashMap<String, Stamp> {
        let entries = match store.entries() {
            Ok(entries) => entries,
            Err(error) => {
                (self.send)(Event::Failed(format!("Couldn't read the library: {error}")));
                return HashMap::new();
            }
        };
        let marks = store.marks().unwrap_or_default();
        self.check(store.use_model(Model::mark()));
        let places = store.places().unwrap_or_default();
        let known = entries.iter().map(|(path, entry)| (path.clone(), entry.stamp)).collect();
        let prepared: Vec<Prepared> = entries
            .into_par_iter()
            .filter_map(|(path, entry)| {
                let measured = entry.measured.filter(|m| entry.stamp.version == ANALYSIS_VERSION && m.features.len() == analysis::FEATURE_COUNT)?;
                let file = Path::new(&path);
                let root = roots.of(file)?;
                Some(prepare(file, root, measured, marks.get(&path).copied().unwrap_or_default(), places.get(&path).copied()))
            })
            .collect();
        if !prepared.is_empty() {
            (self.send)(Event::Added(prepared));
        }
        known
    }

    /// Compares the folders with what's known, and analyses what's new or changed.
    fn scan(&self, shelf: &mut Shelf, reason: Reason) {
        self.pool.install(|| self.look(shelf, reason));
    }

    fn look(&self, shelf: &mut Shelf, reason: Reason) {
        self.cancel.store(false, Ordering::Relaxed);
        let started = Instant::now();
        let offline = shelf.offline();
        if offline != shelf.offline || !offline.is_empty() && reason == Reason::Asked {
            (self.send)(Event::Offline(offline.clone()));
        }
        // From before looking, so that nothing that happens meanwhile is missed.
        self.watch(shelf, &offline);
        let online: Vec<&PathBuf> = shelf.roots.folders.iter().filter(|root| !offline.contains(root)).collect();
        let listings: Vec<Listing> = online.par_iter().map(|root| list(root)).collect();
        // A drive that was unplugged just now looks empty.
        let online: Vec<&PathBuf> = online.into_iter().filter(|root| root.is_dir()).collect();
        let mut listing = Listing::default();
        for one in listings {
            listing.files.extend(one.files);
            listing.unknown.extend(one.unknown);
            listing.linked.extend(one.linked);
        }
        let present: HashSet<&str> = listing.files.iter().filter_map(|(path, _)| path.to_str()).collect();
        let mut gone: Vec<String> = shelf
            .known
            .keys()
            .filter(|path| !present.contains(path.as_str()))
            .filter(|path| online.iter().any(|root| Path::new(path).starts_with(root)))
            .filter(|path| !listing.unknown.iter().any(|folder| Path::new(path).starts_with(folder)))
            .cloned()
            .collect();
        let mut seen = HashSet::new();
        let mut fresh: Vec<(PathBuf, Stamp)> = listing
            .files
            .into_iter()
            .filter(|(path, stamp)| path.to_str().is_some_and(|text| shelf.known.get(text) != Some(stamp)))
            .filter(|(path, _)| shelf.roots.of(path).is_some() && seen.insert(path.clone()))
            .collect();
        shelf.offline = offline;
        listing.linked.sort();
        let more_to_watch = listing.linked != shelf.linked;
        if more_to_watch {
            shelf.linked = listing.linked;
            let offline = shelf.offline.clone();
            self.watch(shelf, &offline);
        }
        shelf.due.looked(Instant::now(), started.elapsed());
        if more_to_watch {
            shelf.due.changed(Instant::now());
        }

        let moved = if gone.is_empty() || fresh.is_empty() { 0 } else { self.follow_moves(shelf, &mut gone, &mut fresh) };
        if !gone.is_empty() {
            gone.iter().for_each(|path| {
                shelf.known.remove(path);
            });
            self.check(shelf.store.remove_entries(&gone));
            (self.send)(Event::Removed(gone.iter().map(PathBuf::from).collect()));
        }
        match reason {
            Reason::Asked => shelf.stopped.clear(),
            Reason::Noticed => {
                fresh.retain(|(path, stamp)| shelf.stopped.get(path) != Some(stamp));
                let before = fresh.len();
                fresh.retain(|(path, _)| !is_settling(path));
                if fresh.len() < before {
                    shelf.due.changed(Instant::now());
                }
            }
        }
        let mut outcome = Outcome { removed: gone.len(), moved, ..Outcome::default() };
        if !fresh.is_empty() {
            self.analyse(shelf, &fresh, &mut outcome);
        }
        (self.send)(Event::ScanFinished(outcome));
    }

    fn watch(&self, shelf: &mut Shelf, offline: &[PathBuf]) {
        let folders = shelf.roots.folders.iter().filter(|root| !offline.contains(root)).chain(&shelf.linked);
        let failed = shelf.watch.set(folders.cloned());
        if !failed.is_empty() {
            let names: Vec<String> = failed.iter().map(|folder| folder.display().to_string()).collect();
            (self.send)(Event::Failed(format!("Changes in {} won't show up by themselves", names.join(", "))));
        }
    }

    /// Finds the files that are gone from one place and new in another, and takes along what's
    /// known about them. Returns how many there are; they're neither `gone` nor `fresh` anymore.
    fn follow_moves(&self, shelf: &mut Shelf, gone: &mut Vec<String>, fresh: &mut Vec<(PathBuf, Stamp)>) -> usize {
        let new: Vec<(PathBuf, Stamp)> = fresh.iter().filter(|(path, _)| path.to_str().is_some_and(|p| !shelf.known.contains_key(p))).cloned().collect();
        let old: Vec<(PathBuf, Stamp)> = gone.iter().map(|path| (PathBuf::from(path), shelf.known[path])).collect();
        let pairs = pair_up(&old, &new);
        if pairs.is_empty() {
            return 0;
        }
        let mut entries: HashMap<String, Entry> = match shelf.store.some_entries(pairs.iter().filter_map(|(old, _)| old.to_str())) {
            Ok(entries) => entries,
            Err(_) => return 0,
        };
        let moves: Vec<(PathBuf, PathBuf, Entry)> = pairs
            .into_iter()
            .filter_map(|(old, new)| {
                let entry = entries.remove(old.to_str()?)?;
                Some((old, new, entry))
            })
            .collect::<Vec<_>>()
            .into_par_iter()
            .filter(|(old, new, entry)| {
                // With another name, only its sound tells for sure that it's the same one.
                old.file_name() == new.file_name() || entry.measured.as_ref().is_some_and(|m| analyze(new).is_some_and(|n| n.fingerprint == m.fingerprint))
            })
            .collect();

        let folders = renamed_folders(moves.iter().map(|(old, new, _)| (old.as_path(), new.as_path())));
        // A pack that was removed from the library stays out when a folder around it is renamed.
        let before = shelf.roots.clone();
        for removed in &mut shelf.roots.removed {
            if let Some(path) = folders.iter().find_map(|(old, new)| rebase(removed, old, new)) {
                *removed = path;
            }
        }
        if shelf.roots != before {
            self.check(save_roots(&shelf.store, &shelf.roots));
            (self.send)(Event::Roots(shelf.roots.clone()));
            fresh.retain(|(path, _)| shelf.roots.of(path).is_some());
        }

        let text = |path: &Path| path.to_string_lossy().into_owned();
        let names: Vec<(String, String)> = moves.iter().map(|(old, new, _)| (text(old), text(new))).collect();
        self.check(shelf.store.move_entries(&names));
        let (from, to): (HashSet<&str>, HashSet<&str>) = names.iter().map(|(old, new)| (old.as_str(), new.as_str())).unzip();
        gone.retain(|path| !from.contains(path.as_str()));
        fresh.retain(|(path, _)| path.to_str().is_none_or(|path| !to.contains(path)));
        for (old, new) in &names {
            if let Some(stamp) = shelf.known.remove(old) {
                shelf.known.insert(new.clone(), stamp);
            }
        }
        let marks = shelf.store.marks().unwrap_or_default();
        let places = shelf.store.places().unwrap_or_default();
        let count = moves.len();
        let samples: Vec<(PathBuf, Prepared)> = moves
            .into_par_iter()
            .filter_map(|(old, new, entry)| {
                let path = text(&new);
                let marks = marks.get(&path).copied().unwrap_or_default();
                let prepared = prepare(&new, shelf.roots.of(&new)?, entry.measured?, marks, places.get(&path).copied());
                Some((old, prepared))
            })
            .collect();
        (self.send)(Event::Moved { samples, folders });
        count
    }

    fn analyse(&self, shelf: &mut Shelf, fresh: &[(PathBuf, Stamp)], outcome: &mut Outcome) {
        (self.send)(Event::ScanStarted { total: fresh.len() });
        let marks = shelf.store.marks().unwrap_or_default();
        let mut done = 0;
        for batch in fresh.chunks(BATCH) {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            let entries: Vec<(String, Entry)> = batch
                .par_iter()
                .map(|(path, stamp)| {
                    let measured = analyze(path);
                    (path.to_string_lossy().into_owned(), Entry { stamp: *stamp, measured })
                })
                .collect();
            self.check(shelf.store.put_entries(&entries));
            done += entries.len();
            let unreadable: Vec<&String> = entries.iter().filter(|(_, e)| e.measured.is_none()).map(|(path, _)| path).collect();
            outcome.unreadable += unreadable.len();
            // They may have been fine before.
            let spoilt: Vec<PathBuf> = unreadable.into_iter().filter(|path| shelf.known.contains_key(*path)).map(PathBuf::from).collect();
            if !spoilt.is_empty() {
                (self.send)(Event::Removed(spoilt));
            }
            shelf.known.extend(entries.iter().map(|(path, entry)| (path.clone(), entry.stamp)));
            let prepared: Vec<Prepared> = entries
                .into_par_iter()
                .filter_map(|(path, entry)| {
                    let file = Path::new(&path);
                    Some(prepare(file, shelf.roots.of(file)?, entry.measured?, marks.get(&path).copied().unwrap_or_default(), None))
                })
                .collect();
            (self.send)(Event::Added(prepared));
            (self.send)(Event::ScanProgress { done });
        }
        outcome.added = done - outcome.unreadable;
        outcome.cancelled = done < fresh.len();
        shelf.stopped.extend(fresh[done..].iter().cloned());
    }
}

fn save_roots(store: &Store, roots: &Roots) -> Result<(), StoreError> {
    store.put_setting("roots", &roots.folders)?;
    store.put_setting("removed", &roots.removed)
}

fn is_settling(path: &Path) -> bool {
    let changed = std::fs::metadata(path).and_then(|metadata| metadata.modified());
    changed.is_ok_and(|time| time.elapsed().is_ok_and(|age| age < SETTLING))
}

/// Which of the `gone` files is which of the `new` ones. Files keep their size and time when
/// they're moved; besides that either the name has to be the same, or the folder.
fn pair_up(gone: &[(PathBuf, Stamp)], new: &[(PathBuf, Stamp)]) -> Vec<(PathBuf, PathBuf)> {
    fn group<'a, K: std::hash::Hash + Eq>(files: impl Iterator<Item = &'a (PathBuf, Stamp)>, key: impl Fn(&'a Path) -> K) -> HashMap<(Stamp, K), Vec<&'a Path>> {
        let mut groups = HashMap::<_, Vec<&Path>>::new();
        for (path, stamp) in files {
            groups.entry((*stamp, key(path))).or_default().push(path);
        }
        groups
    }
    let mut pairs = Vec::new();
    let mut taken = HashSet::<&Path>::new();
    let by_name = group(gone.iter(), |path| path.file_name());
    for (path, stamp) in new {
        let candidates = by_name.get(&(*stamp, path.file_name())).into_iter().flatten().filter(|old| !taken.contains(*old));
        // Packs can have files with the same name: the one from the most similar place it is.
        let alike = |old: &Path| old.components().rev().zip(path.components().rev()).take_while(|(a, b)| a == b).count();
        if let Some(old) = candidates.max_by_key(|old| alike(old)) {
            taken.insert(old);
            taken.insert(path);
            pairs.push((old.to_path_buf(), path.clone()));
        }
    }
    let by_folder = group(gone.iter().filter(|(path, _)| !taken.contains(path.as_path())), |path| path.parent());
    for (key, paths) in group(new.iter().filter(|(path, _)| !taken.contains(path.as_path())), |path| path.parent()) {
        if let ([path], Some([old])) = (paths.as_slice(), by_folder.get(&key).map(Vec::as_slice)) {
            pairs.push((old.to_path_buf(), path.to_path_buf()));
        }
    }
    pairs
}

/// The folders that aren't where they were, judging by the files that were in them.
fn renamed_folders<'a>(moves: impl Iterator<Item = (&'a Path, &'a Path)>) -> Vec<(PathBuf, PathBuf)> {
    let parents: HashSet<(&Path, &Path)> = moves.filter_map(|(old, new)| Some((old.parent()?, new.parent()?))).collect();
    let mut renamed = HashSet::new();
    for (mut old, mut new) in parents {
        let mut outermost = None;
        while old != new {
            if !old.exists() {
                outermost = Some((old.to_owned(), new.to_owned()));
            }
            match (old.parent(), new.parent()) {
                (Some(a), Some(b)) if old.file_name() == new.file_name() => (old, new) = (a, b),
                _ => break,
            }
        }
        renamed.extend(outermost);
    }
    let mut renamed: Vec<_> = renamed.into_iter().collect();
    // The innermost first, as they say more about what's in them.
    renamed.sort_by_key(|(old, _)| std::cmp::Reverse(old.components().count()));
    renamed
}

/// Where `path` is after the folder `old` became `new`, if it's in there.
pub fn rebase(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(old).ok()?;
    Some(if rest.as_os_str().is_empty() { new.to_owned() } else { new.join(rest) })
}

/// Analyses a file. A decoder that panics on a broken one costs that file, not the scan.
fn analyze(path: &Path) -> Option<Measured> {
    let analysis = std::panic::catch_unwind(|| analysis::analyze_file(path)).ok()?.ok()?;
    Some(Measured {
        descriptors: analysis.descriptors,
        features: analysis.features,
        wave: analysis.wave,
        fingerprint: analysis.fingerprint,
    })
}

#[derive(Default)]
struct Listing {
    files: Vec<(PathBuf, Stamp)>,
    /// Folders that can't be read right now, so there's no telling what's gone from them.
    unknown: Vec<PathBuf>,
    /// Where links to folders lead.
    linked: Vec<PathBuf>,
}

fn list(root: &Path) -> Listing {
    let mut listing = Listing::default();
    let entries = walkdir::WalkDir::new(root)
        .follow_links(true)
        .into_iter()
        // Hidden files, and the resource forks macOS leaves in zip files.
        .filter_entry(|entry| entry.depth() == 0 || !(entry.file_name().to_string_lossy().starts_with('.') || entry.file_name() == "__MACOSX"));
    for entry in entries {
        match entry {
            Ok(entry) if entry.file_type().is_dir() => {
                if entry.path_is_symlink() {
                    listing.linked.extend(entry.path().canonicalize());
                }
            }
            Ok(entry) if entry.file_type().is_file() && has_audio_extension(entry.path()) => {
                if let Ok(metadata) = std::fs::metadata(entry.path()) {
                    listing.files.push((entry.into_path(), Stamp::of(&metadata)));
                }
            }
            Ok(_) => {}
            Err(error) => listing.unknown.extend(error.path().map(Path::to_owned)),
        }
    }
    listing
}

pub(super) fn has_audio_extension(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, u64)]) -> Vec<(PathBuf, Stamp)> {
        list.iter().map(|(path, size)| (path.into(), Stamp { size: *size, modified: 7, version: 1 })).collect()
    }

    fn paired(gone: &[(&str, u64)], new: &[(&str, u64)]) -> Vec<(String, String)> {
        let mut pairs: Vec<_> =
            pair_up(&files(gone), &files(new)).iter().map(|(a, b)| (a.display().to_string(), b.display().to_string())).collect();
        pairs.sort();
        pairs
    }

    #[test]
    fn moved_files_are_recognised() {
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        // Two packs with files of the same name and size were renamed at once.
        assert_eq!(
            paired(&[("/s/A/Hats/1.wav", 5), ("/s/A/Kicks/1.wav", 5)], &[("/s/B/Kicks/1.wav", 5), ("/s/B/Hats/1.wav", 5)]),
            [pair("/s/A/Hats/1.wav", "/s/B/Hats/1.wav"), pair("/s/A/Kicks/1.wav", "/s/B/Kicks/1.wav")]
        );
        assert_eq!(paired(&[("/s/A/1.wav", 5)], &[("/s/A/one.wav", 5)]), [pair("/s/A/1.wav", "/s/A/one.wav")]);
        assert!(paired(&[("/s/A/1.wav", 5)], &[("/s/A/1b.wav", 6)]).is_empty(), "another size");
        assert!(paired(&[("/s/A/1.wav", 5)], &[("/s/B/2.wav", 5)]).is_empty(), "another name in another folder");
        assert!(paired(&[("/s/A/1.wav", 5), ("/s/A/2.wav", 5)], &[("/s/A/3.wav", 5), ("/s/A/4.wav", 5)]).is_empty(), "which is which?");
        // One file doesn't become two.
        assert_eq!(paired(&[("/s/A/1.wav", 5)], &[("/s/B/1.wav", 5), ("/s/C/1.wav", 5)]).len(), 1);
    }

    #[test]
    fn renamed_folders_are_recognised() {
        let moves = [("/nowhere/Maker/Pack/Kicks/1.wav", "/nowhere/Maker 2/Pack/Kicks/1.wav"), ("/nowhere/Maker/Pack/2.wav", "/nowhere/Maker 2/Pack/2.wav")];
        let renamed = renamed_folders(moves.iter().map(|(a, b)| (Path::new(a), Path::new(b))));
        assert_eq!(renamed, [(PathBuf::from("/nowhere/Maker"), PathBuf::from("/nowhere/Maker 2"))]);
        let (old, new) = &renamed[0];
        assert_eq!(rebase(Path::new("/nowhere/Maker/Other"), old, new), Some("/nowhere/Maker 2/Other".into()));
        assert_eq!(rebase(old, old, new).as_ref(), Some(new));
        assert_eq!(rebase(Path::new("/nowhere/Maker 3"), old, new), None);
    }
}
