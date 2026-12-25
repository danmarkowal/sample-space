//! Runs the background service on a folder of synthesised sounds: scanning, reloading without
//! analysing again, noticing changes, similarity and walking.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use sample_space::classify::taxonomy::{Form, Kind};
use sample_space::filter::{Filter, Rule};
use sample_space::library::{Library, Roots};
use sample_space::library::service::{Event, Outcome, Service};
use sample_space::walk::{self, Stride};

fn write_wav(path: &Path, samples: &[f32]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut bytes = Vec::new();
    let data = samples.len() as u32 * 2;
    bytes.extend(b"RIFF");
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    for value in [1u16, 1] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(44_100u32.to_le_bytes());
    bytes.extend(88_200u32.to_le_bytes());
    for value in [2u16, 16] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(b"data");
    bytes.extend(data.to_le_bytes());
    samples.iter().for_each(|s| bytes.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    std::fs::write(path, bytes).unwrap();
}

fn kick(variant: u32) -> Vec<f32> {
    let mut phase = 0f32;
    (0..16_000)
        .map(|i| {
            let t = i as f32 / 44_100.0;
            phase += (48.0 + variant as f32 + 260.0 * (-t * 38.0).exp()) / 44_100.0;
            (phase * std::f32::consts::TAU).sin() * (-t * 9.0).exp() * 0.9
        })
        .collect()
}

fn hat(variant: u32) -> Vec<f32> {
    let mut state = 77 + variant * 1013;
    let mut last = 0f32;
    (0..6_000)
        .map(|i| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (state >> 8) as f32 / (1 << 23) as f32 - 1.0;
            let high = noise - last;
            last = noise;
            high * 0.4 * (-(i as f32) / (500.0 + 25.0 * variant as f32)).exp()
        })
        .collect()
}

struct Session {
    service: Service,
    library: Library,
    analysed: usize,
}

impl Session {
    fn open(folder: &Path) -> Self {
        Session { service: Service::start(folder.join("library.redb"), Arc::new(|| {})), library: Library::default(), analysed: 0 }
    }

    /// Handles events until a scan has finished.
    fn settle(&mut self, roots: &[PathBuf]) {
        loop {
            match self.service.events.recv_timeout(Duration::from_secs(30)).expect("the scan finishes") {
                Event::Added(batch) => self.library.add(batch, roots),
                Event::Removed(paths) => {
                    self.library.retain(|s| !paths.contains(&s.path));
                }
                Event::ScanStarted { total } => self.analysed += total,
                Event::ScanFinished(_) => break,
                Event::Failed(reason) => panic!("{reason}"),
                _ => {}
            }
        }
        self.library.refresh();
    }

    fn lay_out(&mut self) {
        let library = &mut self.library;
        self.service.lay_out(library.embeddings.clone(), library.places.clone(), library.settled, 1);
        loop {
            if let Event::LaidOut(result) = self.service.events.recv_timeout(Duration::from_secs(30)).unwrap() {
                library.places = result.points;
                library.index = result.index;
                library.settled = library.len();
                return;
            }
        }
    }
}

