//! The interface. [`App`] holds its state and draws a frame; the window around it (see `main.rs`)
//! carries out what it can't do itself, like dragging files into other apps.

mod deck;
mod icons;
mod keys;
mod list;
mod map;
mod menus;
pub mod packs;
mod panes;
pub mod prefs;
#[cfg(test)]
mod preview;
mod search;
mod sidebar;
mod theme;
mod widgets;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, bounded};
use eframe::egui::{
    self, Align2, Context, Event, FontData, FontDefinitions, FontFamily, Id, Key, Pos2, Rect, Sense, Ui, Vec2,
    emath::easing, pos2, vec2,
};

use crate::audio::player::Player;
use crate::filter::{Filter, Outcome};
use crate::library::service::{self, Event as Work, Service};
use crate::library::{Library, Prepared, Roots, Sample};
use crate::property::{Property, Scale};
use crate::walk;
use keys::{KEYS, chord};
use map::{Arrangement, ColorBy, MapEvent, MapView, Scene};
use menus::Menu;
use prefs::Preferences;
use theme::{DARK, LIGHT, Palette, ThemeType, kind_color};
use widgets::{Toasts, Tone, font};

pub const DEFAULT_SIZE: Vec2 = vec2(1320.0, 840.0);
pub const MIN_SIZE: Vec2 = vec2(820.0, 620.0);
const BAR_HEIGHT: f32 = 32.0;
const BAND_MARGIN: f32 = 7.0;
const FIELD_HEIGHT: f32 = 20.0;
const DECK_HEIGHT: f32 = 104.0;
/// Between updates of the map while a scan is on. Each one moves every dot.
const SCAN_REFRESH: Duration = Duration::from_millis(400);
/// How many relatives the strip shows, and the map circles.
const SIMILAR: usize = 24;

/// Things only the window can do.
pub enum Request {
    /// Drag these files out of the window. The pointer's button is down. The color and waveform of
    /// the first one make the picture under the pointer.
    Drag { files: Vec<PathBuf>, color: [u8; 3], wave: Vec<u8> },
    /// Put these files on the clipboard.
    Copy(Vec<PathBuf>),
    Reveal(PathBuf),
}

/// The samples most like one, in order. Stepping through keeps the strip in place.
#[derive(Default)]
struct Strip {
    items: Vec<u32>,
    at: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Walk,
    Favourites,
}

/// How things were before a step.
struct Step {
    /// The current sample.
    from: Option<u32>,
    /// The walk, if the step changed it.
    walk: Option<Vec<u32>>,
}

enum Picked {
    Roots(Vec<PathBuf>),
    Export { folder: PathBuf, files: Vec<PathBuf> },
}

pub struct App {
    library: Library,
    roots: Roots,
    roots_known: bool,
    /// The ones among them that aren't there right now.
    offline: Vec<PathBuf>,
    /// The folders haven't been gone through since they last changed.
    looking: bool,
    /// The user wants to know whether anything changed.
    asked: bool,
    /// Where the pointer is with files from another app, if that's known.
    files_at: Option<Pos2>,
    /// How many files are over the window, and whether there are folders among them.
    files_over: (usize, bool),
    service: Option<Service>,
    player: Player,
    prefs: Preferences,
    prefs_file: Option<PathBuf>,
    saved_prefs: Preferences,

    filter: Filter,
    outcome: Outcome,
    /// What `outcome` was worked out from.
    outcome_key: Option<(u64, Filter, BTreeMap<String, bool>)>,
    scales: HashMap<Property, (Scale, Vec<f32>)>,

    map: MapView,
    map_key: Option<(u64, Arrangement)>,
    color_key: Option<(u64, ColorBy, u32)>,

    current: Option<u32>,
    strip: Strip,
    walk: Vec<u32>,
    selected: HashSet<u32>,
    select_from: Option<usize>,
    tab: Tab,

    /// Files done and files to do, while a scan is on.
    scan: Option<(usize, usize)>,
    /// Samples a scan found that aren't on the map yet, and when the last ones were put there.
    arrived: Vec<Prepared>,
    placed_at: Instant,
    /// Goes up when samples move to other places in the library, which outdates a layout.
    generation: u64,
    laying_out: bool,

    menu: Option<Menu>,
    menu_anchor: Rect,
    toasts: Toasts,
    picking: Option<Receiver<Option<Picked>>>,
    requests: Vec<Request>,
    focus_search: bool,
    /// What can be searched in, for the library at a revision.
    places: Vec<search::Place>,
    places_key: Option<u64>,
    /// The row of the search menu the arrow keys are on.
    search_at: Option<usize>,
    search_scroll: bool,
    /// The same for the other menus.
    menu_at: Option<usize>,
    menu_enter: bool,
    menu_grid: menus::Grid,
    anchors: HashMap<Menu, Rect>,
    /// What can be undone, the latest last.
    history: Vec<Step>,
    /// The edge of a side panel that's being dragged.
    grip: Option<panes::Grip>,
    list_offset: f32,
    /// A row the list has to scroll to.
    list_to: Option<usize>,
    random: u64,
    visuals_key: Option<u32>,
}

impl App {
    /// `folder` is where the library and the preferences are kept.
    pub fn new(ctx: &Context, folder: &Path) -> Self {
        let wake = {
            let ctx = ctx.clone();
            Arc::new(move || ctx.request_repaint())
        };
        let prefs_file = folder.join("preferences.json");
        let prefs = Preferences::load(&prefs_file);
        Self::with(ctx, prefs, Some(prefs_file), Some(Service::start(folder.join("library.redb"), wake)))
    }

    fn with(ctx: &Context, prefs: Preferences, prefs_file: Option<PathBuf>, service: Option<Service>) -> Self {
        build_fonts(ctx);
        let library = Library::default();
        let filter = Filter { show_duplicates: prefs.show_duplicates, ..Filter::default() };
        let player = Player::new();
        player.set_volume(prefs.volume);
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Self {
            outcome: filter.apply(&library, &[]),
            library,
            roots: Roots::default(),
            roots_known: false,
            offline: Vec::new(),
            looking: true,
            asked: false,
            files_at: None,
            files_over: (0, false),
            service,
            player,
            saved_prefs: prefs.clone(),
            prefs,
            prefs_file,
            filter,
            outcome_key: None,
            scales: HashMap::new(),
            map: MapView::default(),
            map_key: None,
            color_key: None,
            current: None,
            strip: Strip::default(),
            walk: Vec::new(),
            selected: HashSet::new(),
            select_from: None,
            tab: Tab::Walk,
            scan: None,
            arrived: Vec::new(),
            placed_at: Instant::now(),
            generation: 0,
            laying_out: false,
            menu: None,
            menu_anchor: Rect::NOTHING,
            toasts: Toasts::default(),
            picking: None,
            requests: Vec::new(),
            focus_search: false,
            places: Vec::new(),
            places_key: None,
            search_at: None,
            search_scroll: false,
            menu_at: None,
            menu_enter: false,
            menu_grid: menus::Grid::default(),
            anchors: HashMap::new(),
            history: Vec::new(),
            grip: None,
            list_offset: 0.0,
            list_to: None,
            random: seed | 1,
            visuals_key: None,
        }
    }

