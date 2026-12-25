//! Renders the interface offscreen to BMP files, to check layout, themes and animation states
//! without a window:
//!
//! ```sh
//! PREVIEW_DIR=/some/dir PREVIEW_SAMPLES=/some/samples \
//!     cargo test --release --lib render_previews -- --ignored
//! ```
//!
//! The library is kept in `PREVIEW_DIR`, so only the first run has to analyse the samples. egui's
//! triangles are rasterized in software, blending in gamma space like its own painter does.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    ClippedPrimitive, Color32, Context, DroppedFile, DroppedFileHandle, Event, HoveredFile, Id, ImageData, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, TextureId, TouchPhase, Vec2,
    ViewportCommand, ViewportId, epaint::Primitive, pos2, vec2,
};

use super::{App, Tab};
use super::map::{Axis, ColorBy};
use super::prefs::Preferences;
use super::theme::ThemeType;
use crate::classify::taxonomy::Kind;
use crate::filter::Rule;
use crate::library::service::Service;
use crate::property::Property;

const PPP: f32 = 2.0;
const FRAME: f64 = 1.0 / 60.0;

struct Image {
    width: usize,
    height: usize,
    pixels: Vec<Color32>,
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        Err("packs are folders".to_owned())
    }
}

pub(super) struct Harness {
    pub ctx: Context,
    pub app: App,
    pub size: (f32, f32),
    /// Room for the window's buttons in the top bar.
    pub inset: f32,
    pub modifiers: Modifiers,
    /// Files of another app that are dragged over the window, and dropped on it.
    pub hovered_files: Vec<PathBuf>,
    pub dropped_files: Vec<PathBuf>,
    /// What the interface asked of the window.
    pub commands: Vec<ViewportCommand>,
    time: f64,
    pointer: Pos2,
    textures: HashMap<TextureId, Image>,
    primitives: Vec<ClippedPrimitive>,
    /// How long the slowest frame took.
    pub slowest: Duration,
}

impl Harness {
    pub fn new(size: (f32, f32), database: Option<PathBuf>) -> Self {
        let ctx = Context::default();
        // Nobody wants to hear the tests.
        let prefs = Preferences { volume: 0.0, ..Preferences::default() };
        let service = database.map(|path| Service::start(path, Arc::new(|| {})));
        let app = App::with(&ctx, prefs, None, service);
        let mut harness = Self {
            ctx,
            app,
            size,
            inset: 0.0,
            modifiers: Modifiers::NONE,
            hovered_files: Vec::new(),
            dropped_files: Vec::new(),
            commands: Vec::new(),
            time: 10.0,
            pointer: Pos2::ZERO,
            textures: HashMap::new(),
            primitives: Vec::new(),
            slowest: Duration::ZERO,
        };
        // A pointer that teleports onto a widget looks to egui like it has rested there forever.
        // Real ones arrive from somewhere; start this one inside the window.
        harness.move_to(pos2(size.0 - 3.0, size.1 / 2.0));
        harness
    }

    pub fn frame(&mut self, events: Vec<Event>) {
        self.time += FRAME;
        let mut events = events;
        events.insert(0, Event::ModifiersChanged(self.modifiers));
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.size.0, self.size.1))),
            time: Some(self.time),
            predicted_dt: FRAME as f32,
            events,
            focused: true,
            hovered_files: self.hovered_files.iter().map(|path| HoveredFile { path: Some(path.clone()), ..Default::default() }).collect(),
            dropped_files: self.dropped_files.drain(..).map(|path| Arc::new(Dropped(path)) as DroppedFileHandle).collect(),
            ..Default::default()
        };
        raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(PPP);
        let started = Instant::now();
        let (app, inset) = (&mut self.app, self.inset);
        let mut output = self.ctx.run_ui(raw, |ui| app.update(ui, inset));
        self.commands.extend(output.viewport_output.values().flat_map(|v| v.commands.iter().cloned()));
        for (id, deltas) in std::mem::take(&mut output.textures_delta.set) {
            for delta in deltas {
                let ImageData::Color(image) = &delta.image;
                let [width, height] = image.resolution();
                match delta.pos {
                    None => {
                        self.textures.insert(id, Image { width, height, pixels: image.pixels().to_vec() });
                    }
                    Some([x0, y0]) => {
                        let texture = self.textures.get_mut(&id).expect("patch for unknown texture");
                        for y in 0..height {
                            let to = (y0 + y) * texture.width + x0;
                            texture.pixels[to..to + width].copy_from_slice(&image.pixels()[y * width..(y + 1) * width]);
                        }
                    }
                }
            }
        }
        self.primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.slowest = self.slowest.max(started.elapsed());
    }

    pub fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME).ceil() as usize {
            self.frame(Vec::new());
        }
    }

    /// Shows frames until the condition holds, in real time, since the work goes on elsewhere.
    pub fn wait_for(&mut self, limit: f64, condition: impl Fn(&App) -> bool) -> bool {
        let start = Instant::now();
        while !condition(&self.app) {
            if start.elapsed().as_secs_f64() > limit {
                return false;
            }
            self.frame(Vec::new());
            std::thread::sleep(Duration::from_millis(4));
        }
        true
    }

    pub fn move_to(&mut self, pos: Pos2) {
        self.pointer = pos;
        self.frame(vec![Event::PointerMoved(pos)]);
    }

    pub fn button(&mut self, pressed: bool) {
        let button = PointerButton::Primary;
        self.frame(vec![Event::PointerButton { pos: self.pointer, button, pressed, modifiers: self.modifiers }]);
    }

    pub fn click(&mut self, pos: Pos2) {
        self.move_to(pos);
        self.button(true);
        self.button(false);
    }

    pub fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: self.modifiers }]);
        }
    }

    pub fn rect_of(&self, id: Id) -> Rect {
        self.ctx.read_response(id).unwrap_or_else(|| panic!("widget {id:?} wasn't shown last frame")).rect
    }

    pub fn click_on(&mut self, id: Id) {
        let at = self.rect_of(id).center();
        self.click(at);
    }

    pub fn save(&self, path: &Path) {
        let (width, height) = ((self.size.0 * PPP) as usize, (self.size.1 * PPP) as usize);
        let pixels = rasterize(&self.primitives, &self.textures, width, height);
        write_bmp(path, width, height, &pixels).expect("couldn't write preview");
    }
}

fn rasterize(primitives: &[ClippedPrimitive], textures: &HashMap<TextureId, Image>, width: usize, height: usize) -> Vec<[f32; 4]> {
    let mut target = vec![[0.0f32, 0.0, 0.0, 1.0]; width * height];
    let edge = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let unit = |c: Color32| [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, c.a() as f32 / 255.0];

    for ClippedPrimitive { clip_rect, primitive } in primitives {
        let Primitive::Mesh(mesh) = primitive else {
            continue;
        };
        let Some(texture) = textures.get(&mesh.texture_id) else {
            continue;
        };
        let clip_x = ((clip_rect.min.x * PPP).max(0.0) as usize, ((clip_rect.max.x * PPP).ceil() as usize).min(width));
        let clip_y = ((clip_rect.min.y * PPP).max(0.0) as usize, ((clip_rect.max.y * PPP).ceil() as usize).min(height));

        for triangle in mesh.indices.as_chunks::<3>().0 {
            let v = [0, 1, 2].map(|k| &mesh.vertices[triangle[k] as usize]);
            let p = v.map(|v| (v.pos.x * PPP, v.pos.y * PPP));
            let area = edge(p[0], p[1], p[2]);
            if area.abs() < 1e-9 {
                continue;
            }
            let min_x = p.iter().map(|q| q.0).fold(f32::INFINITY, f32::min).floor().max(clip_x.0 as f32) as usize;
            let max_x = (p.iter().map(|q| q.0).fold(f32::NEG_INFINITY, f32::max).ceil() as usize).min(clip_x.1);
            let min_y = p.iter().map(|q| q.1).fold(f32::INFINITY, f32::min).floor().max(clip_y.0 as f32) as usize;
            let max_y = (p.iter().map(|q| q.1).fold(f32::NEG_INFINITY, f32::max).ceil() as usize).min(clip_y.1);
            let colors = v.map(|v| unit(v.color));

            for y in min_y..max_y {
                for x in min_x..max_x {
                    let c = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = edge(p[1], p[2], c) / area;
                    let w1 = edge(p[2], p[0], c) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-5 || w1 < -1e-5 || w2 < -1e-5 {
                        continue;
                    }
                    let u = w0 * v[0].uv.x + w1 * v[1].uv.x + w2 * v[2].uv.x;
                    let t = w0 * v[0].uv.y + w1 * v[1].uv.y + w2 * v[2].uv.y;
                    let tx = ((u * texture.width as f32) as usize).min(texture.width - 1);
                    let ty = ((t * texture.height as f32) as usize).min(texture.height - 1);
                    let texel = unit(texture.pixels[ty * texture.width + tx]);
                    let dst = &mut target[y * width + x];
                    let mut src = [0.0f32; 4];
                    for k in 0..4 {
                        src[k] = (w0 * colors[0][k] + w1 * colors[1][k] + w2 * colors[2][k]) * texel[k];
                    }
                    for k in 0..4 {
                        dst[k] = src[k] + dst[k] * (1.0 - src[3]);
                    }
                }
            }
        }
    }
    target
}