#[test]
fn a_library_from_scan_to_walk() {
    let folder = std::env::temp_dir().join(format!("sample-space-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let root = folder.join("Pack");
    for i in 0..30 {
        // No hints in the names: the audio has to do.
        write_wav(&root.join(format!("A/one {i}.wav")), &kick(i));
        write_wav(&root.join(format!("B/two {i}.wav")), &hat(i));
    }
    write_wav(&root.join("B/copy.wav"), &hat(3));
    write_wav(&root.join("._one.wav"), &hat(1));
    std::fs::write(root.join("broken.wav"), b"not a sound").unwrap();
    let roots = vec![root.clone()];

    let mut session = Session::open(&folder);
    session.settle(&[]);
    assert!(session.library.is_empty());
    session.service.set_roots(Roots { folders: roots.clone(), ..Roots::default() });
    session.settle(&roots);
    assert_eq!(session.analysed, 62, "every file but the hidden one");
    assert_eq!(session.library.len(), 61, "all but the broken one");
    let kinds = |library: &Library, folder: &str, kind: Kind| {
        library.samples.iter().filter(|s| s.path.parent().unwrap().ends_with(folder) && s.kind().is_within(kind)).count()
    };
    assert!(kinds(&session.library, "A", Kind::Kick) >= 25, "kicks: {}", kinds(&session.library, "A", Kind::Kick));
    assert!(kinds(&session.library, "B", Kind::Drums) >= 28);
    assert!(session.library.samples.iter().all(|s| s.verdict.form == Form::OneShot));
    assert_eq!(session.library.samples.iter().filter(|s| s.duplicate).count(), 1);

    session.lay_out();
    let library = &session.library;
    let start = library.find(&root.join("A/one 4.wav")).unwrap();
    for other in library.similar(start, 10, |_| true) {
        assert!(library.samples[other as usize].path.parent().unwrap().ends_with("A"), "kicks are like kicks");
    }

    // A walk goes on to new sounds of the same type, until there are none left.
    let mut visited = vec![start];
    let mut state = 5u32;
    let mut random = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / (1 << 24) as f32
    };
    while let Some(next) =
        walk::nudge(library, *visited.last().unwrap(), Stride { reach: 0.2, same_kind: true }, |i| !visited.contains(&i), &mut random)
    {
        assert!(!visited.contains(&next));
        visited.push(next);
    }
    let family = walk::family(library.samples[start as usize].kind());
    assert_eq!(visited.len(), library.samples.iter().filter(|s| s.kind().is_within(family)).count());

    let excluded = vec![false; library.folders.len()];
    // Hide a folder; then ask for one of its samples by name.
    let mut filter = Filter::default();
    assert_eq!(filter.apply(library, &excluded).count, 60, "duplicates are hidden");
    filter.folders.toggle(library.samples[start as usize].folder, Rule::Hide);
    assert_eq!(filter.apply(library, &excluded).count, 30);
    filter.clear();
    filter.text = "one -29".into();
    assert_eq!(filter.apply(library, &excluded).count, 29);

    // Opened again, nothing is analysed a second time, except for what changed meanwhile.
    drop(session);
    std::fs::remove_file(root.join("A/one 0.wav")).unwrap();
    write_wav(&root.join("A/new.wav"), &kick(50));
    let mut session = loop {
        // The database closes when the last session's thread notices it's gone.
        std::thread::sleep(Duration::from_millis(100));
        let session = Session::open(&folder);
        match session.service.events.recv_timeout(Duration::from_secs(10)).unwrap() {
            Event::Roots(saved) => {
                assert_eq!(saved.folders, roots);
                break session;
            }
            Event::Failed(_) => continue,
            _ => unreachable!("the roots come first"),
        }
    };
    session.settle(&roots);
    assert_eq!(session.analysed, 1);
    assert_eq!(session.library.len(), 61);
    assert!(session.library.find(&root.join("A/one 0.wav")).is_none());
    drop(session);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_stopped_scan_goes_on_only_when_asked() {
    let folder = std::env::temp_dir().join(format!("sample-space-stopped-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let root = folder.join("Pack");
    (0..5).for_each(|i| write_wav(&root.join(format!("{i}.wav")), &kick(i)));

    // Presses stop as soon as anything happens.
    let (service, stop) = (Arc::new(OnceLock::<Service>::new()), Arc::new(AtomicBool::new(true)));
    let wake = {
        let (service, stop) = (service.clone(), stop.clone());
        Arc::new(move || {
            if let Some(service) = service.get().filter(|_| stop.load(Ordering::Relaxed)) {
                service.cancel_scan();
            }
        })
    };
    let _ = service.set(Service::start(folder.join("library.redb"), wake));
    let service = service.get().unwrap();
    let finished = || loop {
        match service.events.recv_timeout(Duration::from_secs(20)).expect("the scan finishes") {
            Event::ScanFinished(outcome) if outcome != Outcome::default() => return outcome,
            Event::Failed(reason) => panic!("{reason}"),
            _ => {}
        }
    };
    service.set_roots(Roots { folders: vec![root.clone()], ..Roots::default() });
    assert_eq!(finished(), Outcome { cancelled: true, ..Outcome::default() });
    stop.store(false, Ordering::Relaxed);
    write_wav(&root.join("new.wav"), &kick(9));
    assert_eq!(finished(), Outcome { added: 1, ..Outcome::default() }, "just the new one");
    service.rescan();
    assert_eq!(finished(), Outcome { added: 5, ..Outcome::default() });
    std::fs::remove_dir_all(&folder).unwrap();
}