    /// What the window has to do now.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Where the pointer is while files are dragged over the window or dropped onto it.
    pub fn files_at(&mut self, at: Option<Pos2>) {
        self.files_at = at;
    }

    pub fn show_problem(&mut self, ctx: &Context, text: String) {
        self.toasts.show(ctx, text, Tone::Warning);
    }

    pub fn show_success(&mut self, ctx: &Context, text: String) {
        self.toasts.show(ctx, text, Tone::Success);
    }

    /// Draws a frame. `inset` is the room the window's own buttons need at the start of the top bar.
    pub fn update(&mut self, ui: &mut Ui, inset: f32) {
        let ctx = ui.ctx().clone();
        let light = ctx.animate_bool_with_time_and_easing(
            Id::unique("theme"),
            self.prefs.theme == ThemeType::Light,
            0.3,
            easing::cubic_in_out,
        );
        let pal = Palette::lerp(&DARK, &LIGHT, light);
        if self.visuals_key != Some(light.to_bits()) {
            self.visuals_key = Some(light.to_bits());
            ctx.set_visuals(pal.visuals(light < 0.5));
        }

        self.handle_work(&ctx);
        self.poll_picker(&ctx);
        self.refresh_views(&ctx, light);

        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, pal.band);
        let bar = Rect::from_min_size(full.min, vec2(full.width(), BAR_HEIGHT));
        let body = Rect::from_min_max(pos2(full.left(), bar.bottom()), full.max).shrink(BAND_MARGIN);
        let deck = Rect::from_min_max(pos2(body.left(), body.bottom() - DECK_HEIGHT), body.max);
        let above = Rect::from_min_max(body.min, pos2(body.right(), deck.top() - BAND_MARGIN));
        let panes::Split { sides: [sidebar, list], shown, map: panel } = self.split(&ctx, above);

        self.accept_drops(&ctx, sidebar);
        self.top_bar(ui, bar, inset, &pal);
        if shown[0] > 0.0 {
            self.sidebar(ui, sidebar, light, &pal);
        }
        self.show_map(ui, panel, light, &pal);
        if shown[1] > 0.0 {
            self.list(ui, list, light, &pal);
        }
        self.grips(ui, above, [sidebar, list], &pal);
        self.deck(ui, deck, light, &pal);
        self.toasts.paint(ui, panel, &pal);
        self.menus(&ctx, light, &pal);