fn write_bmp(path: &Path, width: usize, height: usize, pixels: &[[f32; 4]]) -> std::io::Result<()> {
    let row = (width * 3 + 3) & !3;
    let image_size = row * height;
    let mut out = Vec::with_capacity(54 + image_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((54 + image_size) as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(image_size as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for y in (0..height).rev() {
        for x in 0..width {
            let [r, g, b, _] = pixels[y * width + x];
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            out.extend_from_slice(&[byte(b), byte(g), byte(r)]);
        }
        out.resize(out.len() + row - width * 3, 0);
    }
    std::fs::write(path, out)
}

fn preview_folder() -> PathBuf {
    std::env::var_os("PREVIEW_DIR").expect("set PREVIEW_DIR to the folder the previews should go to").into()
}

/// A window with the whole library in it, analysed before if it's in the preview folder already.
fn with_samples(size: (f32, f32)) -> Harness {
    let folder = preview_folder();
    let mut h = Harness::new(size, Some(folder.join("library.redb")));
    h.inset = 70.0;
    assert!(h.wait_for(10.0, |app| app.roots_known), "the library didn't open");
    if h.app.roots.folders.is_empty() {
        let samples = std::env::var_os("PREVIEW_SAMPLES").expect("set PREVIEW_SAMPLES to a folder with samples");
        h.app.add_roots(&h.ctx.clone(), vec![samples.into()]);
    }
    let start = Instant::now();
    assert!(
        h.wait_for(120.0, |app| !app.library.is_empty() && app.scan.is_none() && !app.laying_out && app.library.settled == app.library.len()),
        "the library didn't finish loading"
    );
    println!("{} samples after {:.1} s, slowest frame {:.0} ms", h.app.library.len(), start.elapsed().as_secs_f64(), h.slowest.as_secs_f64() * 1e3);
    // Let the scan at the start finish, and the dots arrive.
    std::thread::sleep(Duration::from_millis(600));
    h.wait(4.0);
    h.slowest = Duration::ZERO;
    h
}

fn find(app: &App, kind: Kind, nth: usize) -> u32 {
    let found = app.library.samples.iter().enumerate().filter(|(i, s)| s.kind() == kind && app.outcome.visible[*i]);
    found.map(|(i, _)| i as u32).nth(nth).expect("no such sample")
}

/// Analyses everything from scratch, and tells how smooth the window stays meanwhile.
#[test]
#[ignore = "needs samples; see the module docs"]
fn first_scan() {
    let folder = preview_folder();
    let database = folder.join("first-scan.redb");
    let _ = std::fs::remove_file(&database);
    let mut h = Harness::new((1320.0, 840.0), Some(database));
    assert!(h.wait_for(10.0, |app| app.roots_known));
    let samples = std::env::var_os("PREVIEW_SAMPLES").expect("set PREVIEW_SAMPLES to a folder with samples");
    h.app.add_roots(&h.ctx.clone(), vec![samples.into()]);
    let start = Instant::now();
    let mut frames = Vec::new();
    let mut saved = false;
    loop {
        let frame = Instant::now();
        h.frame(Vec::new());
        frames.push(frame.elapsed().as_secs_f64() * 1e3);
        let app = &h.app;
        if !saved && app.library.len() > 9000 {
            h.save(&folder.join("12-scanning.bmp"));
            saved = true;
        } else if app.scan.is_none() && !app.library.is_empty() && app.library.settled == app.library.len() {
            break;
        }
        std::thread::sleep(Duration::from_millis(8));
        assert!(start.elapsed().as_secs() < 100, "the scan didn't finish");
    }
    let slow = |limit: f64| frames.iter().filter(|f| **f > limit).count();
    println!(
        "{} samples in {:.1} s; {} frames, {} over 33 ms, {} over 100 ms, slowest {:.0} ms",
        h.app.library.len(), start.elapsed().as_secs_f64(), frames.len(), slow(33.0), slow(100.0), frames.iter().fold(0f64, |a, b| a.max(*b))
    );
}

/// How quickly changes in a folder show up in a big library, and what they do to the map. They're
/// made in a folder of their own, not in the samples.
#[test]
#[ignore = "needs samples; see the module docs"]
fn live_changes() {
    let mut h = with_samples((1320.0, 840.0));
    let ctx = h.ctx.clone();
    let folder = std::env::temp_dir().join(format!("sample-space-live-{}", std::process::id()));
    let pack = folder.join("Live Pack");
    std::fs::create_dir_all(&pack).unwrap();
    write_wav(&pack.join("Beep 0.wav"), beep(300.0), 0.6);
    h.app.add_roots(&ctx, vec![folder.clone()]);
    let mut total = h.app.library.len() + 1;
    assert!(h.wait_for(30.0, |app| at_rest(app, total)));
    let mut step = |h: &mut Harness, what: &str, change: &dyn Fn(), added: isize, done: &dyn Fn(&App) -> bool| {
        h.wait(1.2);
        h.slowest = Duration::ZERO;
        let map = h.rect_of(Id::unique("map"));
        let spots = |h: &Harness| h.app.library.samples.iter().enumerate().map(|(i, s)| (s.path.clone(), h.app.map.spot_for_tests(map, i as u32))).collect::<HashMap<_, _>>();
        let before = spots(h);
        let start = Instant::now();
        change();
        total = total.checked_add_signed(added).unwrap();
        assert!(h.wait_for(30.0, |app| at_rest(app, total) && done(app)), "{what} didn't show up");
        let took = start.elapsed().as_secs_f64();
        h.wait(1.2);
        let mut moved: Vec<f32> = spots(h).iter().filter_map(|(path, at)| Some(before.get(path)?.distance(*at))).collect();
        moved.sort_unstable_by(f32::total_cmp);
        let share = |q: f32| moved[((moved.len() - 1) as f32 * q) as usize];
        println!("{what}: {took:.1} s, slowest frame {:.0} ms; other dots moved {:.2} (half), {:.2} (99%), {:.1} (most) points", h.slowest.as_secs_f64() * 1e3, share(0.5), share(0.99), share(1.0));
    };
    let none = |_: &App| true;
    step(&mut h, "one more", &|| write_wav(&pack.join("Beep 1.wav"), beep(350.0), 0.6), 1, &none);
    let more = || (0..200).for_each(|i| write_wav(&pack.join(format!("More {i}.wav")), beep(200.0 + 5.0 * i as f32), 0.5));
    step(&mut h, "200 more", &more, 200, &none);
    let renamed = folder.join("Renamed");
    let there = |app: &App| app.library.find(&renamed.join("Beep 1.wav")).is_some();
    step(&mut h, "renamed", &|| std::fs::rename(&pack, &renamed).unwrap(), 0, &there);
    step(&mut h, "deleted", &|| std::fs::remove_dir_all(&renamed).unwrap(), -202, &none);
    h.app.remove_folder(&ctx, &folder);
    h.wait_for(30.0, |app| at_rest(app, total));
    std::thread::sleep(Duration::from_millis(500));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
#[ignore = "writes images; see the module docs"]
fn render_previews() {
    let folder = preview_folder();
    let save = |h: &Harness, name: &str| h.save(&folder.join(format!("{name}.bmp")));

    let mut h = with_samples((1320.0, 840.0));
    save(&h, "01-start");

    let ctx = h.ctx.clone();
    let hat = find(&h.app, Kind::ClosedHat, 40);
    h.app.go_to(&ctx, hat);
    h.wait(0.6);
    for _ in 0..7 {
        h.key(Key::N);
        h.wait(0.3);
    }
    h.wait(0.6);
    save(&h, "02-walk");

    h.app.filter.kinds.toggle(Kind::Drums, Rule::Show);
    h.app.filter.kinds.toggle(Kind::Hat, Rule::Hide);
    h.app.prefs.folded.retain(|f| f != "folders");
    h.wait(1.0);
    save(&h, "03-drums-without-hats");

    h.app.filter.clear();
    h.app.prefs.y = Axis::By(Property::Length);
    h.wait(1.5);
    save(&h, "04-length");
    println!("slowest frame while exploring {:.1} ms", h.slowest.as_secs_f64() * 1e3);

    h.app.prefs.x = Axis::By(Property::Pitch);
    h.app.prefs.y = Axis::By(Property::Brightness);
    h.app.prefs.color = ColorBy::By(Property::Key);
    h.wait(1.5);
    save(&h, "05-pitch-brightness-key");

    h.app.prefs.x = Axis::Similarity;
    h.app.prefs.y = Axis::Similarity;
    h.app.prefs.color = ColorBy::Type;
    h.app.prefs.theme = ThemeType::Light;
    h.wait(1.5);
    save(&h, "06-light");
    for (color, name) in [
        (ColorBy::By(Property::Key), "24-light-key"),
        (ColorBy::By(Property::Length), "25-light-length"),
        (ColorBy::Pack, "26-light-packs"),
    ] {
        h.app.prefs.color = color;
        h.app.prefs.show_packs = color == ColorBy::Pack;
        h.wait(0.6);
        save(&h, name);
    }
    h.app.prefs.color = ColorBy::Type;
    h.app.prefs.show_packs = false;
    h.wait(0.6);
    h.click_on(Id::unique("settings"));
    h.wait(0.5);
    save(&h, "07-settings");
    h.key(Key::Escape);
    h.app.prefs.theme = ThemeType::Dark;
    h.wait(0.6);
    h.click_on(Id::unique("menu-field").with(1u8));
    h.wait(0.5);
    save(&h, "08-axis-menu");
    h.key(Key::Escape);
    h.wait(0.3);
    h.click_on(Id::unique("kind-badge"));
    h.wait(0.5);
    save(&h, "09-kind-menu");
    h.key(Key::Escape);
    h.wait(0.3);

    let map = h.rect_of(Id::unique("map"));
    h.app.map.zoom_by(5.0);
    h.wait(0.8);
    h.move_to(map.center() + vec2(60.0, 10.0));
    h.wait(0.4);
    save(&h, "10-zoomed");

    h.app.map.fit();
    h.app.filter.clear();
    h.app.filter.kinds.toggle(Kind::Break, Rule::Show);
    h.wait(1.2);
    save(&h, "13-breaks");
    h.app.filter.clear();
    command(&mut h, Key::F);
    h.frame(vec![Event::Text("bre".into())]);
    h.key(Key::ArrowDown);
    h.wait(1.0);
    save(&h, "14-search");
    h.key(Key::Enter);
    h.key(Key::Enter);
    h.key(Key::Questionmark);
    h.wait(1.0);
    save(&h, "15-keys");
    h.key(Key::Escape);
    h.app.filter.clear();
    command(&mut h, Key::F);
    h.frame(vec![Event::Text("trap snare".into())]);
    h.wait(1.0);
    save(&h, "27-genre");
    if let Some(snare) = (0..h.app.library.len()).find(|i| h.app.outcome.visible[*i] && h.app.library.samples[*i].named_genres == 0) {
        h.key(Key::Escape);
        h.app.go_to(&ctx, snare as u32);
        h.wait(1.0);
        save(&h, "28-genre-sample");
    }
    h.app.filter.clear();
    h.app.prefs.color = ColorBy::Pack;
    h.size = (960.0, 620.0);
    h.wait(1.2);
    save(&h, "16-packs-small");

    // One type, with everything else in the background.
    h.app.filter.clear();
    h.app.prefs.color = ColorBy::Type;
    h.size = (1320.0, 840.0);
    h.app.filter.kinds.toggle(Kind::Snare, Rule::Show);
    h.wait(1.2);
    save(&h, "17-one-type");
    h.app.prefs.theme = ThemeType::Light;
    h.wait(1.0);
    save(&h, "18-one-type-light");
    h.app.prefs.theme = ThemeType::Dark;
    h.app.filter.clear();
    h.app.filter.kinds.toggle(Kind::Vocal, Rule::Show);
    h.app.flip_open("vocal");
    h.wait(1.2);
    save(&h, "19-vocals");
    h.app.filter.clear();
    h.app.prefs.show_packs = true;
    let folders: Vec<PathBuf> = h.app.library.folders.iter().map(|f| f.path.clone()).collect();
    // Two makers left out, and of a third one pack.
    let inside = |folder: &Path| folders.iter().find(|f| f.parent() == Some(folder)).cloned();
    let makers: Vec<PathBuf> =
        folders.iter().filter(|f| f.parent().is_some_and(|parent| h.app.roots.folders.iter().any(|root| root == parent))).cloned().collect();
    let partly = makers.iter().find_map(|maker| Some((maker.clone(), inside(maker)?)));
    let left_out: Vec<PathBuf> = makers.iter().filter(|maker| partly.as_ref().is_none_or(|(open, _)| open != *maker)).take(2).cloned().collect();
    left_out.iter().for_each(|maker| h.app.exclude(maker, true));
    if let Some((maker, pack)) = partly {
        h.app.flip_open(&format!("folder:{}", maker.display()));
        h.app.exclude(&pack, true);
    }
    let frame = Instant::now();
    h.wait(1.2);
    println!("with packs: {:.0} ms for 1.2 s", frame.elapsed().as_secs_f64() * 1e3);
    save(&h, "20-packs");
    h.app.prefs.excluded.clear();
    h.app.prefs.show_packs = false;
    h.app.roots.folders.push(folder.join("Empty Pack"));
    h.hovered_files = vec![folder.clone()];
    for (at, name) in [(pos2(120.0, 300.0), "22-drop-here"), (pos2(700.0, 300.0), "23-drop-elsewhere")] {
        h.app.files_at(Some(at));
        h.wait(0.5);
        save(&h, name);
    }

    let mut h = Harness::new((960.0, 620.0), Some(folder.join("library.redb.empty")));
    h.wait_for(10.0, |app| app.roots_known);
    h.wait(0.5);
    save(&h, "11-welcome");
    h.app.prefs.show_packs = false;
    h.wait(0.5);
    save(&h, "21-welcome-filters");
}

/// The pictures in the README. They're public, so use samples whose names may be seen.
#[test]
#[ignore = "writes images; see the module docs"]
fn render_readme() {
    let folder = preview_folder();
    let save = |h: &Harness, name: &str| h.save(&folder.join(format!("{name}.bmp")));
    let mut h = with_samples((1320.0, 840.0));
    let ctx = h.ctx.clone();
    h.app.prefs.show_packs = false;
    // On an empty part of the top bar, so that nothing is pointed at.
    h.move_to(pos2(1110.0, 16.0));
    h.app.prefs.stride.reach = 0.8;
    let hat = find(&h.app, Kind::ClosedHat, 40);
    h.app.go_to(&ctx, hat);
    for _ in 0..7 {
        h.key(Key::N);
        h.wait(0.3);
    }
    h.wait(1.0);
    save(&h, "map");
    h.app.prefs.theme = ThemeType::Light;
    h.wait(1.0);
    save(&h, "light");
    h.app.prefs.theme = ThemeType::Dark;

    let kick = find(&h.app, Kind::Kick, 300);
    h.app.go_to(&ctx, kick);
    h.app.filter.kinds.toggle(Kind::Drums, Rule::Show);
    h.app.filter.kinds.toggle(Kind::Hat, Rule::Hide);
    h.wait(1.5);
    save(&h, "filter");
    h.app.filter.clear();

    h.app.prefs.x = Axis::By(Property::Brightness);
    h.app.prefs.y = Axis::By(Property::Length);
    h.wait(1.5);
    save(&h, "axes");
    h.app.prefs.x = Axis::Similarity;
    h.app.prefs.y = Axis::Similarity;

    // The packs, with the smallest maker of several unfolded and one of its packs left out.
    let folders: Vec<PathBuf> = h.app.library.folders.iter().map(|f| f.path.clone()).collect();
    let inside = |folder: &Path| folders.iter().filter(|f| f.parent() == Some(folder)).cloned().collect::<Vec<_>>();
    let root = h.app.roots.folders[0].clone();
    let maker = inside(&root).into_iter().filter(|maker| inside(maker).len() > 3).min_by_key(|maker| inside(maker).len());
    if let Some(maker) = maker {
        h.app.flip_open(&format!("folder:{}", maker.display()));
        h.app.exclude(&inside(&maker)[1], true);
    }
    h.app.prefs.show_packs = true;
    h.app.prefs.color = ColorBy::Pack;
    h.wait(4.5);
    save(&h, "packs");
    h.app.prefs.excluded.clear();
    h.app.prefs.show_packs = false;
    h.app.prefs.color = ColorBy::Type;

    command(&mut h, Key::F);
    h.frame(vec![Event::Text("trap snare".into())]);
    h.wait(1.0);
    let snare = find(&h.app, Kind::Snare, 60);
    h.app.go_to(&ctx, snare);
    h.wait(1.0);
    save(&h, "search");
}

/// The map and the panels next to it in windows of different shapes.
#[test]
#[ignore = "writes images; see the module docs"]
fn render_shapes() {
    let folder = preview_folder();
    let save = |h: &Harness, name: &str| h.save(&folder.join(format!("{name}.bmp")));
    let mut h = with_samples((1320.0, 840.0));
    let ctx = h.ctx.clone();
    let hat = find(&h.app, Kind::ClosedHat, 40);
    h.app.go_to(&ctx, hat);
    for _ in 0..4 {
        h.key(Key::N);
    }
    h.size = (820.0, 840.0);
    h.wait(1.0);
    save(&h, "30-narrow");
    h.key(Key::OpenBracket);
    h.app.filter.kinds.toggle(Kind::Drums, Rule::Show);
    h.wait(1.0);
    save(&h, "31-narrow-no-sidebar");
    h.key(Key::CloseBracket);
    h.app.filter.clear();
    h.app.prefs.y = Axis::By(Property::Length);
    h.wait(1.0);
    save(&h, "32-narrow-just-the-map");
    h.size = (1500.0, 840.0);
    h.wait(1.0);
    save(&h, "33-wide-just-the-map");
    h.app.prefs.y = Axis::Similarity;
    for key in [Key::OpenBracket, Key::CloseBracket] {
        h.key(key);
    }
    h.app.prefs.sidebar.width = 10.0;
    h.app.prefs.list.width = 1000.0;
    h.wait(1.0);
    let grip = h.rect_of(Id::unique("pane-grip").with(1usize));
    h.move_to(grip.center() + vec2(0.0, 1.0));
    h.wait(1.0);
    save(&h, "34-slim-and-wide");
    for (width, name) in [(10.0, "37-keys-slim"), (300.0, "38-keys-wide"), (1000.0, "39-keys-widest")] {
        h.app.prefs.sidebar.width = width;
        h.app.prefs.folded = vec!["type".into(), "character".into()];
        h.app.filter.roots = vec![0, 6];
        h.wait(1.0);
        save(&h, name);
    }
    h.app.filter.clear();
    h.app.prefs.show_packs = true;
    h.app.prefs.sidebar.width = 1000.0;
    h.app.prefs.list.width = 10.0;
    h.wait(1.0);
    save(&h, "35-wide-and-slim");
    h.app.prefs.sidebar.width = 10.0;
    h.wait(1.0);
    save(&h, "36-slim-packs");
}

/// A window with a small library of made-up sounds: 14 kicks that get lower, 14 hats that get
/// longer, and 6 notes, in folders of their own.
struct Small {
    h: Harness,
    folder: PathBuf,
}

impl Drop for Small {
    fn drop(&mut self) {
        self.h.app.service = None;
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn write_wav(path: &Path, sound: impl Fn(f32, &mut dyn FnMut() -> f32) -> f32, seconds: f32) {
    let mut seed = 0x2545_f491_u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let data: Vec<u8> = (0..(seconds * 44_100.0) as usize)
        .flat_map(|i| ((sound(i as f32 / 44_100.0, &mut noise) * 26_000.0) as i16).to_le_bytes())
        .collect();
    let mut out = b"RIFF".to_vec();
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(44_100u32.to_le_bytes());
    out.extend(88_200u32.to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    std::fs::write(path, out).unwrap();
}

fn small(name: &str) -> Small {
    let folder = std::env::temp_dir().join(format!("sample-space-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    for part in ["pack/Kicks", "pack/Closed Hats", "pack/Synths"] {
        std::fs::create_dir_all(folder.join(part)).unwrap();
    }
    for i in 0..14 {
        let f = i as f32;
        let kick = move |t: f32, _: &mut dyn FnMut() -> f32| (t * (75.0 - 2.0 * f) * std::f32::consts::TAU + 9.0 * (1.0 - (-t * 35.0).exp())).sin() * (-t * 9.0).exp();
        write_wav(&folder.join(format!("pack/Kicks/Kick {i:02}.wav")), kick, 0.4);
        let hat = move |t: f32, noise: &mut dyn FnMut() -> f32| (noise() - noise()) * 0.45 * (-t * (70.0 - 3.0 * f)).exp();
        write_wav(&folder.join(format!("pack/Closed Hats/Closed Hat {i:02}.wav")), hat, 0.15);
    }
    for i in 0..6 {
        let pitch = 220.0 * 2f32.powf(i as f32 / 12.0);
        let note = move |t: f32, _: &mut dyn FnMut() -> f32| 0.5 * (t * pitch * std::f32::consts::TAU).sin() * (-t * 2.0).exp();
        write_wav(&folder.join(format!("pack/Synths/Synth {i:02}.wav")), note, 0.8);
    }
    let mut h = Harness::new((1320.0, 840.0), Some(folder.join("library.redb")));
    assert!(h.wait_for(10.0, |app| app.roots_known));
    let ctx = h.ctx.clone();
    h.app.add_roots(&ctx, vec![folder.join("pack")]);
    h.app.prefs.show_packs = false;
    assert!(h.wait_for(20.0, |app| app.library.len() == 34 && app.scan.is_none() && app.library.settled == 34), "the scan didn't finish");
    h.wait(1.5);
    Small { h, folder }
}

fn count(h: &Harness, kind: Kind) -> usize {
    h.app.library.samples.iter().zip(&h.app.outcome.visible).filter(|(s, v)| **v && s.kind().is_within(kind)).count()
}

fn drag(h: &mut Harness, from: Pos2) {
    h.move_to(from);
    h.button(true);
    for step in 1..=4 {
        h.move_to(from + vec2(6.0 * step as f32, 3.0));
    }
}

fn dragged_files(h: &mut Harness) -> usize {
    let drags: Vec<usize> =
        h.app.take_requests().iter().filter_map(|r| if let super::Request::Drag { files, .. } = r { Some(files.len()) } else { None }).collect();
    assert_eq!(drags.len(), 1, "one gesture starts one drag");
    drags[0]
}

#[test]
fn a_dot_can_be_picked_and_dragged_out() {
    let mut s = small("pick");
    let h = &mut s.h;
    let map = h.rect_of(Id::unique("map"));
    let hat = find(&h.app, Kind::ClosedHat, 3);
    let at = h.app.map.spot_for_tests(map, hat);
    h.click(at);
    assert_eq!(h.app.current, Some(hat));
    assert_eq!(h.app.library.samples[hat as usize].marks.plays, 1, "picking plays it once");
    assert!(h.app.take_requests().is_empty(), "a click doesn't drag anything");
    h.click(at);
    assert_eq!(h.app.library.samples[hat as usize].marks.plays, 2, "clicking it again plays it again");
    drag(h, at);
    assert_eq!(dragged_files(h), 1);
    h.button(false);
    assert_eq!(h.app.current, Some(hat), "dragging out doesn't pick others on the way");
}

#[test]
fn nudges_build_a_walk_that_can_be_taken_along() {
    let mut s = small("walk");
    let h = &mut s.h;
    h.key(Key::N);
    assert!(h.app.walk.is_empty(), "there's nothing to start from yet");
    let hat = find(&h.app, Kind::ClosedHat, 0);
    let ctx = h.ctx.clone();
    h.app.go_to(&ctx, hat);
    h.click_on(Id::unique("nudge"));
    h.key(Key::N);
    h.key(Key::N);
    let walk = h.app.walk.clone();
    assert_eq!((walk.len(), walk[0]), (4, hat));
    assert_eq!(walk.iter().collect::<std::collections::HashSet<_>>().len(), 4, "no sample comes twice");
    assert!(walk.iter().all(|i| h.app.library.samples[*i as usize].kind().is_within(Kind::Hat)), "it stays with hats");
    assert_eq!(h.app.current, walk.last().copied());

    // With nothing selected all of it is dragged, in order.
    let handle = h.rect_of(Id::unique("drag-handle")).center();
    drag(h, handle);
    assert_eq!(dragged_files(h), 4);
    h.button(false);
    // Click one and command-click another: those two.
    h.click_on(Id::unique("listed").with(walk[0]));
    h.modifiers = Modifiers::COMMAND;
    h.click_on(Id::unique("listed").with(walk[2]));
    h.modifiers = Modifiers::NONE;
    assert_eq!(h.app.chosen(), vec![walk[0], walk[2]]);
    let row = h.rect_of(Id::unique("listed").with(walk[2])).center();
    drag(h, row);
    assert_eq!(dragged_files(h), 2, "dragging a selected one takes the selection");
    h.button(false);
    h.frame(vec![Event::Copy]);
    assert!(matches!(&h.app.take_requests()[..], [super::Request::Copy(files)] if files.len() == 2));

    // The button in the list takes back the last nudge, whatever was clicked since.
    h.click_on(Id::unique("list-action").with("undo"));
    assert_eq!((h.app.walk.as_slice(), h.app.current), (&walk[..3], Some(walk[0])), "the current sample is still in it");
    // The key undoes a whole nudge at once.
    h.key(Key::N);
    command(h, Key::Z);
    assert_eq!((h.app.walk.as_slice(), h.app.current), (&walk[..3], Some(walk[0])), "back to where the nudge began");
}

fn command(h: &mut Harness, key: Key) {
    h.modifiers = Modifiers::COMMAND;
    h.key(key);
    h.modifiers = Modifiers::NONE;
}

fn with(h: &mut Harness, modifiers: Modifiers, key: Key) {
    h.modifiers = modifiers;
    h.key(key);
    h.modifiers = Modifiers::NONE;
}

#[test]
fn the_walk_can_be_put_together_from_the_keyboard() {
    let mut s = small("keys");
    let h = &mut s.h;
    // Nothing is current yet: Option and an arrow start somewhere, and then go from dot to dot.
    with(h, Modifiers::ALT, Key::ArrowRight);
    let first = h.app.current.expect("a dot to start from");
    let ctx = h.ctx.clone();
    let hat = find(&h.app, Kind::ClosedHat, 5);
    h.app.go_to(&ctx, hat);
    let around = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown].map(|key| {
        h.app.go_to(&ctx, hat);
        with(h, Modifiers::ALT, key);
        h.app.current.unwrap()
    });
    assert!(around.iter().filter(|i| **i != hat).count() >= 2, "{first} {around:?}");

    // Enter collects, and what's similar is a step to the right.
    h.app.go_to(&ctx, hat);
    h.key(Key::Enter);
    for _ in 0..3 {
        h.key(Key::ArrowRight);
        h.key(Key::Enter);
    }
    h.key(Key::Enter);
    let walk = h.app.walk.clone();
    assert_eq!((walk.len(), walk[0]), (4, hat), "the same sample isn't added twice");
    h.key(Key::ArrowUp);
    h.key(Key::ArrowUp);
    assert_eq!(h.app.current, Some(walk[1]));
    assert_eq!(h.app.chosen().len(), 4, "moving around selects nothing");
    with(h, Modifiers::SHIFT, Key::ArrowDown);
    assert_eq!((h.app.current, h.app.chosen()), (Some(walk[2]), vec![walk[1], walk[2]]));
    h.key(Key::Delete);
    assert_eq!(h.app.walk, [walk[0], walk[3]]);
    assert_eq!(h.app.current, Some(walk[3]), "the next one takes over");
    command(h, Key::Z);
    assert_eq!(h.app.walk, walk);
    h.key(Key::Home);
    assert_eq!(h.app.current, Some(walk[0]));
    h.key(Key::ArrowUp);
    assert_eq!(h.app.current, Some(walk[0]), "the list ends at its ends");
    h.key(Key::L);
    assert!(h.app.tab == super::Tab::Favourites);
}

#[test]
fn a_long_list_scrolls_along_with_the_arrows() {
    let mut s = small("scroll");
    let h = &mut s.h;
    h.app.walk = (0..34).collect();
    let row = |h: &Harness, i: u32| h.ctx.read_response(Id::unique("listed").with(i)).is_some();
    h.key(Key::Home);
    h.wait(0.3);
    assert!(row(h, 0) && !row(h, 33));
    for _ in 0..20 {
        h.key(Key::ArrowDown);
    }
    h.wait(0.3);
    assert!(row(h, 20) && !row(h, 33) && !row(h, 0), "just far enough");
    h.key(Key::End);
    h.wait(0.3);
    assert!(row(h, 33));
}

#[test]
fn menus_work_from_the_keyboard() {
    let mut s = small("menukeys");
    let h = &mut s.h;
    h.key(Key::Y);
    h.wait(0.3);
    h.key(Key::ArrowDown);
    h.key(Key::Enter);
    h.wait(0.1);
    assert!(h.app.prefs.y == Axis::By(Property::ALL[0]) && h.app.menu.is_none());
    let ctx = h.ctx.clone();
    let kick = find(&h.app, Kind::Kick, 0);
    h.app.go_to(&ctx, kick);
    h.wait(0.1);
    h.key(Key::T);
    h.wait(0.3);
    h.key(Key::ArrowDown);
    h.key(Key::Enter);
    h.wait(0.1);
    let below = Kind::ALL[Kind::Kick.index() + 1];
    assert!(h.app.library.samples[kick as usize].kind() == below && h.app.walk.is_empty());
    h.key(Key::Questionmark);
    h.wait(0.3);
    assert!(h.app.menu == Some(super::Menu::Keys));
    h.key(Key::Escape);
    assert!(h.app.menu.is_none());
}

/// Presses, moves to the right and lets go.
fn sweep(h: &mut Harness, from: Pos2, distance: f32) {
    h.move_to(from);
    h.wait(0.1);
    h.button(true);
    for step in 1..=8 {
        h.move_to(from + vec2(distance * step as f32 / 8.0, 0.0));
    }
    h.button(false);
    h.wait(0.1);
}

#[test]
fn selecting_text_leaves_the_window_where_it_is() {
    let mut s = small("grip");
    let h = &mut s.h;
    h.inset = 66.0;
    command(h, Key::F);
    h.frame(vec![Event::Text("closed hat".into())]);
    h.wait(0.3);
    h.commands.clear();
    let field = h.rect_of(Id::unique("search"));
    sweep(h, pos2(field.left() + 1.0, field.center().y), field.width() - 4.0);
    let moves = |h: &Harness| h.commands.iter().filter(|c| matches!(c, ViewportCommand::StartDrag)).count();
    assert_eq!(moves(h), 0);
    // All of it was selected, so typing replaces it.
    h.frame(vec![Event::Text("kick".into())]);
    assert_eq!(h.app.filter.text, "kick");
    // The free part of the bar does move the window.
    let free = pos2(h.rect_of(Id::unique("settings")).left() - 20.0, field.center().y);
    sweep(h, free, -40.0);
    assert_eq!(moves(h), 1);
}

#[test]
fn genres_can_be_searched_for() {
    let mut s = small("genre");
    let h = &mut s.h;
    h.app.filter.text = "trap hat".into();
    h.wait(0.2);
    assert_eq!(h.app.outcome.count, 0, "nothing here is for trap, so they're just words");
    let hats: Vec<usize> = (0..h.app.library.len()).filter(|i| h.app.library.samples[*i].kind().is_within(Kind::Hat)).collect();
    let kick = (0..h.app.library.len()).find(|i| h.app.library.samples[*i].kind() == Kind::Kick).unwrap();
    for i in [hats[0], hats[1], kick] {
        h.app.library.samples[i].named_genres = crate::classify::genre::Genre::Trap.bit();
    }
    h.app.library.refresh();
    h.wait(0.2);
    assert_eq!((h.app.outcome.count, h.app.outcome.visible[hats[0]], h.app.outcome.visible[kick]), (2, true, false));
    h.app.filter.text = "hat -trap".into();
    h.wait(0.2);
    assert!(!h.app.outcome.visible[hats[0]] && h.app.outcome.visible[hats[2]]);
}

#[test]
fn packs_can_be_picked_in_the_search_field() {
    let mut s = small("packs");
    let h = &mut s.h;
    command(h, Key::F);
    h.wait(0.3);
    // Typing part of the name, in any spelling.
    h.frame(vec![Event::Text("closedh".into())]);
    h.wait(0.1);
    h.key(Key::ArrowDown);
    h.key(Key::Enter);
    h.wait(0.2);
    assert_eq!((h.app.filter.text.as_str(), h.app.outcome.count, count(h, Kind::Hat)), ("", 14, 14));
    // A second one adds to it, here with the mouse.
    h.frame(vec![Event::Text("synth".into())]);
    h.wait(0.2);
    let synths = h.app.places.iter().find(|p| p.name == "Synths").unwrap().folder;
    h.click_on(Id::unique("search-menu").with(synths));
    h.wait(0.2);
    assert_eq!(h.app.outcome.count, 20);
    // Words search within them.
    h.frame(vec![Event::Text("03".into())]);
    h.key(Key::Enter);
    h.wait(0.2);
    assert_eq!((h.app.outcome.count, h.app.menu.is_none()), (2, true));
    h.click_on(Id::unique("search-chip"));
    h.wait(0.1);
    assert_eq!(h.app.outcome.count, 3, "everywhere again");
}

#[test]
fn filtering_gives_the_dots_more_room() {
    let mut s = small("room");
    let h = &mut s.h;
    let closest = |h: &Harness| {
        let map = h.rect_of(Id::unique("map"));
        let spots: Vec<Pos2> = (0..34).filter(|i| h.app.outcome.visible[*i as usize]).map(|i| h.app.map.spot_for_tests(map, i)).collect();
        let pairs = spots.iter().enumerate().flat_map(|(i, a)| spots[..i].iter().map(|b| a.distance(*b)));
        pairs.fold(f32::MAX, f32::min)
    };
    h.app.prefs.density = 1.0;
    h.wait(1.0);
    let dense = closest(h);
    h.app.prefs.density = 0.0;
    h.wait(1.0);
    let loose = closest(h);
    assert!(loose > 1.1 * dense && loose > 8.0, "{dense} to {loose}");
    h.app.filter.kinds.toggle(Kind::Hat, Rule::Show);
    h.wait(1.0);
    // A few dots don't take the whole map.
    assert!(closest(h) > 0.5 * loose, "{loose} to {}", closest(h));
}

#[test]
fn a_bigger_window_shows_more_of_the_map_at_the_same_scale() {
    let mut s = small("shape");
    let h = &mut s.h;
    // Around all the dots, and whether they're all on the panel.
    let dots = |h: &Harness| {
        let map = h.rect_of(Id::unique("map"));
        let spots: Vec<Pos2> = (0..34).map(|i| h.app.map.spot_for_tests(map, i)).collect();
        (Rect::from_points(&spots), spots.iter().all(|at| map.contains(*at)))
    };
    let start = dots(h).0;
    assert!(dots(h).1, "it starts with all of it in view");
    let same = |a: Vec2, b: Vec2| (a - b).length() < 0.5;
    for size in [(820.0, 840.0), (1320.0, 620.0), (1900.0, 1200.0), (820.0, 620.0)] {
        h.size = size;
        h.wait(0.3);
        assert!(same(dots(h).0.size(), start.size()), "{size:?}: {start} to {}", dots(h).0);
    }
    assert!(!dots(h).1, "a small window shows a part of it");
    for key in [Key::OpenBracket, Key::CloseBracket] {
        h.key(key);
        h.wait(0.5);
        assert!(same(dots(h).0.size(), start.size()), "hiding a panel shows more too");
        h.key(key);
        h.wait(0.5);
    }
    h.size = (1320.0, 840.0);
    h.wait(0.3);
    assert!(same(dots(h).0.min.to_vec2(), start.min.to_vec2()), "and back where it was");

    // Only fitting it makes it as large as the window allows, in the same shape.
    let shape = |rect: Rect| rect.width() / rect.height();
    for (size, larger) in [((1900.0, 1200.0), true), ((820.0, 620.0), false)] {
        h.size = size;
        h.wait(0.3);
        h.key(Key::Num0);
        h.wait(0.8);
        let (now, all) = dots(h);
        assert!(all && (now.width() > start.width()) == larger && (shape(now) / shape(start) - 1.0).abs() < 0.01);
    }
    // Labels of an axis don't push it out of view.
    h.app.prefs.y = Axis::By(Property::Length);
    h.wait(1.5);
    assert!(dots(h).1 && h.app.map.is_home());
    h.app.prefs.y = Axis::Similarity;
    h.wait(1.5);
    // Zoomed in, it can be moved all the way to either side.
    h.app.map.zoom_by(6.0);
    h.wait(0.6);
    let map = h.rect_of(Id::unique("map"));
    let edge = |h: &Harness, best: fn(f32, f32) -> f32| (0..34).map(|i| h.app.map.spot_for_tests(map, i).x).reduce(best).unwrap();
    h.move_to(map.center());
    for (by, best) in [(400.0, f32::min as fn(f32, f32) -> f32), (-400.0, f32::max)] {
        for _ in 0..40 {
            let delta = vec2(by, 0.0);
            h.frame(vec![Event::MouseWheel { unit: MouseWheelUnit::Point, delta, phase: TouchPhase::Move, modifiers: Modifiers::NONE, source: MouseWheelSource::Trackpad }]);
        }
        h.wait(0.6);
        assert!(map.x_range().contains(edge(h, best)), "{} isn't in view", edge(h, best));
    }
}

#[test]
fn the_side_panels_can_be_resized_and_hidden() {
    let mut s = small("panes");
    let h = &mut s.h;
    let map = |h: &Harness| h.rect_of(Id::unique("map"));
    let grip = |side: usize| Id::unique("pane-grip").with(side);
    let pull = |h: &mut Harness, side: usize, by: f32| {
        let from = h.rect_of(grip(side)).center();
        h.move_to(from);
        h.button(true);
        for step in 1..=10 {
            h.move_to(from + vec2(by * step as f32 / 10.0, 0.0));
        }
        h.wait(0.3);
    };
    let start = map(h);
    pull(h, 0, 60.0);
    h.button(false);
    assert!((map(h).left() - start.left() - 60.0).abs() < 1.0 && map(h).right() == start.right());
    pull(h, 1, -50.0);
    h.button(false);
    assert!((map(h).right() - start.right() + 50.0).abs() < 1.0);
    pull(h, 1, -900.0);
    h.button(false);
    assert!(map(h).width() >= 299.0, "there's always some map");

    // Pulled shut and open again in one go, then shut for good.
    let width = h.app.prefs.sidebar.width;
    pull(h, 0, -260.0);
    assert!(!h.app.prefs.sidebar.open);
    let at = pos2(260.0, 400.0);
    h.move_to(at);
    assert!(h.app.prefs.sidebar.open);
    h.move_to(pos2(20.0, 400.0));
    h.button(false);
    h.wait(0.4);
    assert!(!h.app.prefs.sidebar.open && h.ctx.read_response(grip(0)).is_none());
    assert!(map(h).left() < 10.0 && h.ctx.read_response(Id::unique("form")).is_none());

    // The button brings it back as wide as it was. Double-clicking its edge undoes that.
    h.click_on(Id::unique("pane-button").with(0usize));
    h.wait(0.4);
    assert_eq!((h.app.prefs.sidebar.open, h.app.prefs.sidebar.width), (true, width));
    h.click_on(grip(0));
    h.click_on(grip(0));
    h.wait(0.4);
    assert_eq!(map(h).left(), start.left());

    // The keys: the brackets, and L, which first shows the list.
    h.key(Key::CloseBracket);
    h.wait(0.4);
    assert!(!h.app.prefs.list.open);
    h.key(Key::L);
    assert!(h.app.prefs.list.open && h.app.tab == Tab::Walk);

    // The sidebar shows up for a pack that's dragged in, and stays once it has it.
    h.key(Key::OpenBracket);
    h.wait(0.4);
    let pack = s.folder.join("pack/Kicks");
    h.hovered_files = vec![pack.clone()];
    h.app.files_at(Some(pos2(100.0, 400.0)));
    h.wait(0.4);
    assert!(h.ctx.read_response(Id::unique("add-packs")).is_some() && !h.app.prefs.sidebar.open);
    h.hovered_files.clear();
    h.dropped_files = vec![pack];
    h.wait(0.1);
    assert!(h.app.prefs.sidebar.open && h.app.prefs.show_packs);
}

#[test]
fn a_wider_panel_has_more_keys_in_the_same_shape() {
    let mut s = small("keys");
    let h = &mut s.h;
    h.app.prefs.folded = vec!["type".into(), "character".into()];
    let key = |root: u8, octave: usize| Id::unique("root").with((root, octave));
    for (width, second) in [(200.0, false), (226.0, false), (300.0, true), (420.0, true)] {
        h.app.prefs.sidebar.width = width;
        h.wait(0.3);
        let size = h.rect_of(key(0, 0)).size();
        assert!((size.y / (size.x + 1.5) - 1.875).abs() < 0.03 && size.y < 62.0, "{width}: {size:?}");
        assert_eq!(h.ctx.read_response(key(0, 1)).is_some(), second);
    }
    // It's the same note in both octaves.
    h.click_on(key(0, 1));
    assert_eq!(h.app.filter.roots, [0]);
    h.click_on(key(0, 0));
    assert!(h.app.filter.roots.is_empty());
}

#[test]
fn drums_without_hats() {
    let mut s = small("filter");
    let h = &mut s.h;
    let (all, drums, hats) = (h.app.outcome.count, count(h, Kind::Drums), count(h, Kind::Hat));
    assert_eq!((all, drums, hats), (34, 28, 14));
    h.click_on(Id::unique("kind").with(Kind::Drums.key()));
    h.wait(0.1);
    assert_eq!(h.app.outcome.count, 28);
    h.modifiers = Modifiers::ALT;
    h.click_on(Id::unique("kind").with(Kind::Hat.key()));
    h.modifiers = Modifiers::NONE;
    h.wait(0.1);
    assert_eq!((h.app.outcome.count, count(h, Kind::Hat)), (14, 0));
    // What's similar and where the walk goes respect it too.
    let ctx = h.ctx.clone();
    let kick = find(&h.app, Kind::Kick, 0);
    h.app.go_to(&ctx, kick);
    assert!(h.app.strip.items.len() > 5 && h.app.strip.items.iter().all(|i| h.app.outcome.visible[*i as usize]));
    h.click_on(Id::unique("clear-filters"));
    h.wait(0.1);
    assert_eq!(h.app.outcome.count, 34);
}

#[test]
fn a_wrong_type_can_be_corrected_and_stays_that_way() {
    let mut s = small("correct");
    let h = &mut s.h;
    let ctx = h.ctx.clone();
    let kick = find(&h.app, Kind::Kick, 0);
    let path = h.app.library.samples[kick as usize].path.clone();
    h.app.go_to(&ctx, kick);
    h.wait(0.1);
    h.click_on(Id::unique("kind-badge"));
    h.wait(0.4);
    let percussion = Kind::ALL.iter().position(|k| *k == Kind::Percussion).unwrap();
    h.click_on(Id::unique("kind-menu").with(percussion));
    h.wait(0.1);
    assert_eq!(h.app.library.samples[kick as usize].kind(), Kind::Percussion);
    h.key(Key::F);
    std::thread::sleep(Duration::from_millis(300));

    // Opening the library again.
    h.app.service = None;
    std::thread::sleep(Duration::from_millis(300));
    let mut again = Harness::new((1320.0, 840.0), Some(s.folder.join("library.redb")));
    assert!(again.wait_for(20.0, |app| app.library.len() == 34), "the library didn't open again");
    let sample = again.app.library.samples.iter().find(|s| s.path == path).unwrap();
    assert!(sample.kind() == Kind::Percussion && sample.marks.favourite);
}

#[test]
fn axes_change_through_the_menu_and_typing_isnt_a_shortcut() {
    let mut s = small("axes");
    let h = &mut s.h;
    h.click_on(Id::unique("menu-field").with(1u8));
    h.wait(0.4);
    // The second entry is the first property.
    h.click_on(Id::unique("y-menu").with(1usize));
    assert!(h.app.prefs.y == Axis::By(Property::ALL[0]) && h.app.menu.is_none());
    let ctx = h.ctx.clone();
    let hat = find(&h.app, Kind::ClosedHat, 0);
    h.app.go_to(&ctx, hat);
    h.click_on(Id::unique("search"));
    h.frame(vec![Event::Text("n".into())]);
    h.key(Key::N);
    assert!(h.app.walk.is_empty(), "typing an N doesn't nudge");
    h.frame(vec![Event::Text("othing like this".into())]);
    h.wait(0.1);
    assert_eq!(h.app.outcome.count, 0);
    h.key(Key::Escape);
    h.wait(0.1);
    assert_eq!(h.app.outcome.count, 34);
}

fn pack(h: &Harness, name: &str) -> Id {
    Id::unique("pack").with(&h.app.library.folders.iter().find(|f| f.name == name).expect("a pack with this name").path)
}

#[test]
fn packs_can_be_excluded_and_removed_next_to_the_map() {
    let mut s = small("exclude");
    let h = &mut s.h;
    h.click_on(Id::unique("sidebar-tab").with(1usize));
    h.wait(0.3);
    let ctx = h.ctx.clone();
    let kick = find(&h.app, Kind::Kick, 0);
    h.app.go_to(&ctx, kick);

    // Excluded sounds are nowhere: not on the map, not in what's similar, not in the counts.
    let hats = pack(h, "Closed Hats");
    h.click_on(hats.with("include"));
    h.wait(1.0);
    assert_eq!((h.app.outcome.count, count(h, Kind::Hat)), (20, 0));
    assert!(!h.app.filter.is_active(), "muting isn't a filter");
    let excluded = |h: &Harness, i: u32| h.app.library.samples[i as usize].path.to_string_lossy().contains("Closed Hats");
    assert!(h.app.strip.items.iter().all(|i| !excluded(h, *i)));
    for _ in 0..12 {
        h.key(Key::R);
        assert!(!excluded(h, h.app.current.unwrap()));
    }
    h.app.filter.clear();
    h.wait(0.1);
    assert_eq!(h.app.outcome.count, 20, "it outlasts the filters");

    // Everything but one: exclude what's around it, then include it.
    let all = pack(h, "pack");
    h.click_on(all.with("include"));
    h.wait(0.2);
    assert_eq!(h.app.outcome.count, 34, "the first click takes in what was missing");
    h.click_on(all.with("include"));
    h.wait(0.2);
    assert_eq!(h.app.outcome.count, 0);
    h.click_on(hats.with("include"));
    h.wait(0.2);
    assert_eq!((h.app.outcome.count, count(h, Kind::Hat)), (14, 14));
    h.click_on(Id::unique("include-all"));
    h.wait(0.2);
    assert_eq!((h.app.outcome.count, h.app.prefs.excluded.len()), (34, 0));

    // Removed ones leave the library, and come back with a click.
    let synths = h.app.library.folders.iter().find(|f| f.name == "Synths").unwrap().path.clone();
    h.app.filter.folders.toggle(h.app.library.folders.iter().position(|f| f.path == synths).unwrap() as u32, Rule::Show);
    h.click_on(pack(h, "Synths").with("remove"));
    assert!(h.wait_for(10.0, |app| app.library.len() == 28 && app.scan.is_none()), "the pack is still there");
    h.wait(0.3);
    assert_eq!((h.app.outcome.count, h.app.library.folders.len()), (28, 3), "a filter on it goes with it");
    assert!(synths.join("Synth 00.wav").exists(), "the files stay");
    h.app.service.as_ref().unwrap().rescan();
    h.wait(0.5);
    assert_eq!(h.app.library.len(), 28, "looking for changes doesn't bring it back");
    h.click_on(Id::unique("removed-packs"));
    h.wait(0.3);
    h.click_on(Id::unique("add-back").with(0usize));
    assert!(h.wait_for(10.0, |app| app.library.len() == 34 && app.scan.is_none()), "the pack didn't come back");
    assert!(h.app.roots.removed.is_empty());
}

#[test]
fn a_copy_stands_in_for_an_excluded_sound() {
    let mut s = small("copies");
    let h = &mut s.h;
    let folder = s.folder.join("pack");
    std::fs::copy(folder.join("Kicks/Kick 03.wav"), folder.join("Synths/Copy.wav")).unwrap();
    h.app.service.as_ref().unwrap().rescan();
    assert!(h.wait_for(10.0, |app| app.library.len() == 35 && app.scan.is_none()));
    h.wait(0.3);
    assert_eq!(h.app.outcome.count, 34);
    h.app.exclude(&folder.join("Kicks"), true);
    h.wait(0.2);
    assert_eq!(h.app.outcome.count, 21);
    h.app.exclude(&folder.join("Kicks"), false);
    h.app.exclude(&folder.join("Synths"), true);
    h.wait(0.2);
    assert_eq!(h.app.outcome.count, 28);
}

#[test]
fn undo_goes_back_through_jumps_and_the_walk() {
    let mut s = small("jumps");
    let h = &mut s.h;
    let ctx = h.ctx.clone();
    command(h, Key::Z);
    let start = find(&h.app, Kind::Kick, 2);
    h.app.go_to(&ctx, start);
    h.key(Key::R);
    let first = h.app.current.unwrap();
    h.key(Key::R);
    let second = h.app.current.unwrap();
    assert!(first != start && second != first);
    command(h, Key::Z);
    assert_eq!(h.app.current, Some(first), "the previous random one");
    command(h, Key::Z);
    assert_eq!(h.app.current, Some(start), "where it began");
    command(h, Key::Z);
    assert_eq!(h.app.current, Some(start));

    // Looking around from there is a step too.
    h.key(Key::R);
    let random = h.app.current.unwrap();
    let other = (0..34).find(|i| *i != random && *i != start).unwrap();
    h.app.go_to(&ctx, other);
    command(h, Key::Z);
    assert_eq!(h.app.current, Some(random));

    // Changes to the walk are taken back in the order they were made.
    h.key(Key::N);
    let walk = h.app.walk.clone();
    h.key(Key::R);
    command(h, Key::Z);
    assert_eq!((h.app.current, h.app.walk.len()), (walk.last().copied(), 2));
    command(h, Key::Z);
    assert_eq!((h.app.current, h.app.walk.len()), (Some(random), 0), "a nudge is one step");
    h.key(Key::N);
    // The button in the list is only about the walk.
    h.key(Key::R);
    h.click_on(Id::unique("list-action").with("undo"));
    assert!(h.app.walk.is_empty());
}

#[test]
fn delete_goes_on_while_its_held() {
    let mut s = small("delete");
    let h = &mut s.h;
    h.app.walk = (0..10).collect();
    h.key(Key::Home);
    h.key(Key::ArrowDown);
    let hold = |h: &mut Harness, times: usize| {
        for i in 0..times {
            let event = Event::Key { key: Key::Delete, physical_key: None, pressed: true, repeat: i > 0, modifiers: Modifiers::NONE };
            h.frame(vec![event]);
        }
        h.frame(vec![Event::Key { key: Key::Delete, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
    };
    hold(h, 4);
    assert_eq!((h.app.walk.as_slice(), h.app.current), (&[0, 5, 6, 7, 8, 9][..], Some(5)));
    command(h, Key::Z);
    assert_eq!(h.app.walk.len(), 7, "one at a time");
    hold(h, 20);
    assert!(h.app.walk.is_empty());
    // Hearts can't be brought back that easily.
    (0..5).for_each(|i| h.app.toggle_favourite(i));
    h.key(Key::L);
    h.key(Key::Home);
    hold(h, 4);
    assert_eq!(h.app.listed().len(), 4);
}

#[test]
fn what_isnt_selected_stays_where_it_is() {
    let mut s = small("ghosts");
    let h = &mut s.h;
    h.wait(1.0);
    let map = h.rect_of(Id::unique("map"));
    let spots = |h: &Harness| (0..34).map(|i| h.app.map.spot_for_tests(map, i)).collect::<Vec<Pos2>>();
    let before = spots(h);
    h.app.filter.kinds.toggle(Kind::Kick, Rule::Show);
    h.wait(1.0);
    let after = spots(h);
    let hidden = |h: &Harness, i: usize| !h.app.outcome.visible[i];
    assert!((0..34).filter(|i| hidden(h, *i)).count() >= 20);
    assert!((0..34).filter(|i| hidden(h, *i)).all(|i| before[i].distance(after[i]) < 0.5));
    h.app.filter.clear();
    h.wait(1.0);
    assert!(spots(h).iter().zip(&before).all(|(a, b)| a.distance(*b) < 0.5), "and so does everything afterwards");
}

#[test]
fn a_library_from_before_an_update_gets_a_new_map() {
    let mut s = small("update");
    std::thread::sleep(Duration::from_millis(200));
    s.h.app.service = None;
    std::thread::sleep(Duration::from_millis(300));
    let database = s.folder.join("library.redb");
    // As if another version of the model had worked out the places.
    crate::library::store::Store::open(&database).unwrap().use_model(1).unwrap();
    let mut again = Harness::new((1320.0, 840.0), Some(database));
    let ready = |app: &App| app.library.len() == 34 && app.library.settled == 34 && !app.laying_out;
    assert!(again.wait_for(20.0, ready), "the map wasn't laid out again");
}

/// Everything that follows a change has been dealt with.
fn at_rest(app: &App, samples: usize) -> bool {
    app.library.len() == samples && app.scan.is_none() && app.arrived.is_empty() && !app.laying_out && app.library.settled == samples
}

fn beep(pitch: f32) -> impl Fn(f32, &mut dyn FnMut() -> f32) -> f32 {
    move |t, _| 0.5 * (t * pitch * std::f32::consts::TAU).sin() * (-t * 2.0).exp()
}

#[test]
fn changes_in_the_folders_show_up_by_themselves() {
    let mut s = small("watch");
    let h = &mut s.h;
    let ctx = h.ctx.clone();
    let pack = s.folder.join("pack");
    let place = |h: &Harness, name: &str| {
        let at = h.app.library.samples.iter().position(|s| s.name == name).unwrap_or_else(|| panic!("no {name}"));
        (at as u32, h.app.library.places[at])
    };

    // One more, while the user goes through the similar ones.
    let start = find(&h.app, Kind::Kick, 2);
    h.app.pick(&ctx, start);
    h.key(Key::ArrowRight);
    h.key(Key::ArrowRight);
    let (strip, at) = (h.app.strip.items.clone(), h.app.strip.at);
    assert_eq!(at, 2);
    let before = h.app.library.places.clone();
    write_wav(&pack.join("Synths/New.wav"), beep(500.0), 0.8);
    std::fs::write(pack.join("Synths/New.wav.asd"), b"from Ableton").unwrap();
    assert!(h.wait_for(15.0, |app| at_rest(app, 35)), "the new sample didn't show up");
    h.wait(0.3);
    assert_eq!(h.app.library.places[..34], before[..], "the others stay where they are");
    assert_eq!((&h.app.strip.items, h.app.strip.at), (&strip, at));
    assert_eq!(h.app.outcome.count, 35);

    // Another sound in the same file.
    let (new, _) = place(h, "New");
    let fingerprint = h.app.library.samples[new as usize].fingerprint;
    write_wav(&pack.join("Synths/New.wav"), beep(300.0), 1.2);
    assert!(h.wait_for(15.0, |app| app.library.samples[new as usize].fingerprint != fingerprint && at_rest(app, 35)), "the change didn't show up");

    // A pack gets another name: it's all still there, with what the user did.
    let (kick, spot) = place(h, "Kick 05");
    h.app.toggle_favourite(kick);
    h.app.walk = vec![kick, new];
    h.app.current = Some(kick);
    h.app.exclude(&pack.join("Kicks"), true);
    let folder = h.app.library.samples[kick as usize].folder;
    h.app.filter.folders.toggle(folder, Rule::Show);
    h.wait(0.2);
    std::fs::rename(pack.join("Kicks"), pack.join("Best Kicks")).unwrap();
    let renamed = pack.join("Best Kicks/Kick 05.wav");
    assert!(h.wait_for(15.0, |app| app.library.find(&renamed).is_some() && at_rest(app, 35)), "the new name didn't show up");
    h.wait(0.3);
    assert_eq!(place(h, "Kick 05"), (kick, spot));
    assert!(h.app.library.samples[kick as usize].marks.favourite);
    assert_eq!((h.app.walk.as_slice(), h.app.current), (&[kick, new][..], Some(kick)));
    assert_eq!(h.app.prefs.excluded.keys().collect::<Vec<_>>(), [&pack.join("Best Kicks").to_string_lossy().into_owned()]);
    assert_eq!(h.app.outcome.count, 0, "it's still excluded, and the filter still shows only this one");
    h.app.exclude(&pack.join("Best Kicks"), false);
    h.wait(0.2);
    assert_eq!(h.app.outcome.count, 14);
    h.app.filter.clear();

    // One file gets another name.
    std::fs::rename(&renamed, pack.join("Best Kicks/Favourite.wav")).unwrap();
    assert!(h.wait_for(15.0, |app| app.library.samples[kick as usize].name == "Favourite" && at_rest(app, 35)));
    assert!(h.app.library.samples[kick as usize].marks.favourite);

    // Deleted ones leave, also from the walk.
    std::fs::remove_file(pack.join("Best Kicks/Favourite.wav")).unwrap();
    std::fs::remove_dir_all(pack.join("Closed Hats")).unwrap();
    assert!(h.wait_for(15.0, |app| at_rest(app, 20)), "the deleted samples are still there");
    h.wait(0.3);
    assert_eq!((h.app.walk.len(), h.app.current, h.app.outcome.count), (1, None, 20));
    assert_eq!(h.app.library.samples[h.app.walk[0] as usize].name, "New");
}

#[test]
fn a_folder_that_goes_away_for_a_while_keeps_its_samples() {
    let mut s = small("unplugged");
    let h = &mut s.h;
    let (pack, away) = (s.folder.join("pack"), s.folder.join("away"));
    let shown = |h: &mut Harness, limit: f64| {
        let start = Instant::now();
        while start.elapsed().as_secs_f64() < limit {
            h.frame(Vec::new());
            assert_eq!(h.app.library.len(), 34);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    std::fs::rename(&pack, &away).unwrap();
    shown(h, 7.0);
    write_wav(&away.join("Synths/Meanwhile.wav"), beep(400.0), 0.8);
    std::fs::rename(&away, &pack).unwrap();
    assert!(h.wait_for(15.0, |app| at_rest(app, 35)), "it wasn't noticed that the folder is back");
    // And it's watched again.
    write_wav(&pack.join("Synths/Afterwards.wav"), beep(600.0), 0.8);
    assert!(h.wait_for(15.0, |app| at_rest(app, 36)));
}

#[test]
fn a_removed_pack_stays_out_when_the_folder_around_it_is_renamed() {
    let mut s = small("renamed-around");
    let h = &mut s.h;
    let ctx = h.ctx.clone();
    let pack = s.folder.join("pack");
    std::fs::create_dir_all(pack.join("Maker")).unwrap();
    std::fs::rename(pack.join("Kicks"), pack.join("Maker/Kicks")).unwrap();
    std::fs::rename(pack.join("Synths"), pack.join("Maker/Synths")).unwrap();
    assert!(h.wait_for(15.0, |app| app.library.find(&pack.join("Maker/Synths/Synth 00.wav")).is_some() && at_rest(app, 34)));
    h.app.remove_folder(&ctx, &pack.join("Maker/Kicks"));
    assert!(h.wait_for(15.0, |app| at_rest(app, 20)));
    std::fs::rename(pack.join("Maker"), pack.join("Producer")).unwrap();
    assert!(h.wait_for(15.0, |app| app.library.find(&pack.join("Producer/Synths/Synth 00.wav")).is_some() && at_rest(app, 20)));
    h.wait(0.3);
    assert_eq!(h.app.roots.removed, [pack.join("Producer/Kicks")]);
}

#[test]
fn ticks_show_what_is_included() {
    let mut s = small("ticks");
    let h = &mut s.h;
    let pack = s.folder.join("pack");
    let tick = |h: &Harness, name: &str| {
        let rows = h.app.pack_rows();
        rows.iter().find(|r| h.app.library.folders[r.folder as usize].name == name).map(|r| r.included).unwrap()
    };
    assert_eq!((tick(h, "pack"), tick(h, "Kicks")), (Some(true), Some(true)));
    h.app.exclude(&pack.join("Kicks"), true);
    assert_eq!((tick(h, "pack"), tick(h, "Kicks"), tick(h, "Synths")), (None, Some(false), Some(true)));
    // The same the other way round: everything's out but one.
    h.app.exclude(&pack, true);
    assert_eq!((tick(h, "pack"), tick(h, "Kicks")), (Some(false), Some(false)));
    h.app.exclude(&pack.join("Kicks"), false);
    assert_eq!((tick(h, "pack"), tick(h, "Kicks"), tick(h, "Synths")), (None, Some(true), Some(false)));
    // A click on a mixed one takes everything in.
    h.app.prefs.show_packs = true;
    h.wait(0.2);
    h.click_on(Id::unique("pack").with(&pack).with("include"));
    h.wait(0.2);
    assert_eq!((tick(h, "pack"), tick(h, "Synths"), h.app.outcome.count), (Some(true), Some(true), 34));

    // What was chosen when this had another name still counts.
    let old: Preferences = serde_json::from_str(r#"{"muted": {"/s/Pack": true}}"#).unwrap();
    assert_eq!(old.excluded.get("/s/Pack"), Some(&true));
}

#[test]
fn packs_are_added_and_removed_in_their_panel() {
    let folder = std::env::temp_dir().join(format!("sample-space-ui-first-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let (pack, empty) = (folder.join("Pack"), folder.join("Empty"));
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::create_dir_all(&empty).unwrap();
    (0..3).for_each(|i| write_wav(&pack.join(format!("Note {i}.wav")), beep(300.0 + 50.0 * i as f32), 0.4));
    let mut s = Small { h: Harness::new((1320.0, 840.0), Some(folder.join("library.redb"))), folder: folder.clone() };
    let h = &mut s.h;
    assert!(h.wait_for(10.0, |app| app.roots_known && !app.looking));
    h.wait(0.3);
    let shown = |h: &Harness, id: Id| h.ctx.read_response(id).is_some();
    let row = |path: &Path| Id::unique("pack").with(path);

    // It starts where packs are added, and finds the way back there.
    assert!(h.app.prefs.show_packs && shown(h, Id::unique("add-packs")));
    assert!(!shown(h, Id::unique("open-packs")) && !shown(h, Id::unique("rescan")));
    h.app.prefs.show_packs = false;
    h.wait(0.2);
    h.click_on(Id::unique("open-packs"));
    assert!(h.app.prefs.show_packs);

    // Only the panel takes folders, and it shows up for them.
    h.app.prefs.show_packs = false;
    h.wait(0.2);
    let (panel, map) = (pos2(100.0, 400.0), pos2(600.0, 400.0));
    h.hovered_files = vec![pack.join("Note 0.wav")];
    h.app.files_at(Some(map));
    h.wait(0.2);
    assert!(!shown(h, Id::unique("add-packs")), "samples on their way out aren't packs");
    h.hovered_files.clear();
    h.wait(0.1);
    h.hovered_files = vec![pack.clone()];
    h.wait(0.2);
    assert!(shown(h, Id::unique("add-packs")) && !h.app.prefs.show_packs);
    let drop_at = |h: &mut Harness, at: Pos2, path: &Path| {
        h.hovered_files.clear();
        h.app.files_at(Some(at));
        h.dropped_files = vec![path.to_owned()];
        h.wait(0.2);
    };
    drop_at(h, map, &pack);
    assert!(h.app.roots.folders.is_empty() && !h.app.prefs.show_packs);
    drop_at(h, panel, &pack.join("Note 0.wav"));
    assert!(h.app.roots.folders.is_empty());
    drop_at(h, panel, &pack);
    assert!(h.app.prefs.show_packs && h.wait_for(10.0, |app| at_rest(app, 3)));

    // A folder without samples is there too, or it couldn't be removed.
    drop_at(h, panel, &empty);
    assert!(h.wait_for(10.0, |app| !app.looking));
    h.wait(0.2);
    assert!(shown(h, row(&pack).with("include")) && !shown(h, row(&empty).with("include")));
    h.click_on(row(&empty).with("remove"));
    h.wait(0.2);
    assert_eq!(h.app.roots.folders, [pack.clone()]);

    // The last one goes, and it's like at the beginning.
    h.click_on(row(&pack).with("remove"));
    assert!(h.wait_for(10.0, |app| app.library.is_empty() && !app.looking));
    h.wait(0.2);
    assert!(h.app.roots.folders.is_empty() && !shown(h, Id::unique("rescan")));

    // None of it is in the settings or the top bar anymore.
    h.click_on(Id::unique("settings"));
    h.wait(0.4);
    assert!(shown(h, Id::unique("show-keys")));
    for old in ["add-folder", "welcome-add"] {
        assert!(!shown(h, Id::unique(old)));
    }
}

#[test]
fn looking_for_changes_always_gets_an_answer() {
    let mut s = small("asked");
    let h = &mut s.h;
    h.wait(6.0);
    h.app.prefs.show_packs = true;
    h.wait(0.2);
    h.click_on(Id::unique("rescan"));
    assert!(h.app.asked);
    assert!(h.wait_for(10.0, |app| !app.asked && app.toasts.is_visible()), "no answer");
}

/// What the genres find in the real library: `cargo test --release --lib genres_in_the_library -- --ignored --nocapture`.
#[test]
#[ignore = "needs a library; see the module docs"]
fn genres_in_the_library() {
    use crate::classify::genre::Genre;
    let mut h = with_samples((1320.0, 840.0));
    let started = Instant::now();
    h.app.library.refresh();
    println!("refreshed in {:.0} ms", started.elapsed().as_secs_f64() * 1e3);
    let library = &h.app.library;
    let packs = library.packs();
    for genre in Genre::ALL {
        let count = |test: &dyn Fn(&crate::library::Sample) -> bool| library.samples.iter().filter(|s| !s.duplicate && test(s)).count();
        let named = count(&|s| s.named_genres & genre.bit() != 0);
        if named > 0 {
            let kinds = [Kind::Kick, Kind::Snare, Kind::Clap, Kind::Hat, Kind::Cymbal, Kind::Percussion, Kind::DrumLoop, Kind::Bass, Kind::Melodic, Kind::Vocal, Kind::Effect];
            let heard: Vec<String> = kinds
                .iter()
                .map(|k| (k, count(&|s| s.kind().is_within(*k) && s.genres() & !s.named_genres & genre.bit() != 0)))
                .filter(|(_, n)| *n > 0)
                .map(|(k, n)| format!("{} {n}", k.label()))
                .collect();
            println!("{:18} named {named:5}  heard: {}", genre.label(), heard.join(", "));
        }
    }
    for text in std::env::var("SEARCHES").unwrap_or("trap snare,house kick,dnb loop,dubstep bass".into()).split(',') {
        let query = crate::query::Query::new(text, library.genres);
        let mut from = std::collections::BTreeMap::<&str, usize>::new();
        library.samples.iter().filter(|s| !s.duplicate && query.matches(s)).for_each(|s| *from.entry(&library.folders[packs[s.folder as usize] as usize].name).or_default() += 1);
        let mut from: Vec<_> = from.into_iter().collect();
        from.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        println!("{text}: {} {:?}", from.iter().map(|f| f.1).sum::<usize>(), &from[..from.len().min(12)]);
    }
}

/// A dot the map can be scrolled to, so that it's right there under a spot of the window.
fn put_a_dot_at(h: &mut Harness, spot: Pos2) {
    let map = h.rect_of(Id::unique("map"));
    h.app.map.look_at_for_test(0, spot, map);
    h.wait(0.3);
}

#[test]
fn only_presses_on_the_map_itself_pick_samples() {
    let mut s = small("claims");
    let h = &mut s.h;
    for hover in [false, true] {
        h.app.prefs.play_on_hover = hover;
        for side in [0usize, 1] {
            let grip = h.rect_of(Id::unique("pane-grip").with(side));
            let inside = if side == 0 { 1.0 } else { -1.0 };
            // On the part of the handle that lies over the map, and on the map right next to it.
            for off in [-0.5, 1.5, 4.0, 8.0] {
                let edge = if side == 0 { grip.right() } else { grip.left() };
                let from = pos2(edge + inside * off, grip.center().y);
                put_a_dot_at(h, from + vec2(inside * 6.0, 0.0));
                h.app.current = None;
                let width = h.rect_of(Id::unique("map")).width();
                h.move_to(from);
                h.button(true);
                for step in 1..=12 {
                    h.move_to(from + vec2(inside * 5.0 * step as f32, 0.0));
                }
                let resized = (h.rect_of(Id::unique("map")).width() - width).abs() > 20.0;
                assert_eq!(resized, off < 0.0, "side {side}, {off} off, hover {hover}");
                assert_eq!(h.app.current.is_some(), !resized, "side {side}, {off} off, hover {hover}: one or the other");
                h.move_to(from);
                h.button(false);
                h.move_to(pos2(660.0, 4.0));
                h.wait(0.1);
            }
        }
    }
    h.app.prefs.play_on_hover = false;

    // Nor does what lies on top of the map.
    let slider = h.rect_of(Id::unique("density"));
    put_a_dot_at(h, slider.center());
    h.app.current = None;
    h.move_to(slider.center());
    h.button(true);
    h.move_to(slider.center() + vec2(20.0, 0.0));
    h.button(false);
    assert_eq!(h.app.current, None, "the slider");

    // The map still does.
    let middle = h.rect_of(Id::unique("map")).center();
    put_a_dot_at(h, middle);
    h.move_to(middle);
    h.button(true);
    assert!(h.app.current.is_some());
    h.button(false);
}

#[test]
fn undo_goes_back_through_every_sound() {
    let mut s = small("back");
    let h = &mut s.h;
    let map = h.rect_of(Id::unique("map"));
    let mut seen = Vec::new();
    // Clicked on the map, after a search that had the keyboard.
    command(h, Key::F);
    h.frame(vec![Event::Text("a".into())]);
    h.key(Key::Backspace);
    for i in [3u32, 17, 30] {
        h.app.map.look_at_for_test(i, map.center(), map);
        h.wait(0.3);
        h.move_to(map.center());
        h.button(true);
        h.button(false);
        assert_eq!(h.app.current, Some(i));
        seen.push(i);
    }
    // By key: similar ones, neighbours on the map, a random one.
    for key in [Key::ArrowRight, Key::ArrowRight, Key::R] {
        h.key(key);
        seen.push(h.app.current.unwrap());
    }
    // Playing the same one again is no step.
    let ctx = h.ctx.clone();
    h.app.go_to(&ctx, *seen.last().unwrap());
    seen.dedup();
    // Cmd+Z, and on a Mac Ctrl+Z as well.
    for (i, before) in seen.iter().rev().skip(1).enumerate() {
        with(h, if i % 2 == 0 { Modifiers::COMMAND } else { Modifiers { ctrl: true, ..Modifiers::NONE } }, Key::Z);
        assert_eq!(h.app.current, Some(*before), "step {i} of {seen:?}");
        assert!(h.app.player.position().is_some() || h.app.strip.items.contains(before));
    }
    command(h, Key::Z);
    assert_eq!(h.app.current, Some(seen[0]), "there's nothing before the first");
}