        self.handle_keys(&ctx);
        if self.player.take_failure() {
            self.toasts.show(&ctx, "Couldn't play that file. It may have been moved or be damaged", Tone::Warning);
        }
        if self.player.is_loading() {
            ctx.request_repaint();
        }
        self.save_prefs(&ctx);
    }

    fn show_map(&mut self, ui: &mut Ui, panel: Rect, light: f32, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let scene = Scene {
            library: &self.library,
            visible: &self.outcome.visible,
            present: &self.outcome.present,
            current: self.current,
            playing: self.player.position(),
            walk: &self.walk,
            similar: &self.strip.items,
            hints: self.prefs.show_hints && !self.toasts.is_visible(),
        };
        let event = self.map.show(ui, panel, &scene, light, pal);
        if self.library.is_empty() {
            self.welcome(ui, panel, pal);
            return;
        }
        let filtered = self.filter.is_active();
        self.map.zoom_buttons(ui, panel, &self.outcome.visible, filtered, pal);
        self.map.density_slider(ui, panel, &mut self.prefs.density, pal);
        match event {
            Some(MapEvent::Pick(sample)) => self.pick(&ctx, sample),
            Some(MapEvent::Hover(sample)) if self.prefs.play_on_hover => self.pick(&ctx, sample),
            Some(MapEvent::DragOut(sample)) => {
                self.drag_out(&[sample]);
                self.map.cancel_gesture();
            }
            _ => {}
        }
        if self.outcome.count == 0 {
            let center = panel.center();
            let silent = !self.outcome.present.contains(&true);
            let (text, way_out) = if silent { ("Every pack is excluded", "Include all") } else { ("Nothing matches these filters", "Clear all filters") };
            ui.painter().text(center - vec2(0.0, 12.0), Align2::CENTER_CENTER, text, font(16.0), pal.text);
            let link = Rect::from_center_size(center + vec2(0.0, 14.0), vec2(120.0, 22.0));
            if widgets::link(ui, link, Id::unique("clear-empty"), way_out, Align2::CENTER_CENTER, pal).clicked() {
                if silent {
                    self.prefs.excluded.clear();
                } else {
                    self.filter.clear();
                }
            }
        }
    }

    /// What the map says while there's nothing on it. Packs are added in the sidebar.
    fn welcome(&mut self, ui: &mut Ui, panel: Rect, pal: &Palette) {
        if !self.roots_known {
            return;
        }
        let center = panel.center();
        let painter = ui.painter().clone();
        if !self.roots.folders.is_empty() {
            let text = if self.looking || self.scan.is_some() { "Listening to your samples…" } else { "There are no samples in your packs" };
            painter.text(center, Align2::CENTER_CENTER, text, font(16.0), pal.text);
            return;
        }
        painter.text(center - vec2(0.0, 30.0), Align2::CENTER_CENTER, "Start with a sample pack", font(20.0), pal.text);
        let text = "Add one in the panel on the left. Every sound gets a place on this map, next to the ones it sounds like.";
        let mut job = egui::text::LayoutJob::simple(text.to_owned(), font(13.0), pal.text_dim, (panel.width() - 60.0).min(400.0));
        job.halign = egui::Align::Center;
        let galley = painter.layout_job(job);
        let below = center.y - 8.0 + galley.size().y;
        painter.galley(pos2(center.x, center.y - 8.0), galley, pal.text_dim);
        if !self.prefs.show_packs || !self.prefs.sidebar.open {
            let link = Rect::from_center_size(pos2(center.x, below + 18.0), vec2(120.0, 22.0));
            if widgets::link(ui, link, Id::unique("open-packs"), "Go to Packs", Align2::CENTER_CENTER, pal).clicked() {
                self.open_packs();
            }
        }
    }

    // ---- Background work ----

    fn handle_work(&mut self, ctx: &Context) {
        let Some(service) = &self.service else {
            return;
        };
        let mut layout_due = false;
        let mut changed = false;
        let mut refolder = false;
        let mut renamed = Vec::new();
        // A frame's worth at a time, so a fast scan can't freeze the window.
        for work in service.events.try_iter().take(12).collect::<Vec<_>>() {
            if !matches!(work, Work::Added(_) | Work::ScanProgress { .. }) {
                changed |= place(&mut self.library, &mut self.arrived, &self.roots.folders);
            }
            match work {
                Work::Roots(roots) => {
                    // There's nothing to filter before there are packs.
                    if !self.roots_known && roots.folders.is_empty() {
                        self.open_packs();
                    }
                    self.roots = roots;
                    self.roots_known = true;
                }
                Work::Added(batch) if self.scan.is_some() => self.arrived.extend(batch),
                Work::Added(batch) => {
                    let before = self.library.len();
                    self.library.add(batch, &self.roots.folders);
                    changed = true;
                    // The first load comes with its layout, but the index has to be built again.
                    layout_due |= before == 0 && self.library.settled == self.library.len();
                }
                Work::Removed(paths) => {
                    let gone: HashSet<PathBuf> = paths.into_iter().collect();
                    let moved = self.library.retain(|sample| !gone.contains(&sample.path));
                    self.follow(&moved);
                    refolder = true;
                    changed = true;
                    layout_due = true;
                }
                Work::Moved { samples, folders } => {
                    let mut marks = Vec::new();
                    for (from, prepared) in samples {
                        let saved = prepared.sample.marks;
                        let Some(at) = self.library.move_to(&from, prepared) else {
                            continue;
                        };
                        let sample = &self.library.samples[at as usize];
                        // Changed while the scan was on.
                        if sample.marks != saved {
                            marks.push((sample.path.to_string_lossy().into_owned(), sample.marks));
                        }
                    }
                    if !marks.is_empty() && let Some(service) = &self.service {
                        service.save_marks(marks);
                    }
                    for (from, to) in &folders {
                        self.prefs.excluded = std::mem::take(&mut self.prefs.excluded)
                            .into_iter()
                            .map(|(path, on)| match service::rebase(Path::new(&path), from, to) {
                                Some(path) => (path.to_string_lossy().into_owned(), on),
                                None => (path, on),
                            })
                            .collect();
                    }
                    renamed.extend(folders);
                    refolder = true;
                    changed = true;
                }
                Work::ScanStarted { total } => self.scan = Some((0, total)),
                Work::ScanProgress { done } => {
                    if let Some(scan) = &mut self.scan {
                        scan.0 = done;
                    }
                }
                Work::ScanFinished(outcome) => {
                    self.scan = None;
                    self.looking = false;
                    let asked = std::mem::take(&mut self.asked);
                    // Without anything new there are still no places after an update of the model.
                    layout_due |= outcome.added > 0 || self.library.settled < self.library.len();
                    if let Some((text, tone)) = tell(&outcome) {
                        self.toasts.show(ctx, text, tone);
                    } else if asked && self.offline.is_empty() {
                        self.toasts.show(ctx, "Nothing has changed in your packs", Tone::Info);
                    }
                }
                Work::Offline(folders) => {
                    if !folders.is_empty() {
                        let names: Vec<String> = folders.iter().map(|f| tilde(f)).collect();
                        self.toasts.show(ctx, format!("Not available right now: {}", names.join(", ")), Tone::Warning);
                    }
                    self.offline = folders;
                }
                Work::LaidOut(result) => {
                    self.laying_out = false;
                    if result.generation == self.generation && result.points.len() <= self.library.len() {
                        self.finish_layout(result);
                        changed = true;
                    } else {
                        layout_due = true;
                    }
                }
                Work::Failed(reason) => self.toasts.show(ctx, reason, Tone::Warning),
            }
        }
        if !self.arrived.is_empty() {
            if self.placed_at.elapsed() >= SCAN_REFRESH {
                changed |= place(&mut self.library, &mut self.arrived, &self.roots.folders);
            } else {
                ctx.request_repaint_after(SCAN_REFRESH);
            }
        }
        if refolder {
            self.refolder(&renamed);
        }
        if changed {
            self.placed_at = Instant::now();
            self.library.refresh();
        }
        if layout_due && !self.library.is_empty() && self.scan.is_none() {
            self.request_layout();
        }
        if self.service.as_ref().is_some_and(|s| !s.events.is_empty()) {
            ctx.request_repaint();
        }
    }

    fn request_layout(&mut self) {
        if let Some(service) = &self.service {
            let library = &self.library;
            service.lay_out(library.embeddings.clone(), library.places.clone(), library.settled, self.generation);
            self.laying_out = true;
        }
    }

    fn finish_layout(&mut self, result: crate::library::service::LaidOut) {
        let count = result.points.len();
        let moved = self.library.settled < count;
        self.library.places[..count].copy_from_slice(&result.points);
        for (sample, rarity) in self.library.samples.iter_mut().zip(&result.rarity) {
            sample.rarity = *rarity;
        }
        self.library.index = result.index;
        self.library.settled = self.library.settled.max(count);
        if moved && let Some(service) = &self.service {
            let places = self.library.samples[..count]
                .iter()
                .zip(&result.points)
                .map(|(s, p)| (s.path.to_string_lossy().into_owned(), (*p, s.rarity)))
                .collect();
            service.save_places(places);
        }
        self.renew_strip();
    }

    /// Samples have moved to other places in the library.
    fn follow(&mut self, moved: &[Option<u32>]) {
        let to = |i: u32| moved.get(i as usize).copied().flatten();
        self.current = self.current.and_then(to);
        self.walk = self.walk.iter().filter_map(|i| to(*i)).collect();
        self.selected = self.selected.iter().filter_map(|i| to(*i)).collect();
        self.history = std::mem::take(&mut self.history)
            .into_iter()
            .map(|step| Step { from: step.from.and_then(to), walk: step.walk.map(|walk| walk.into_iter().filter_map(to).collect()) })
            .filter(|step| step.from.is_some() || step.walk.is_some())
            .collect();
        self.strip.items = self.strip.items.iter().filter_map(|i| to(*i)).collect();
        match self.strip.items.iter().position(|i| Some(*i) == self.current) {
            Some(at) => self.strip.at = at,
            None => self.strip = Strip::default(),
        }
        self.select_from = None;
        self.map.compact(moved);
        self.generation += 1;
    }

    /// The folders of the library may have changed, and with them their ids. `renamed` ones are
    /// still the same to the filter.
    fn refolder(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        let moved = self.library.refolder(&self.roots.folders, |path| {
            renamed.iter().find_map(|(from, to)| service::rebase(path, from, to))
        });
        self.filter.folders.follow(|folder| moved.get(folder as usize).copied().flatten());
    }

    /// Brings everything that's derived from the library and the filter up to date.
    fn refresh_views(&mut self, ctx: &Context, light: f32) {
        let now = ctx.input(|i| i.time);
        self.filter.show_duplicates = self.prefs.show_duplicates;
        let revision = self.library.revision;
        if self.places_key != Some(revision) {
            self.places = search::places(&self.library);
            self.places_key = Some(revision);
        }
        let mut filtered = false;
        if self.outcome_key.as_ref().is_none_or(|(r, f, m)| *r != revision || *f != self.filter || *m != self.prefs.excluded) {
            let outcome = self.filter.apply(&self.library, &self.excluded());
            let present = outcome.present != self.outcome.present;
            filtered = present || outcome.visible != self.outcome.visible;
            self.outcome = outcome;
            self.outcome_key = Some((revision, self.filter.clone(), self.prefs.excluded.clone()));
            if present && self.scan.is_none() {
                self.renew_strip();
            }
        }
        let how = Arrangement {
            axes: (self.prefs.x, self.prefs.y),
            density: self.prefs.density,
            by_pack: self.prefs.color == ColorBy::Pack,
            // A few new ones don't unsettle the rest.
            busy: self.scan.is_some_and(|(_, total)| total * 4 > self.library.len()),
        };
        if filtered || self.map_key != Some((revision, how)) {
            let same = |test: &dyn Fn(&(u64, Arrangement)) -> bool| self.map_key.as_ref().is_some_and(test);
            // Dragging the slider moves the dots along with it.
            let seconds = match () {
                _ if !same(&|k| k.0 == revision && k.1.axes == how.axes) => 0.9,
                _ if !same(&|k| k.1.density == how.density) => 0.15,
                _ => 0.5,
            };
            if !same(&|k| k.0 == revision) {
                self.scales.clear();
            }
            self.map.arrange(&self.library, &self.outcome.visible, &self.outcome.present, how, now, seconds);
            self.map_key = Some((revision, how));
        }
        let key = (revision, self.prefs.color, light.to_bits());
        if self.color_key != Some(key) {
            self.map.recolor(&self.library, self.prefs.color, light);
            self.color_key = Some(key);
        }
    }

    /// The scale of a property over the whole library, and how its values are spread.
    fn scale(&mut self, property: Property) -> &(Scale, Vec<f32>) {
        let library = &self.library;
        self.scales.entry(property).or_insert_with(|| {
            const BINS: usize = 36;
            let values: Vec<f32> = library.samples.iter().filter_map(|s| property.value(s)).collect();
            let scale = Scale::new(property, values.iter().copied());
            let mut bins = vec![0f32; BINS];
            for value in &values {
                bins[((scale.position(*value) * BINS as f32) as usize).min(BINS - 1)] += 1.0;
            }
            let most = bins.iter().fold(1f32, |m, b| m.max(*b));
            bins.iter_mut().for_each(|b| *b = (*b / most).sqrt());
            (scale, bins)
        })
    }

    // ---- Picking samples ----

    /// Selects a sample from the map, plays it, and finds what's like it.
    fn pick(&mut self, ctx: &Context, sample: u32) {
        self.remember_current(sample);
        self.current = Some(sample);
        self.find_similar(sample);
        self.play(ctx, sample);
    }

    /// Goes to a sample from a list, without changing what the strip shows if it's in there.
    fn go_to(&mut self, ctx: &Context, sample: u32) {
        self.remember_current(sample);
        self.show_sample(ctx, sample);
    }

    /// The same as part of a step that's already remembered, or when going back.
    fn show_sample(&mut self, ctx: &Context, sample: u32) {
        self.current = Some(sample);
        match self.strip.items.iter().position(|i| *i == sample) {
            Some(at) => self.strip.at = at,
            None => self.find_similar(sample),
        }
        self.map.reveal(sample);
        self.play(ctx, sample);
    }

    fn find_similar(&mut self, sample: u32) {
        let visible = &self.outcome.visible;
        let mut items = vec![sample];
        items.extend(self.library.similar(sample, SIMILAR, |i| visible.get(i as usize).copied().unwrap_or(false)));
        self.strip = Strip { items, at: 0 };
    }

    /// The library has changed, and there may be better matches. While the user goes through the
    /// ones there are, they stay, unless some of them aren't available anymore.
    fn renew_strip(&mut self) {
        let present = |i: &u32| self.outcome.present.get(*i as usize).copied().unwrap_or(false);
        if let Some(current) = self.current
            && (self.strip.at == 0 || !self.strip.items.iter().all(present))
        {
            self.find_similar(current);
        }
    }

    fn step_similar(&mut self, ctx: &Context, by: isize) {
        if let Some(at) = self.strip.at.checked_add_signed(by)
            && let Some(sample) = self.strip.items.get(at).copied()
        {
            self.go_to(ctx, sample);
        }
    }

    fn play(&mut self, ctx: &Context, sample: u32) {
        let Some(found) = self.library.samples.get_mut(sample as usize) else {
            return;
        };
        let gain = if self.prefs.even_loudness { 10f32.powf((-13.0 - found.descriptors.loudness) / 20.0).clamp(0.1, 3.0) } else { 1.0 };
        found.marks.plays += 1;
        let path = found.path.clone();
        self.save_marks(sample);
        if let Err(error) = self.player.play(&path, gain) {
            self.toasts.show(ctx, format!("Can't play audio: {error}"), Tone::Warning);
        }
    }

    /// Takes a step from the current sample to a similar one in a random direction.
    fn nudge(&mut self, ctx: &Context) {
        let from = match self.current {
            Some(sample) => sample,
            None => {
                self.toasts.show(ctx, "Pick a sample to start from", Tone::Info);
                return;
            }
        };
        let mut random = Random(self.random);
        let (visible, walk) = (&self.outcome.visible, &self.walk);
        let accept = |i: u32| visible[i as usize] && !walk.contains(&i);
        let next = walk::nudge(&self.library, from, self.prefs.stride, accept, || random.next());
        self.random = random.0;
        let Some(next) = next else {
            self.toasts.show(ctx, "There's nothing new to nudge to with these filters", Tone::Info);
            return;
        };
        self.remember_walk();
        if !self.walk.contains(&from) {
            self.walk.push(from);
        }
        self.walk.push(next);
        self.show_tab(Tab::Walk);
        self.current = Some(next);
        self.find_similar(next);
        self.map.reveal(next);
        self.play(ctx, next);
    }

    fn show_tab(&mut self, tab: Tab) {
        if self.tab != tab {
            self.selected.clear();
        }
        self.tab = tab;
        self.select_from = None;
    }

    /// Before every change to the walk, so it can be undone.
    fn remember_walk(&mut self) {
        self.remember(Step { from: self.current, walk: Some(self.walk.clone()) });
    }

    /// Before another sample becomes the current one, so there's a way back.
    fn remember_current(&mut self, next: u32) {
        if self.current.is_some() && self.current != Some(next) {
            self.remember(Step { from: self.current, walk: None });
        }
    }

    fn remember(&mut self, step: Step) {
        self.history.push(step);
        if self.history.len() > 500 {
            self.history.remove(0);
        }
    }

    /// Goes back to the sound before the current one, and takes back what was done to the walk.
    fn undo(&mut self, ctx: &Context) {
        while let Some(step) = self.history.pop() {
            // Taking back changes to the walk on their own can leave steps that go nowhere, and packs
            // may have been excluded since.
            let from = step.from.filter(|i| Some(*i) != self.current && self.outcome.present.get(*i as usize) == Some(&true));
            if step.walk.is_none() && from.is_none() {
                continue;
            }
            if let Some(walk) = step.walk {
                self.restore_walk(walk);
            }
            if let Some(from) = from {
                self.show_sample(ctx, from);
            }
            return;
        }
    }

    /// Takes back only the latest change to the walk, whatever was listened to since.
    fn undo_walk(&mut self, ctx: &Context) {
        let Some(before) = self.history.iter_mut().rev().find_map(|step| step.walk.take()) else {
            return;
        };
        self.restore_walk(before);
        if let Some(last) = self.walk.last().copied()
            && self.current.is_none_or(|current| !self.walk.contains(&current))
        {
            self.go_to(ctx, last);
        }
    }

    fn restore_walk(&mut self, walk: Vec<u32>) {
        self.walk = walk;
        self.show_tab(Tab::Walk);
        let walk = &self.walk;
        self.selected.retain(|i| walk.contains(i));
    }

    /// Puts the current sample at the end of the walk.
    fn add_to_walk(&mut self) {
        if let Some(current) = self.current
            && !self.walk.contains(&current)
        {
            self.remember_walk();
            self.walk.push(current);
        }
        self.show_tab(Tab::Walk);
        self.list_to = self.walk.iter().position(|i| Some(*i) == self.current);
    }

    /// Up and down in the list: plays the sample it gets to. With `extend` it's selected along with
    /// the ones on the way.
    fn step_list(&mut self, ctx: &Context, by: isize, extend: bool) {
        let listed = self.listed();
        if listed.is_empty() {
            return self.step_map(ctx, vec2(0.0, by.signum() as f32));
        }
        let last = listed.len() - 1;
        let from = self.current.and_then(|current| listed.iter().position(|i| *i == current));
        let to = match from {
            Some(from) => from.saturating_add_signed(by).min(last),
            None if by == -1 => last,
            None => by.saturating_sub(1).clamp(0, last as isize) as usize,
        };
        if extend {
            let start = self.select_from.filter(|i| *i <= last).or(from).unwrap_or(to);
            self.select_from = Some(start);
            self.selected = listed[start.min(to)..=start.max(to)].iter().copied().collect();
        } else {
            self.selected.clear();
            self.select_from = None;
        }
        self.list_to = Some(to);
        if from != Some(to) {
            self.go_to(ctx, listed[to]);
        }
    }

    /// Goes to the closest dot in a direction.
    fn step_map(&mut self, ctx: &Context, direction: Vec2) {
        let next = match self.current {
            Some(current) => self.map.towards(current, direction, &self.outcome.visible),
            None => self.outcome.visible.iter().position(|v| *v).map(|i| i as u32),
        };
        if let Some(next) = next {
            self.map.reveal(next);
            self.pick(ctx, next);
        }
    }

    /// Takes samples off the list. If the current one is among them, the one after it is next.
    fn take_off(&mut self, ctx: &Context, samples: &HashSet<u32>) {
        let listed = self.listed();
        let Some(first) = listed.iter().position(|i| samples.contains(i)) else {
            return;
        };
        match self.tab {
            Tab::Walk => {
                self.remember_walk();
                self.walk.retain(|i| !samples.contains(i));
            }
            Tab::Favourites => samples.iter().filter(|i| listed.contains(i)).for_each(|i| self.toggle_favourite(*i)),
        }
        self.selected.retain(|i| !samples.contains(i));
        self.select_from = None;
        if self.current.is_some_and(|current| samples.contains(&current)) {
            let left = self.listed();
            if let Some(next) = left.get(first.min(left.len().saturating_sub(1))).copied() {
                self.list_to = Some(first.min(left.len() - 1));
                match self.tab {
                    // Taking it off was the step.
                    Tab::Walk => self.show_sample(ctx, next),
                    Tab::Favourites => self.go_to(ctx, next),
                }
            }
        }
    }

    /// Jumps to a sound that's unlike the rest of the library, and hasn't been played much.
    fn surprise(&mut self, ctx: &Context) {
        let mut random = Random(self.random);
        let mut best: Option<(f32, u32)> = None;
        for (i, sample) in self.library.samples.iter().enumerate() {
            if !self.outcome.visible[i] || Some(i as u32) == self.current {
                continue;
            }
            // Weighted sampling: the highest random^(1/weight) wins.
            let weight = sample.rarity.powi(6) / (1.0 + 4.0 * sample.marks.plays as f32) + 1e-4;
            let score = random.next().max(1e-6).ln() / weight;
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, i as u32));
            }
        }
        self.random = random.0;
        if let Some((_, sample)) = best {
            self.remember_current(sample);
            self.current = Some(sample);
            self.find_similar(sample);
            self.map.reveal(sample);
            self.play(ctx, sample);
        }
    }

    fn toggle_favourite(&mut self, sample: u32) {
        if let Some(found) = self.library.samples.get_mut(sample as usize) {
            found.marks.favourite = !found.marks.favourite;
            self.save_marks(sample);
            if self.filter.favourites {
                self.outcome_key = None;
            }
        }
    }

    fn save_marks(&self, sample: u32) {
        let sample = &self.library.samples[sample as usize];
        if let Some(service) = &self.service {
            service.save_marks(vec![(sample.path.to_string_lossy().into_owned(), sample.marks)]);
        }
    }

    /// The samples in the list on the right.
    fn listed(&self) -> Vec<u32> {
        match self.tab {
            Tab::Walk => self.walk.clone(),
            Tab::Favourites => {
                (0..self.library.len() as u32).filter(|i| self.library.samples[*i as usize].marks.favourite).collect()
            }
        }
    }

    /// What dragging and copying the list means: the selected samples, or all of them if none are.
    fn chosen(&self) -> Vec<u32> {
        let listed = self.listed();
        let selected: Vec<u32> = listed.iter().copied().filter(|i| self.selected.contains(i)).collect();
        if selected.is_empty() { listed } else { selected }
    }

    fn files(&self, samples: &[u32]) -> Vec<PathBuf> {
        samples.iter().filter_map(|i| self.library.samples.get(*i as usize)).map(|s| s.path.clone()).collect()
    }

    fn drag_out(&mut self, samples: &[u32]) {
        let Some(first) = samples.first().and_then(|i| self.library.samples.get(*i as usize)) else {
            return;
        };
        let color = kind_color(first.kind(), 0.0);
        let wave = first.wave.clone();
        self.requests.push(Request::Drag { files: self.files(samples), color: [color.r(), color.g(), color.b()], wave });
    }

    fn copy(&mut self, samples: &[u32]) {
        if !samples.is_empty() {
            self.requests.push(Request::Copy(self.files(samples)));
        }
    }

    // ---- Folders ----

    fn add_roots(&mut self, ctx: &Context, folders: Vec<PathBuf>) {
        let mut added = false;
        for folder in folders {
            added |= self.roots.add(folder);
        }
        if added {
            self.use_roots();
        } else {
            self.toasts.show(ctx, "That folder is already among your packs", Tone::Info);
        }
    }

    /// Takes a pack out of the library. Its files stay where they are.
    fn remove_folder(&mut self, ctx: &Context, folder: &Path) {
        self.roots.remove(folder);
        let within = |path: &str| Path::new(path).starts_with(folder);
        self.prefs.excluded.retain(|path, _| !within(path));
        self.use_roots();
        self.toasts.show(ctx, format!("Removed “{}”. Your files are still there", name_of(folder)), Tone::Info);
    }

    /// Compares the folders with the library again, for drives that don't tell about changes.
    fn look_for_changes(&mut self) {
        if let Some(service) = &self.service {
            service.rescan();
            self.asked = true;
        }
    }

    fn use_roots(&mut self) {
        self.looking = true;
        self.refolder(&[]);
        if let Some(service) = &self.service {
            service.set_roots(self.roots.clone());
        }
    }

    /// Whether each folder of the library is excluded.
    fn excluded(&self) -> Vec<bool> {
        let rule = |path: &Path| self.prefs.excluded.get(path.to_string_lossy().as_ref()).copied();
        let mut excluded: Vec<bool> = Vec::with_capacity(self.library.folders.len());
        for folder in &self.library.folders {
            // A folder comes after the one it's in.
            let above = || match folder.parent {
                Some(parent) => excluded[parent as usize],
                None => folder.path.ancestors().skip(1).find_map(rule).unwrap_or(false),
            };
            let on = rule(&folder.path).unwrap_or_else(above);
            excluded.push(on);
        }
        excluded
    }

    /// Leaves a folder with everything in it out of the results, or takes it in again.
    fn exclude(&mut self, folder: &Path, on: bool) {
        self.prefs.excluded.retain(|path, _| !Path::new(path).starts_with(folder));
        let above = folder.ancestors().skip(1).find_map(|path| self.prefs.excluded.get(path.to_string_lossy().as_ref()).copied());
        if above.unwrap_or(false) != on {
            self.prefs.excluded.insert(folder.to_string_lossy().into_owned(), on);
        }
    }

    fn open_packs(&mut self) {
        self.prefs.show_packs = true;
        self.prefs.sidebar.open = true;
    }

    fn choose_roots(&mut self, ctx: &Context) {
        let start = dirs_next::home_dir();
        self.pick_folder(ctx, "Choose folders with samples", start, |dialog| dialog.pick_folders().map(Picked::Roots));
    }

    /// Copies of the chosen samples, for a project or someone else.
    fn choose_export(&mut self, ctx: &Context) {
        let files = self.files(&self.chosen());
        if files.is_empty() {
            return;
        }
        self.pick_folder(ctx, "Choose where to save the copies", None, move |dialog| {
            dialog.pick_folder().map(|folder| Picked::Export { folder, files })
        });
    }

    /// The dialog runs on a thread of its own, so the window keeps drawing while it's open.
    fn pick_folder(
        &mut self,
        ctx: &Context,
        title: &'static str,
        start: Option<PathBuf>,
        pick: impl FnOnce(rfd::FileDialog) -> Option<Picked> + Send + 'static,
    ) {
        if self.picking.is_some() {
            return;
        }
        let (sender, receiver) = bounded(1);
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new().name("folder picker".into()).spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title(title);
            if let Some(start) = start {
                dialog = dialog.set_directory(start);
            }
            let _ = sender.send(pick(dialog));
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.picking = Some(receiver);
        }
    }

    fn poll_picker(&mut self, ctx: &Context) {
        let Some(picked) = self.picking.as_ref().and_then(|receiver| match receiver.try_recv() {
            Ok(picked) => Some(picked),
            Err(crossbeam_channel::TryRecvError::Disconnected) => Some(None),
            Err(_) => None,
        }) else {
            return;
        };
        self.picking = None;
        match picked {
            Some(Picked::Roots(folders)) => self.add_roots(ctx, folders),
            Some(Picked::Export { folder, files }) => match export(&folder, &files) {
                Ok(count) => self.toasts.show(ctx, format!("Saved {} to “{}”", samples(count), name_of(&folder)), Tone::Success),
                Err(error) => self.toasts.show(ctx, format!("Couldn't save the copies: {error}"), Tone::Warning),
            },
            None => {}
        }
    }

    /// Folders dropped onto the sidebar join the library. It shows the packs while some are dragged
    /// over the window.
    fn accept_drops(&mut self, ctx: &Context, sidebar: Rect) {
        let over = ctx.input(|i| i.raw.hovered_files.len());
        if over != self.files_over.0 {
            // Samples on their way out of the window aren't folders.
            let folders = ctx.input(|i| i.raw.hovered_files.iter().any(|file| file.path.as_ref().is_some_and(|path| path.is_dir())));
            self.files_over = (over, folders);
        }
        if over > 0 {
            // The system doesn't say when they move.
            ctx.request_repaint();
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(dropped_path).collect());
        if dropped.is_empty() {
            return;
        }
        let here = self.is_over(sidebar);
        let folders: Vec<PathBuf> = dropped.into_iter().filter(|path| path.is_dir()).collect();
        match (here, folders.is_empty()) {
            (true, false) => {
                self.open_packs();
                self.add_roots(ctx, folders);
            }
            (true, true) => self.toasts.show(ctx, "Packs are folders. Drop the folder the samples are in", Tone::Info),
            (false, false) => self.toasts.show(ctx, "To add a pack, drop it on the panel on the left", Tone::Info),
            (false, true) => {}
        }
    }

    /// Whether the files from another app are over this. Where that can't be told, they are.
    fn is_over(&self, rect: Rect) -> bool {
        self.files_at.is_none_or(|at| rect.contains(at))
    }

    // ---- Top bar and keys ----

    fn top_bar(&mut self, ui: &mut Ui, bar: Rect, inset: f32, pal: &Palette) {
        let painter = ui.painter().clone();
        painter.rect_filled(bar, 0.0, pal.bar);
        // What the controls leave free moves the window, if there's no title bar to do it.
        if inset > 0.0 {
            let grip = ui.interact(bar, Id::unique("window-grip"), Sense::click_and_drag());
            if grip.double_clicked() {
                let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if grip.drag_started_by(egui::PointerButton::Primary) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }
        let cy = bar.center().y;
        let field = |x: f32, width: f32| Rect::from_min_size(pos2(x, cy - FIELD_HEIGHT / 2.0), vec2(width, FIELD_HEIGHT));
        let mut x = bar.left() + 10.0 + inset;
        self.pane_button(ui, Rect::from_min_size(pos2(x, cy - 13.0), Vec2::splat(26.0)), panes::LEFT, pal);
        x += 26.0 + 10.0;
        // A narrow window needs the room for the controls.
        if bar.width() >= 1060.0 {
            let title = painter.layout_no_wrap("Sample Space".to_owned(), font(16.0), pal.text);
            let width = title.size().x;
            painter.galley(pos2(x, cy - title.size().y / 2.0), title, pal.text);
            x += width + 20.0;
        }

        // Takes what the rest leaves, within reason.
        let width = (bar.right() - x - 660.0).clamp(150.0, 270.0);
        self.search_field(ui, field(x, width), pal);
        x += width + 22.0;

        for (menu, label, value, tip) in [
            (Menu::X, "X", self.prefs.x.label(), "What decides how far to the right a sample is"),
            (Menu::Y, "Y", self.prefs.y.label(), "What decides how high up a sample is"),
            (Menu::Color, "Colour", self.prefs.color.label(), "What the colours stand for"),
        ] {
            let label = painter.layout_no_wrap(label.to_owned(), font(13.0), pal.text);
            let width = label.size().x;
            painter.galley(pos2(x, cy - label.size().y / 2.0), label, pal.text);
            x += width + 8.0;
            let rect = field(x, 112.0);
            self.anchors.insert(menu, rect);
            let id = Id::unique("menu-field").with(menu as u8);
            if widgets::menu_field(ui, rect, id, value, self.menu == Some(menu), pal).on_hover_text(tip).clicked() {
                self.toggle_menu(menu, rect);
            }
            x += 112.0 + 14.0;
        }

        let gear = Rect::from_center_size(pos2(bar.right() - 14.0 - 9.0, cy), Vec2::splat(18.0));
        if widgets::gear_button(ui, gear, Id::unique("settings"), self.menu == Some(Menu::Settings), pal).clicked() {
            self.toggle_menu(Menu::Settings, gear);
        }

        let toggle = Rect::from_center_size(pos2(gear.left() - 24.0, cy), Vec2::splat(26.0));
        self.pane_button(ui, toggle, panes::RIGHT, pal);

        // Progress, in the gap that's left.
        let gap = Rect::from_min_max(pos2(x + 4.0, bar.top()), pos2(toggle.left() - 10.0, bar.bottom()));
        if let Some((done, total)) = self.scan {
            let share = done as f32 / total.max(1) as f32;
            let shown = ui.ctx().animate_value_with_time(Id::unique("scan"), share, 0.2);
            let line = Rect::from_min_size(pos2(bar.left(), bar.bottom() - 2.0), vec2(bar.width() * shown, 2.0));
            painter.rect_filled(line, 0.0, pal.accent);
            let text = format!("Listening: {} of {}", thousands(done), thousands(total));
            let mut galley = painter.layout_no_wrap(text, font(12.0), pal.text_dim);
            if gap.width() <= galley.size().x + 44.0 {
                galley = painter.layout_no_wrap(format!("{:.0}%", share * 100.0), font(12.0), pal.text_dim);
            }
            let stop = Rect::from_min_size(pos2(gap.right() - 30.0, cy - 10.0), vec2(30.0, 20.0));
            if gap.width() > galley.size().x + 44.0 {
                painter.galley(pos2(stop.left() - 12.0 - galley.size().x, cy - galley.size().y / 2.0), galley, pal.text_dim);
            }
            if gap.width() > 40.0
                && widgets::link(ui, stop, Id::unique("stop-scan"), "Stop", Align2::RIGHT_CENTER, pal).clicked()
                && let Some(service) = &self.service
            {
                service.cancel_scan();
            }
        } else if self.laying_out && gap.width() > 120.0 {
            painter.text(gap.right_center(), Align2::RIGHT_CENTER, "Arranging the map", font(12.0), pal.text_dim);
        } else {
            ui.ctx().animate_value_with_time(Id::unique("scan"), 0.0, 0.0);
        }
    }

    fn handle_keys(&mut self, ctx: &Context) {
        let command_f = ctx.input(|i| i.modifiers.command && i.key_pressed(Key::F));
        if command_f {
            self.focus_search = true;
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let mut copy = false;
        let mut pressed = Vec::new();
        ctx.input(|i| {
            for event in &i.events {
                match event {
                    Event::Copy => copy = true,
                    Event::Key { key, pressed: true, modifiers, repeat, .. } => pressed.push((*key, *modifiers, *repeat)),
                    _ => {}
                }
            }
        });
        if copy {
            let selected = self.chosen();
            // The list's selection if there is one, otherwise the current sample.
            if selected.iter().any(|i| self.selected.contains(i)) {
                self.copy(&selected);
            } else if let Some(current) = self.current {
                self.copy(&[current]);
            }
        }
        for (key, modifiers, repeat) in pressed {
            // On a Mac, Ctrl+Z works as well as Cmd+Z.
            if modifiers.command || (modifiers.ctrl && key == Key::Z) {
                match key {
                    Key::A => self.selected = self.listed().into_iter().collect(),
                    Key::Z => self.undo(ctx),
                    _ => {}
                }
                continue;
            }
            let arrow = match key {
                Key::ArrowUp => Some(vec2(0.0, -1.0)),
                Key::ArrowDown => Some(vec2(0.0, 1.0)),
                Key::ArrowLeft => Some(vec2(-1.0, 0.0)),
                Key::ArrowRight => Some(vec2(1.0, 0.0)),
                _ => None,
            };
            if matches!(self.menu, Some(Menu::X | Menu::Y | Menu::Color | Menu::Kind)) {
                if let Some(arrow) = arrow {
                    self.move_in_menu(arrow.x as isize, arrow.y as isize);
                    continue;
                }
                if key == Key::Enter {
                    self.menu_enter = true;
                    ctx.request_repaint();
                    continue;
                }
            }
            if let Some(arrow) = arrow {
                match arrow {
                    _ if modifiers.alt => self.step_map(ctx, arrow),
                    Vec2 { x, y: 0.0 } => self.step_similar(ctx, x as isize),
                    _ => self.step_list(ctx, arrow.y as isize, modifiers.shift),
                }
                continue;
            }
            match key {
                Key::Home => self.step_list(ctx, -(self.library.len() as isize), modifiers.shift),
                Key::End => self.step_list(ctx, self.library.len() as isize, modifiers.shift),
                Key::Enter if !repeat => self.add_to_walk(),
                Key::Space if !repeat => match (self.player.position(), self.current) {
                    (Some(_), _) => self.player.stop(),
                    (None, Some(current)) => self.play(ctx, current),
                    _ => {}
                },
                Key::N => self.nudge(ctx),
                Key::R => self.surprise(ctx),
                Key::F if !repeat => {
                    if let Some(current) = self.current {
                        self.toggle_favourite(current);
                    }
                }
                Key::OpenBracket if !repeat => self.toggle_pane(panes::LEFT),
                Key::CloseBracket if !repeat => self.toggle_pane(panes::RIGHT),
                Key::L if !self.prefs.list.open => self.prefs.list.open = true,
                Key::L if !repeat => self.show_tab(if self.tab == Tab::Walk { Tab::Favourites } else { Tab::Walk }),
                Key::X | Key::Y | Key::C | Key::T if !repeat => {
                    let menu = match key {
                        Key::X => Menu::X,
                        Key::Y => Menu::Y,
                        Key::C => Menu::Color,
                        _ => Menu::Kind,
                    };
                    if (menu != Menu::Kind || self.current.is_some())
                        && let Some(anchor) = self.anchors.get(&menu).copied()
                    {
                        self.toggle_menu(menu, anchor);
                    }
                }
                // Held down it goes on through the walk. Favourites can't be undone, so they take a press each.
                Key::Backspace | Key::Delete if !repeat || self.tab == Tab::Walk => {
                    let samples = if self.selected.is_empty() { self.current.into_iter().collect() } else { self.selected.clone() };
                    self.take_off(ctx, &samples);
                }
                Key::Num0 => {
                    let filtered = self.filter.is_active();
                    self.map.fit_or_frame(&self.outcome.visible, filtered);
                }
                Key::Plus | Key::Equals => self.map.zoom_by(1.4),
                Key::Minus => self.map.zoom_by(1.0 / 1.4),
                Key::Questionmark => self.toggle_menu(Menu::Keys, Rect::NOTHING),
                Key::Slash if modifiers.shift => self.toggle_menu(Menu::Keys, Rect::NOTHING),
                Key::Slash => self.focus_search = true,
                Key::Escape => {
                    if self.menu.take().is_none() && !std::mem::take(&mut self.selected).is_empty() {
                        self.select_from = None;
                    } else {
                        self.player.stop();
                    }
                }
                _ => {}
            }
        }
    }

    fn save_prefs(&mut self, ctx: &Context) {
        // Not on every step of a drag on a slider.
        if self.prefs == self.saved_prefs || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        self.saved_prefs = self.prefs.clone();
        if let Some(file) = &self.prefs_file
            && let Err(error) = self.prefs.save(file)
        {
            self.toasts.show(ctx, format!("Couldn't save the settings: {error}"), Tone::Warning);
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

/// What to say about a scan, if anything came of it.
fn tell(outcome: &service::Outcome) -> Option<(String, Tone)> {
    if outcome.cancelled {
        return Some(("Stopped. “Look for changes” under your packs goes on with it".to_owned(), Tone::Info));
    }
    let mut parts = Vec::new();
    for (verb, count) in [("added", outcome.added), ("moved", outcome.moved), ("removed", outcome.removed)] {
        if count > 0 {
            parts.push(format!("{verb} {}", samples(count)));
        }
    }
    if outcome.added > 0 && outcome.unreadable > 0 {
        parts.push(format!("skipped {} silent or damaged", samples(outcome.unreadable)));
    }
    let text = parts.join(", ");
    let tone = if outcome.added > 0 { Tone::Success } else { Tone::Info };
    // The verb at the start gets its capital.
    (!text.is_empty()).then(|| (text[..1].to_uppercase() + &text[1..], tone))
}

/// Puts what a scan found into the library. Returns whether there was anything.
fn place(library: &mut Library, arrived: &mut Vec<Prepared>, roots: &[PathBuf]) -> bool {
    let any = !arrived.is_empty();
    if any {
        library.add(std::mem::take(arrived), roots);
    }
    any
}

struct Random(u64);

impl Random {
    /// 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn build_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let lato = FontData::from_static(include_bytes!("../../assets/fonts/Lato-Regular.ttf"));
    fonts.font_data.insert("lato".to_owned(), Arc::new(lato));
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "lato".to_owned());
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|style| style.interaction.tooltip_delay = 0.6);
}

fn dropped_path(file: &egui::DroppedFileHandle) -> Option<PathBuf> {
    Some(file.path().to_path_buf()).filter(|path| path.is_absolute())
}

/// Places samples tend to be, as far as they exist.
fn suggestions() -> Vec<PathBuf> {
    let Some(home) = dirs_next::home_dir() else {
        return Vec::new();
    };
    ["Samplepacks", "Samples", "Splice/sounds", "Documents/Splice", "Music/Samples", "Music/Ableton/User Library", "Documents/Ableton/User Library", "Music/Ableton/Factory Packs"]
        .iter()
        .map(|place| home.join(place))
        .filter(|path| path.is_dir())
        .take(4)
        .collect()
}

/// Copies the files into the folder, numbered to keep their order.
fn export(folder: &Path, files: &[PathBuf]) -> std::io::Result<usize> {
    let digits = files.len().to_string().len().max(2);
    for (i, file) in files.iter().enumerate() {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let mut target = folder.join(format!("{:0digits$} {name}", i + 1));
        // Never over something that's already there.
        let mut copy = 2;
        while target.exists() {
            target = folder.join(format!("{:0digits$} ({copy}) {name}", i + 1));
            copy += 1;
        }
        std::fs::copy(file, target)?;
    }
    Ok(files.len())
}

/// The home folder as `~`.
pub(crate) fn tilde(path: &Path) -> String {
    match dirs_next::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => path.display().to_string(),
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

pub(crate) fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "1 sample", "2,000 samples".
pub fn samples(n: usize) -> String {
    if n == 1 { "1 sample".to_owned() } else { format!("{} samples", thousands(n)) }
}

/// Draws a waveform thumbnail: `wave` holds level and brightness by turns.
pub(crate) fn paint_wave(painter: &egui::Painter, rect: Rect, wave: &[u8], color: impl Fn(f32, f32) -> egui::Color32) {
    let columns = (wave.len() / 2).max(1);
    let bars = ((rect.width() / 2.0) as usize).clamp(1, columns);
    let step = rect.width() / bars as f32;
    for bar in 0..bars {
        let part = bar * columns / bars..((bar + 1) * columns / bars).max(bar * columns / bars + 1);
        let level = part.clone().filter_map(|c| wave.get(c * 2)).max().copied().unwrap_or(0) as f32 / 255.0;
        let bright = part.filter_map(|c| wave.get(c * 2 + 1)).max().copied().unwrap_or(0) as f32 / 255.0;
        // The square root lifts the quiet parts, which would hardly show at this size.
        let half = (level.sqrt() * rect.height() / 2.0).max(0.5);
        let x = rect.left() + bar as f32 * step;
        let shape = Rect::from_min_max(pos2(x, rect.center().y - half), pos2(x + (step - 0.6).max(0.8), rect.center().y + half));
        painter.rect_filled(shape, 0.0, color((bar as f32 + 0.5) / bars as f32, bright));
    }
}

fn describe(sample: &Sample) -> String {
    format!("{}\n{}", sample.name, tilde(sample.path.parent().unwrap_or(&sample.path)))
}

fn shortcut(text: &str, key: &str) -> String {
    format!("{text} ({key})")
}

fn command(key: &str) -> String {
    chord(KEYS.command, key)
}

fn center_of(rect: Rect, size: f32) -> Rect {
    Rect::from_center_size(rect.center(), Vec2::splat(size))
}

fn popup_origin(anchor: Rect) -> Pos2 {
    pos2(anchor.center().x, anchor.bottom())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_counts_read_well() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(29_954), "29,954");
        assert_eq!(thousands(1_000_000), "1,000,000");
        assert_eq!(samples(1), "1 sample");
    }

    #[test]
    fn exports_keep_their_order_and_never_overwrite() {
        let folder = std::env::temp_dir().join(format!("sample-space-export-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("out")).unwrap();
        let files: Vec<PathBuf> = ["b.wav", "a.wav"].iter().map(|n| folder.join(n)).collect();
        files.iter().for_each(|f| std::fs::write(f, f.display().to_string()).unwrap());
        for _ in 0..2 {
            assert_eq!(export(&folder.join("out"), &files).unwrap(), 2);
        }
        let mut names: Vec<String> =
            std::fs::read_dir(folder.join("out")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["01 (2) b.wav", "01 b.wav", "02 (2) a.wav", "02 a.wav"]);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
