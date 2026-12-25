//! The map: every sample a dot, close to the ones it sounds like, or plotted by any two properties.

use eframe::egui::{
    Color32, ColorImage, Context, CursorIcon, Event, FontId, Id, Mesh, MouseWheelUnit, Painter, PointerButton, Pos2, Rect,
    Response, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, emath::easing, epaint::Vertex, pos2, vec2,
};
use serde::{Deserialize, Serialize};

use super::keys::{KEYS, chord};
use super::theme::{Palette, kind_color, lerp_color, note_color, pack_color, ramp_color};
use super::widgets::{self, font, popup_frame};
use super::{icons, theme};
use crate::analysis::key::note_name;
use crate::classify::taxonomy::Kind;
use crate::index::layout::{self, Opened, Point};
use crate::library::{Library, Sample};
use crate::property::{Property, Scale};

pub(crate) const PANEL_RADIUS: f32 = 8.0;
/// Room around the dots, and more of it where an axis has labels.
const MARGIN: f32 = 26.0;
const AXIS_ROOM: f32 = 50.0;
/// Width over height of the map, whatever the shape of its panel. Things that are close would
/// otherwise move apart when the window changes.
const ASPECT: f32 = 1.25;
/// How high the map is at a zoom of 1. It doesn't depend on the window: a bigger one shows more of
/// the map, not a bigger map.
const HEIGHT: f32 = 620.0;
const MOST_ZOOM: f32 = 60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Axis {
    /// The map's own arrangement by sound.
    #[default]
    Similarity,
    By(Property),
}

impl Axis {
    pub fn label(self) -> &'static str {
        match self {
            Axis::Similarity => "Similarity",
            Axis::By(property) => property.label(),
        }
    }

    pub fn all() -> impl Iterator<Item = Axis> {
        std::iter::once(Axis::Similarity).chain(Property::ALL.into_iter().map(Axis::By))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum ColorBy {
    #[default]
    Type,
    Pack,
    By(Property),
}

impl ColorBy {
    pub fn label(self) -> &'static str {
        match self {
            ColorBy::Type => "Type",
            ColorBy::Pack => "Pack",
            ColorBy::By(property) => property.label(),
        }
    }

    pub fn all() -> impl Iterator<Item = ColorBy> {
        [ColorBy::Type, ColorBy::Pack].into_iter().chain(Property::ALL.into_iter().map(ColorBy::By))
    }
}

pub(crate) enum MapEvent {
    /// A sample was clicked, or swept over with the button held.
    Pick(u32),
    /// The current sample is being dragged out of the window.
    DragOut(u32),
    /// The pointer moved onto another dot.
    Hover(u32),
}

/// What the map shows besides the dots.
pub(crate) struct Scene<'a> {
    pub library: &'a Library,
    pub visible: &'a [bool],
    /// What's on the map at all. The rest is excluded, or a copy of something that's there.
    pub present: &'a [bool],
    pub current: Option<u32>,
    /// Playback position of the current sample.
    pub playing: Option<f32>,
    /// In the order they were visited.
    pub walk: &'a [u32],
    pub similar: &'a [u32],
    pub hints: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Camera {
    center: Point,
    zoom: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Gesture {
    None,
    Sweeping,
    /// Pressed on the current sample; it's dragged out once the pointer moves.
    Holding(u32),
    Panning,
}

/// What the map is arranged by. Any change moves the dots.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Arrangement {
    pub axes: (Axis, Axis),
    /// 0 to 1: from evenly spaced to as close together as they sound.
    pub density: f32,
    /// Name the packs on the map rather than the types.
    pub by_pack: bool,
    /// A scan has all the processor's cores. Spreading the dots would have to wait for them, and
    /// there will be a proper layout when it's done.
    pub busy: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Name {
    Type(Kind),
    /// By the folder of the pack.
    Pack(u32),
}

/// An area where most dots have something in common.
struct Region {
    name: Name,
    at: Point,
    dots: usize,
    /// Its name's biggest area.
    main: bool,
}

pub(crate) struct MapView {
    from: Vec<Point>,
    to: Vec<Point>,
    moved_at: f64,
    /// How long the dots take to get there.
    move_seconds: f64,
    /// Between neighbouring dots, as a share of the map's height.
    spacing: f32,
    /// Where everything is when nothing is filtered out, which is where the filtered out dots stay.
    home: Vec<Point>,
    home_spacing: f32,
    home_key: Option<(u64, Arrangement, Vec<bool>)>,
    /// How much of the map the panel has room for at a zoom of 1, in each direction.
    view: Point,
    /// What the labels of the axes take off the panel, at the bottom and at the left.
    axis_room: [f32; 2],
    /// How visible each dot is, on its way to 0 or 1.
    shown: Vec<f32>,
    /// The same for being on the map at all.
    there: Vec<f32>,
    colors: Vec<Color32>,
    scales: [Option<Scale>; 2],
    /// The part of each axis set aside for samples without a value, like the pitch of a hat.
    parked: [f32; 2],
    regions: Vec<Region>,
    /// The colours stand for packs.
    pack_colors: bool,
    camera: Camera,
    target: Camera,
    texture: Option<TextureHandle>,
    gesture: Gesture,
    hovered: Option<u32>,
    hint: String,
    /// When the current sample changed, for the ring's little pop.
    current: Option<u32>,
    current_at: f64,
    ignore_press: bool,
    /// The button went down on the sample that was current already.
    pressed_current: bool,
}

impl Default for MapView {
    fn default() -> Self {
        Self {
            from: Vec::new(),
            to: Vec::new(),
            moved_at: f64::NEG_INFINITY,
            move_seconds: 0.9,
            spacing: 0.01,
            home: Vec::new(),
            home_spacing: 0.01,
            home_key: None,
            view: [1.0, 1.0],
            axis_room: [MARGIN; 2],
            shown: Vec::new(),
            there: Vec::new(),
            colors: Vec::new(),
            scales: [None, None],
            parked: [0.0; 2],
            regions: Vec::new(),
            pack_colors: false,
            camera: Camera { center: [0.5, 0.5], zoom: 1.0 },
            target: Camera { center: [0.5, 0.5], zoom: 1.0 },
            texture: None,
            gesture: Gesture::None,
            hovered: None,
            hint: String::new(),
            current: None,
            current_at: f64::NEG_INFINITY,
            ignore_press: false,
            pressed_current: false,
        }
    }
}

impl MapView {
    /// The press that closes a menu shouldn't also pick a sample.
    pub fn ignore_current_press(&mut self) {
        self.ignore_press = true;
    }

    pub fn cancel_gesture(&mut self) {
        self.gesture = Gesture::None;
    }

    /// The whole map, as large as the panel allows.
    fn home(&self) -> Camera {
        Camera { center: [0.5, 0.5], zoom: self.view[0].min(self.view[1]) }
    }

    pub fn is_home(&self) -> bool {
        self.target == self.home()
    }

    /// Zooming out ends at the whole map. In a window that has grown it can be smaller than that.
    fn limit_zoom(&self, zoom: f32) -> f32 {
        zoom.clamp(self.home().zoom.min(self.target.zoom), MOST_ZOOM)
    }

    /// Works out where every dot goes, giving the `visible` ones as much room as there is. The others
    /// stay where they are on the whole map. Dots that were there before glide over.
    pub fn arrange(&mut self, library: &Library, visible: &[bool], present: &[bool], how: Arrangement, now: f64, seconds: f64) {
        let current = self.positions(now);
        let count = library.len();
        let known = self.home_key.as_ref().is_some_and(|(revision, before, there)| {
            *revision == library.revision && Arrangement { by_pack: how.by_pack, ..*before } == how && there == present
        });
        if !known {
            self.home = self.plot(library, how.axes);
            let everyone: Vec<usize> = (0..count).filter(|i| present[*i]).collect();
            self.home_spacing = self.make_room(&everyone, true, how);
            self.home_key = Some((library.revision, how, present.to_vec()));
        }
        let chosen: Vec<usize> = (0..count).filter(|i| visible[*i]).collect();
        let whole = visible == present;
        let mut to = self.home.clone();
        self.spacing = self.home_spacing;
        if !whole {
            self.spacing = self.make_room(&chosen, false, how);
            std::mem::swap(&mut to, &mut self.home);
        }

        let known = current.len().min(count);
        self.from = to.clone();
        self.from[..known].copy_from_slice(&current[..known]);
        self.shown.resize(count, 0.0);
        self.there.resize(count, 0.0);
        let moved = self.from.iter().zip(&to).any(|(a, b)| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() > 1e-4);
        self.to = to;
        self.moved_at = if moved { now } else { f64::NEG_INFINITY };
        self.move_seconds = seconds;
        self.hovered = None;
        // With just one type left, it's more use to know which packs the dots are from.
        let mut kinds = [0usize; Kind::COUNT];
        chosen.iter().for_each(|i| kinds[library.samples[*i].kind().index()] += 1);
        let one_type = kinds.iter().any(|n| n * 20 >= chosen.len() * 19);
        self.pack_colors = how.by_pack;
        self.regions = regions(library, &self.to, &chosen, how.by_pack || one_type);
    }

    /// Every sample by its place on the axes, 0 to 1.
    fn plot(&mut self, library: &Library, axes: (Axis, Axis)) -> Vec<Point> {
        let count = library.len();
        let (low, high) = layout::extent(&library.places, 0.0);
        let mut to: Vec<Point> = library
            .places
            .iter()
            .map(|p| [0, 1].map(|d| (p[d] - low[d]) / (high[d] - low[d]).max(1e-6)))
            .collect();
        for (d, axis) in [axes.0, axes.1].into_iter().enumerate() {
            self.scales[d] = None;
            self.parked[d] = 0.0;
            let Axis::By(property) = axis else {
                continue;
            };
            let values: Vec<Option<f32>> = library.samples.iter().map(|s| property.value(s)).collect();
            let scale = Scale::new(property, values.iter().flatten().copied());
            let missing = values.iter().filter(|v| v.is_none()).count() as f32 / count.max(1) as f32;
            let parked = if missing > 0.0 { 0.05 + 0.13 * missing } else { 0.0 };
            for (i, (point, value)) in to.iter_mut().zip(&values).enumerate() {
                // Values that come in steps would pile up in lines, so they get some width.
                let jitter = ((i as f32 * 0.618_034).fract() - 0.5) * if property == Property::Key { 0.06 } else { 0.008 };
                let position = match value {
                    Some(value) => axis_position((scale.position(*value) + jitter).clamp(0.0, 1.0), parked),
                    None => parked * 0.7 * (i as f32 * 0.618_034).fract(),
                };
                // Up is more.
                point[d] = if d == 0 { position } else { 1.0 - position };
            }
            self.scales[d] = Some(scale);
            self.parked[d] = parked;
        }
        to
    }

    /// Spreads the `chosen` dots of `home` over the room there is. Returns how far apart they are.
    fn make_room(&mut self, chosen: &[usize], everyone: bool, how: Arrangement) -> f32 {
        let (axes, to) = (how.axes, &mut self.home);
        let loose = 1.0 - how.density;
        let free = [axes.0 == Axis::Similarity, axes.1 == Axis::Similarity];
        // A handful of dots doesn't need the whole map.
        let room = if everyone { 1.0 } else { (0.3 + (chosen.len() as f32).sqrt() / 40.0).min(1.0) };
        // Nor do a few strays keep the rest from using it.
        let trim = if everyone { 0.0 } else { 0.015 };
        for d in (0..2).filter(|d| free[*d]) {
            let values: Vec<f32> = chosen.iter().map(|i| to[*i][d]).collect();
            let opened = Opened::new(&values, room, 0.8 * loose, trim);
            chosen.iter().for_each(|i| to[*i][d] = opened.place(to[*i][d]));
        }
        let mut dots: Vec<Point> = chosen.iter().map(|i| [to[*i][0] * ASPECT, to[*i][1]]).collect();
        if free != [false, false] {
            // Along a property dots hardly move, or they'd be in the wrong place on it.
            let rounds = if how.busy { 0 } else { 12 };
            layout::spread(&mut dots, 0.35 + 0.6 * loose, rounds, free.map(|free| if free { 1.0 } else { 0.12 }));
            for (i, p) in chosen.iter().zip(&dots) {
                to[*i] = [p[0] / ASPECT, p[1]];
            }
            // Whatever got pushed over the edge comes back in, and everything makes room for it.
            for d in 0..2 {
                let (low, high) = chosen.iter().fold((0f32, 1f32), |(low, high), i| (low.min(to[*i][d]), high.max(to[*i][d])));
                chosen.iter().for_each(|i| to[*i][d] = (to[*i][d] - low) / (high - low));
            }
        }
        layout::spacing(&dots)
    }

    /// Samples were removed; `moved` says where the others went.
    pub fn compact(&mut self, moved: &[Option<u32>]) {
        let keep = |values: &mut Vec<Point>| {
            let mut order = moved.iter();
            values.retain(|_| order.next().is_some_and(Option::is_some));
        };
        keep(&mut self.from);
        keep(&mut self.to);
        for values in [&mut self.shown, &mut self.there] {
            let mut order = moved.iter();
            values.retain(|_| order.next().is_some_and(Option::is_some));
        }
        self.hovered = None;
        self.current = None;
    }

    pub fn recolor(&mut self, library: &Library, by: ColorBy, light: f32) {
        let ramp = match by {
            ColorBy::By(property) if property != Property::Key => {
                Some(Scale::new(property, library.samples.iter().filter_map(|s| property.value(s))))
            }
            _ => None,
        };
        let packs = if by == ColorBy::Pack { library.packs() } else { Vec::new() };
        let none = if light > 0.5 { Color32::from_gray(160) } else { Color32::from_gray(80) };
        self.colors.clear();
        self.colors.extend(library.samples.iter().map(|sample| match by {
            ColorBy::Type => kind_color(sample.kind(), light),
            ColorBy::Pack => pack_color(packs[sample.folder as usize] as usize, light),
            ColorBy::By(Property::Key) => sample.key.map_or(none, |key| note_color(key.root, light)),
            ColorBy::By(property) => match (property.value(sample), &ramp) {
                (Some(value), Some(ramp)) => ramp_color(ramp.position(value), light),
                _ => none,
            },
        }));
    }

    fn progress(&self, now: f64) -> f32 {
        easing::cubic_in_out((((now - self.moved_at) / self.move_seconds) as f32).clamp(0.0, 1.0))
    }

    fn positions(&self, now: f64) -> Vec<Point> {
        let t = self.progress(now);
        self.from.iter().zip(&self.to).map(|(a, b)| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]).collect()
    }

    pub fn fit(&mut self) {
        self.target = self.home();
    }

    pub fn zoom_by(&mut self, factor: f32) {
        self.target.zoom = self.limit_zoom(self.target.zoom * factor);
        self.keep_in_view();
    }

    /// Frames the visible dots.
    pub fn frame(&mut self, visible: &[bool]) {
        let points: Vec<Point> = self.to.iter().zip(visible).filter(|(_, v)| **v).map(|(p, _)| *p).collect();
        if points.is_empty() {
            return;
        }
        let (low, high) = layout::extent(&points, if points.len() > 50 { 0.01 } else { 0.0 });
        let size = ((high[0] - low[0]) / self.view[0]).max((high[1] - low[1]) / self.view[1]).max(0.02);
        let zoom = (0.92 / size).clamp(self.home().zoom, 40.0);
        self.target = Camera { center: [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0], zoom };
        self.keep_in_view();
    }

    /// Moves the view just enough to show a sample.
    pub fn reveal(&mut self, sample: u32) {
        let Some(point) = self.to.get(sample as usize) else {
            return;
        };
        for (d, center) in self.target.center.iter_mut().enumerate() {
            let reach = 0.42 * self.view[d] / self.target.zoom;
            *center = center.clamp(point[d] - reach, point[d] + reach);
        }
        self.keep_in_view();
    }

    fn keep_in_view(&mut self) {
        for (center, view) in self.target.center.iter_mut().zip(self.view) {
            // A direction that's in view as a whole stays centred.
            let slack = (0.5 - 0.5 * view / self.target.zoom).max(0.0);
            let slack = slack + slack.min(0.02);
            *center = center.clamp(0.5 - slack, 0.5 + slack);
        }
    }

    /// The part of the panel for dots, and the whole map at a zoom of 1 around the middle of that.
    fn fit_into(&self, panel: Rect) -> (Rect, Rect) {
        let [bottom, left] = self.axis_room;
        let inner = Rect::from_min_max(panel.min + vec2(left, MARGIN), panel.max - vec2(MARGIN, bottom));
        (inner, Rect::from_center_size(inner.center(), vec2(HEIGHT * ASPECT, HEIGHT)))
    }

    /// Puts a dot at a spot of the window.
    #[cfg(test)]
    pub fn look_at_for_test(&mut self, dot: u32, spot: Pos2, panel: Rect) {
        let (_, whole) = self.fit_into(panel);
        let (at, off) = (self.to[dot as usize], (spot - whole.center()) / whole.size());
        self.target.zoom = 6.0;
        self.target.center = [at[0] - off.x / 6.0, at[1] - off.y / 6.0];
        self.camera = self.target;
    }

    pub fn show(&mut self, ui: &mut Ui, panel: Rect, scene: &Scene, light: f32, pal: &Palette) -> Option<MapEvent> {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        let response = ui.interact(panel, Id::unique("map"), Sense::click_and_drag());
        let painter = ui.painter_at(panel);
        painter.rect_filled(panel, PANEL_RADIUS, pal.panel);

        let axis_room = self.scales.each_ref().map(|scale| if scale.is_some() { AXIS_ROOM } else { MARGIN });
        // Labels at the edge take a little room. That shouldn't cut off a map that was all in view.
        let refit = self.axis_room != axis_room && self.is_home();
        self.axis_room = axis_room;
        let (inner, whole) = self.fit_into(panel);
        let view = [inner.width() / whole.width(), inner.height() / whole.height()];
        if self.view != view {
            self.view = view;
            let resting = self.camera == self.target;
            if refit {
                self.fit();
            } else {
                self.keep_in_view();
                if resting {
                    self.camera = self.target;
                }
            }
        }
        if scene.library.is_empty() {
            self.fit();
            self.camera = self.target;
        }
        self.navigate(&ctx, &response, whole);
        // The camera eases towards where it should be.
        let ease = 1.0 - (-dt * 16.0).exp();
        let gap = (self.target.zoom / self.camera.zoom).ln().abs()
            + ((self.target.center[0] - self.camera.center[0]).abs() + (self.target.center[1] - self.camera.center[1]).abs()) * self.camera.zoom;
        if gap > 1e-3 {
            self.camera.zoom *= (self.target.zoom / self.camera.zoom).powf(ease);
            for d in 0..2 {
                self.camera.center[d] += (self.target.center[d] - self.camera.center[d]) * ease;
            }
            ctx.request_repaint();
        } else {
            self.camera = self.target;
        }
        let camera = self.camera;
        let to_screen = |p: Point| {
            pos2(
                whole.center().x + (p[0] - camera.center[0]) * whole.width() * camera.zoom,
                whole.center().y + (p[1] - camera.center[1]) * whole.height() * camera.zoom,
            )
        };

        let progress = self.progress(now);
        if progress < 1.0 {
            ctx.request_repaint();
        }
        let spots: Vec<Pos2> = (self.from.iter().zip(&self.to))
            .map(|(a, b)| to_screen([a[0] + (b[0] - a[0]) * progress, a[1] + (b[1] - a[1]) * progress]))
            .collect();
        let spot = |i: u32| spots[i as usize];

        // Dots fade in and out with the filter.
        let step = 1.0 - (-dt * 14.0).exp();
        let mut fading = false;
        for (values, wanted) in [(&mut self.shown, scene.visible), (&mut self.there, scene.present)] {
            for (value, wanted) in values.iter_mut().zip(wanted) {
                let goal = if *wanted { 1.0 } else { 0.0 };
                if (*value - goal).abs() > 0.004 {
                    *value += (goal - *value) * step;
                    fading = true;
                } else {
                    *value = goal;
                }
            }
        }
        if fading {
            ctx.request_repaint();
        }

        // Dark dots on light look smaller than light ones on dark.
        let radius = dot_radius(self.spacing * whole.height(), camera.zoom) * (1.0 + 0.12 * light);
        let ghost_radius = 0.8 * dot_radius(self.home_spacing * whole.height(), camera.zoom);
        let hovered = self.hit_test(&response, scene, radius, &spot);
        let event = self.handle_pointer(&ctx, &response, scene, hovered);

        self.paint_axes(&painter, panel, inner, &to_screen, pal);
        let clip = panel.shrink(1.0);
        let texture = self.texture.get_or_insert_with(|| dot_texture(&ctx)).id();
        let mut mesh = Mesh::with_texture(texture);
        mesh.reserve_vertices(scene.library.len() * 4);
        mesh.reserve_triangles(scene.library.len() * 2);
        let ghost = lerp_color(pal.panel, pal.text_dim, 0.22);
        let bounds = clip.expand(radius * 2.0);
        // Evenly spread dots are easy to click, but as a backdrop they'd look like a grid. So what's
        // filtered out drifts a little off its place.
        let drift = 0.9 * self.home_spacing * whole.height() * camera.zoom;
        for pass in 0..2 {
            for i in 0..scene.library.len().min(self.to.len()) {
                let shown = self.shown[i];
                // What's filtered out stays as a faint backdrop, underneath.
                let there = self.there[i];
                if (pass == 0) != (shown < 0.5) || there <= 0.0 {
                    continue;
                }
                let center = spot(i as u32) + scatter(i as u32) * drift * (1.0 - shown);
                if !bounds.contains(center) {
                    continue;
                }
                let color = lerp_color(ghost, self.colors.get(i).copied().unwrap_or(pal.text_dim), shown);
                add_dot(&mut mesh, center, ghost_radius + (radius - ghost_radius) * shown, color.gamma_multiply(there));
            }
        }
        painter.add(Shape::mesh(mesh));

        self.paint_regions(&painter, inner, scene, &to_screen, &spot, light, pal);
        self.paint_walk(&painter, scene, radius, &spot, pal);

        let highlight = |i: u32| self.colors.get(i as usize).copied().unwrap_or(pal.text);
        for &i in scene.similar.iter().filter(|i| Some(**i) != scene.current) {
            painter.circle_stroke(spot(i), radius + 2.6, Stroke::new(1.0f32, pal.text.gamma_multiply(0.55)));
        }
        if let Some(i) = hovered.filter(|i| Some(*i) != scene.current) {
            painter.circle_filled(spot(i), radius + 2.6, highlight(i));
            painter.circle_stroke(spot(i), radius + 5.4, Stroke::new(1.2f32, pal.text.gamma_multiply(0.7)));
        }
        if self.current != scene.current {
            self.current = scene.current;
            self.current_at = now;
        }
        if let Some(i) = scene.current.filter(|i| (*i as usize) < self.to.len()) {
            self.paint_current(&painter, spot(i), radius, highlight(i), scene.playing, now, pal);
            if now - self.current_at < 0.3 || scene.playing.is_some() {
                ctx.request_repaint();
            }
        }
        painter.rect_stroke(panel, PANEL_RADIUS, Stroke::new(1.0f32, pal.popup_border.gamma_multiply(0.35)), StrokeKind::Inside);

        if let Some(i) = scene.current.filter(|i| (*i as usize) < self.to.len() && hovered.is_none()) {
            name_tag(&painter, panel, spot(i), radius, &scene.library.samples[i as usize], pal);
        }
        if let Some(i) = hovered.filter(|_| self.gesture == Gesture::None) {
            tooltip(&painter, panel, spot(i), radius, &scene.library.samples[i as usize], light, pal);
        }
        self.paint_hint(&ctx, &painter, panel, scene, hovered, pal, &response);
        event
    }

    /// Scrolling and pinching: two fingers pan, the wheel and pinching zoom in on the pointer.
    fn navigate(&mut self, ctx: &Context, response: &Response, whole: Rect) {
        let mut pan = Vec2::ZERO;
        let mut zoom = 1.0f32;
        if response.contains_pointer() {
            ctx.input(|i| {
                for event in &i.events {
                    if let Event::MouseWheel { unit, delta, modifiers, .. } = event {
                        match unit {
                            // Command + scroll arrives as a zoom.
                            _ if modifiers.command => {}
                            MouseWheelUnit::Point => pan += *delta,
                            _ => zoom *= 1.18f32.powf(delta.y.clamp(-4.0, 4.0)),
                        }
                    }
                }
                zoom *= i.zoom_delta();
            });
        }
        if self.gesture == Gesture::Panning {
            pan += ctx.input(|i| i.pointer.delta());
        }
        if zoom != 1.0
            && let Some(pointer) = ctx.input(|i| i.pointer.hover_pos())
        {
            // The spot under the pointer stays there.
            let offset = (pointer - whole.center()) / whole.size();
            let before = self.target.zoom;
            let after = self.limit_zoom(before * zoom);
            self.target.center[0] += offset.x * (1.0 / before - 1.0 / after);
            self.target.center[1] += offset.y * (1.0 / before - 1.0 / after);
            self.target.zoom = after;
            self.keep_in_view();
        }
        if pan != Vec2::ZERO {
            self.target.center[0] -= pan.x / whole.width() / self.target.zoom;
            self.target.center[1] -= pan.y / whole.height() / self.target.zoom;
            self.keep_in_view();
            // Panning follows the fingers exactly.
            self.camera.center = self.target.center;
        }
    }

    /// The visible dot closest to the pointer, if it's anywhere near.
    fn hit_test(&self, response: &Response, scene: &Scene, radius: f32, spot: &dyn Fn(u32) -> Pos2) -> Option<u32> {
        // Not just whether the pointer is over the map: it may be on something that lies on top of it,
        // or be dragging the edge of a panel.
        if self.gesture == Gesture::Panning || !(response.hovered() || self.gesture == Gesture::Sweeping) {
            return None;
        }
        let pointer = response.ctx.input(|i| i.pointer.latest_pos())?;
        let reach = (radius * 5.0).clamp(18.0, 42.0);
        let mut best: Option<(f32, u32)> = None;
        for i in 0..scene.visible.len().min(self.to.len()) as u32 {
            if scene.visible[i as usize] {
                let distance = spot(i).distance_sq(pointer);
                if distance < best.map_or(reach * reach, |b| b.0) {
                    best = Some((distance, i));
                }
            }
        }
        // The current sample is easier to grab than its neighbours.
        if let Some(current) = scene.current.filter(|i| (*i as usize) < self.to.len())
            && self.gesture == Gesture::None
            && spot(current).distance(pointer) < radius + 9.0
        {
            return Some(current);
        }
        best.map(|(_, i)| i)
    }

    fn handle_pointer(&mut self, ctx: &Context, response: &Response, scene: &Scene, hovered: Option<u32>) -> Option<MapEvent> {
        let (pressed, down, alt) = ctx.input(|i| {
            (i.pointer.primary_pressed(), i.pointer.any_down(), i.modifiers.alt)
        });
        if !down {
            self.gesture = Gesture::None;
            self.ignore_press = false;
        }
        let mut event = None;
        if self.ignore_press {
            return None;
        }
        // Panel edges can be grabbed from a little way into the map, and then the press is theirs.
        // A quick tap is over before it's seen as held down.
        let pressed = pressed && (response.is_pointer_button_down_on() || response.clicked());
        let other_button = response.drag_started_by(PointerButton::Middle) || response.drag_started_by(PointerButton::Secondary);
        if other_button || (pressed && alt) {
            self.gesture = Gesture::Panning;
        } else if pressed {
            self.pressed_current = hovered.is_some() && hovered == scene.current;
            match hovered {
                Some(i) if Some(i) == scene.current => self.gesture = Gesture::Holding(i),
                Some(i) => {
                    self.gesture = Gesture::Sweeping;
                    event = Some(MapEvent::Pick(i));
                }
                None => self.gesture = Gesture::Sweeping,
            }
        } else {
            match self.gesture {
                Gesture::Sweeping if hovered.is_some() && hovered != scene.current => event = hovered.map(MapEvent::Pick),
                Gesture::Holding(i) if response.drag_started_by(PointerButton::Primary) || response.dragged_by(PointerButton::Primary) => {
                    if response.drag_delta() != Vec2::ZERO {
                        event = Some(MapEvent::DragOut(i));
                    }
                }
                _ => {}
            }
        }
        // A click on the current sample plays it again.
        if response.clicked() && self.pressed_current && hovered == scene.current && event.is_none() {
            event = hovered.map(MapEvent::Pick);
        }
        if event.is_none() && self.gesture == Gesture::None && hovered != self.hovered {
            event = hovered.map(MapEvent::Hover);
        }
        self.hovered = hovered;
        match self.gesture {
            Gesture::Panning => ctx.set_cursor_icon(CursorIcon::Grabbing),
            Gesture::Holding(_) => ctx.set_cursor_icon(CursorIcon::Grab),
            _ if hovered.is_some() && hovered == scene.current => ctx.set_cursor_icon(CursorIcon::Grab),
            _ if hovered.is_some() => ctx.set_cursor_icon(CursorIcon::PointingHand),
            _ => {}
        }
        event
    }

    fn paint_axes(&self, painter: &Painter, panel: Rect, inner: Rect, to_screen: &dyn Fn(Point) -> Pos2, pal: &Palette) {
        let line = Stroke::new(1.0f32, pal.text_dim.gamma_multiply(0.16));
        for d in 0..2 {
            let Some(scale) = &self.scales[d] else {
                continue;
            };
            let mut ticks: Vec<(f32, String)> =
                scale.ticks().into_iter().map(|(at, label)| (axis_position(at, self.parked[d]), label)).collect();
            if self.parked[d] > 0.0 {
                ticks.insert(0, (self.parked[d] * 0.35, "None".into()));
            }
            let mut last = f32::NEG_INFINITY;
            for (at, label) in ticks {
                let galley = painter.layout_no_wrap(label, font(11.0), pal.text_dim);
                if d == 0 {
                    let x = to_screen([at, 0.0]).x;
                    let text = Rect::from_center_size(pos2(x, panel.bottom() - 15.0), galley.size());
                    if x < inner.left() - 8.0 || x > inner.right() + 8.0 || text.left() < last + 12.0 {
                        continue;
                    }
                    last = text.right();
                    painter.line_segment([pos2(x, panel.top()), pos2(x, panel.bottom() - 26.0)], line);
                    painter.galley(text.min, galley, pal.text_dim);
                } else {
                    let y = to_screen([0.0, 1.0 - at]).y;
                    if y < inner.top() - 8.0 || y > inner.bottom() + 8.0 || (last - y).abs() < 17.0 {
                        continue;
                    }
                    last = y;
                    let text = pos2(panel.left() + 9.0, y - galley.size().y / 2.0);
                    painter.line_segment([pos2(text.x + galley.size().x + 6.0, y), pos2(panel.right(), y)], line);
                    painter.galley(text, galley, pal.text_dim);
                }
            }
        }
    }

    /// Names the areas of the map where a type is at home, like countries.
    #[allow(clippy::too_many_arguments)]
    fn paint_regions(
        &self,
        painter: &Painter,
        inner: Rect,
        scene: &Scene,
        to_screen: &dyn Fn(Point) -> Pos2,
        spot: &dyn Fn(u32) -> Pos2,
        light: f32,
        pal: &Palette,
    ) {
        // The names keep out of the way of the current sample and the walk.
        let marked = scene.walk.iter().chain(&scene.current).filter(|i| (**i as usize) < self.to.len());
        let mut taken: Vec<Rect> = marked.map(|i| Rect::from_center_size(spot(*i), Vec2::splat(20.0))).collect();
        // And of the zoom buttons and the density slider.
        let corner = inner.max + Vec2::splat(MARGIN);
        taken.extend([vec2(42.0, 92.0), vec2(214.0, 40.0)].map(|size| Rect::from_min_max(corner - size, corner)));
        let mut named: Vec<(Name, Pos2)> = Vec::new();
        // On a small map they'd cover most of it, so there are fewer.
        let height = to_screen([0.0, 1.0]).y - to_screen([0.0, 0.0]).y;
        let apart = 3.0 + 14.0 * (1.0 - height / 450.0).clamp(0.0, 1.0);
        for region in &self.regions {
            let at = to_screen(region.at);
            // Zooming in makes room for the smaller areas. The same name isn't repeated close by.
            let enough = region.main || region.dots as f32 * self.camera.zoom.powf(1.5) >= 40.0;
            if !enough || !inner.contains(at) || named.iter().any(|(name, other)| *name == region.name && other.distance(at) < 130.0) {
                continue;
            }
            let size = if region.main { 13.0 } else { 11.5 };
            let (label, icon_size) = match region.name {
                Name::Type(kind) => (kind.label().to_owned(), size),
                Name::Pack(folder) => (shorten(painter, &pack_name(scene.library, folder), size, 200.0), if self.pack_colors { 7.0 } else { 11.0 }),
            };
            let galley = painter.layout_no_wrap(label, FontId::proportional(size), pal.text);
            let whole = Rect::from_center_size(at, galley.size() + vec2(icon_size + 5.0, 0.0)).expand2(vec2(6.0, 3.0));
            // Not cut off at the edges.
            let room = inner.expand(MARGIN - 6.0);
            let inwards = |low: f32, high: f32, from: f32, to: f32| (from - low).max(0.0) - (high - to).max(0.0);
            let shift = vec2(inwards(whole.left(), whole.right(), room.left(), room.right()), inwards(whole.top(), whole.bottom(), room.top(), room.bottom()));
            let (whole, at) = (whole.translate(shift), at + shift);
            if taken.iter().any(|t| t.expand(apart).intersects(whole)) {
                continue;
            }
            taken.push(whole);
            named.push((region.name, at));
            painter.rect_filled(whole, 4.0, pal.panel.gamma_multiply(0.8));
            let icon = Rect::from_center_size(pos2(whole.left() + 6.0 + icon_size / 2.0, at.y), Vec2::splat(icon_size));
            match region.name {
                Name::Type(kind) => icons::kind(painter, icon, kind, kind_color(kind, light)),
                Name::Pack(_) if !self.pack_colors => icons::folder(painter, icon, pal.text_dim),
                Name::Pack(folder) => {
                    painter.circle_filled(icon.center(), icon_size / 2.0, pack_color(folder as usize, light));
                }
            }
            painter.galley(pos2(icon.right() + 5.0, at.y - galley.size().y / 2.0), galley, pal.text);
        }
    }

    /// The path the nudges took.
    fn paint_walk(&self, painter: &Painter, scene: &Scene, radius: f32, spot: &dyn Fn(u32) -> Pos2, pal: &Palette) {
        let points: Vec<Pos2> = scene.walk.iter().filter(|i| (**i as usize) < self.to.len()).map(|i| spot(*i)).collect();
        if points.len() > 1 {
            painter.add(Shape::line(points.clone(), Stroke::new(4.0f32, pal.panel.gamma_multiply(0.6))));
            painter.add(Shape::line(points.clone(), Stroke::new(1.5f32, pal.text.gamma_multiply(0.75))));
        }
        for (i, at) in scene.walk.iter().zip(&points) {
            painter.circle_filled(*at, radius + 3.4, pal.panel);
            painter.circle_filled(*at, radius + 1.8, self.colors.get(*i as usize).copied().unwrap_or(pal.text));
        }
    }

    /// The current sample: a big dot in a ring that fills up as it plays. It has to stand out from
    /// thousands of others, so it gets a clearing to itself and ticks that point at it.
    #[allow(clippy::too_many_arguments)]
    fn paint_current(&self, painter: &Painter, at: Pos2, radius: f32, color: Color32, playing: Option<f32>, now: f64, pal: &Palette) {
        let t = easing::cubic_out((((now - self.current_at) / 0.3) as f32).clamp(0.0, 1.0));
        let ring = radius.max(3.0) + 9.0 + (1.0 - t) * 26.0;
        painter.circle_filled(at, ring + 6.0, pal.panel.gamma_multiply(0.55 * t));
        painter.circle_filled(at, ring, pal.panel.gamma_multiply(0.95 * t));
        let ink = pal.text.gamma_multiply(t);
        for quarter in 0..4 {
            let out = Vec2::angled(quarter as f32 * std::f32::consts::FRAC_PI_2);
            let tick = [at + out * (ring + 1.0), at + out * (ring + 8.0)];
            painter.line_segment(tick, Stroke::new(5.0f32, pal.panel.gamma_multiply(0.8 * t)));
            painter.line_segment(tick, Stroke::new(2.0f32, ink));
        }
        painter.circle_stroke(at, ring, Stroke::new(2.0f32, if playing.is_some() { ink.gamma_multiply(0.35) } else { ink }));
        painter.circle_filled(at, radius.max(3.0) + 2.6, color);
        if let Some(position) = playing {
            let points: Vec<Pos2> = (0..=48)
                .map(|i| at + Vec2::angled((position * i as f32 / 48.0 - 0.25) * std::f32::consts::TAU) * ring)
                .collect();
            painter.add(Shape::line(points, Stroke::new(2.5f32, pal.text)));
        }
    }

    /// The visible sample closest to `from` in a direction, for the arrow keys.
    pub fn towards(&self, from: u32, direction: Vec2, visible: &[bool]) -> Option<u32> {
        let start = *self.to.get(from as usize)?;
        let mut best: Option<(f32, u32)> = None;
        for (i, p) in self.to.iter().enumerate().filter(|(i, _)| visible[*i] && *i != from as usize) {
            let offset = vec2((p[0] - start[0]) * ASPECT, p[1] - start[1]);
            let (ahead, aside) = (offset.dot(direction), offset.dot(direction.rot90()).abs());
            if ahead > 1e-6 && aside <= ahead {
                let cost = ahead + 1.5 * aside;
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, i as u32));
                }
            }
        }
        best.map(|(_, i)| i)
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_hint(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        panel: Rect,
        scene: &Scene,
        hovered: Option<u32>,
        pal: &Palette,
        response: &Response,
    ) {
        let wanted = scene.hints && !scene.library.is_empty() && response.contains_pointer() && self.gesture != Gesture::Panning;
        let shown = ctx.animate_bool_with_time(Id::unique("map-hint"), wanted, 0.25);
        if wanted {
            let segments: Vec<String> = if hovered.is_some() && hovered == scene.current {
                vec!["Drag into your DAW".into(), format!("{} to copy", chord(KEYS.command, "C")), "N to nudge".into()]
            } else {
                vec![
                    "Click or sweep to listen".into(),
                    "Scroll or pinch to move around".into(),
                    "N to nudge".into(),
                    "? for all keys".into(),
                ]
            };
            self.hint = segments.join("  ·  ");
        }
        if shown <= 0.0 || self.hint.is_empty() {
            return;
        }
        let galley = painter.layout_no_wrap(self.hint.clone(), font(11.0), pal.text);
        if galley.size().x > panel.width() - 250.0 {
            return;
        }
        let lift = if self.scales[0].is_some() { 26.0 } else { 0.0 };
        let at = pos2(panel.left() + 14.0, panel.bottom() - 10.0 - galley.size().y - lift);
        let pill = Rect::from_min_size(at, galley.size()).expand2(vec2(6.0, 3.0));
        painter.rect_filled(pill, 3.0, pal.panel.gamma_multiply(0.93 * shown));
        painter.galley(at, galley, pal.text.gamma_multiply(0.7 * shown));
    }

    /// Buttons for people without a wheel or a trackpad.
    pub fn zoom_buttons(&mut self, ui: &mut Ui, panel: Rect, visible: &[bool], filtered: bool, pal: &Palette) {
        let size = 26.0;
        let lift = if self.scales[0].is_some() { 26.0 } else { 0.0 };
        let column = Rect::from_min_size(pos2(panel.right() - 10.0 - size, panel.bottom() - 10.0 - lift - 3.0 * size), vec2(size, 3.0 * size));
        ui.painter().rect_filled(column, 4.0, pal.panel.gamma_multiply(0.93));
        let cell = |i: usize| Rect::from_min_size(column.min + vec2(0.0, i as f32 * size), Vec2::splat(size));
        if widgets::icon_button(ui, cell(0), Id::unique("zoom-in"), false, pal, icons::plus).on_hover_text("Zoom in").clicked() {
            self.zoom_by(1.6);
        }
        if widgets::icon_button(ui, cell(1), Id::unique("zoom-out"), false, pal, icons::minus).on_hover_text("Zoom out").clicked() {
            self.zoom_by(1.0 / 1.6);
        }
        let tip = if filtered && self.is_home() { "Zoom to what's shown (0)" } else { "Show the whole map (0)" };
        if widgets::icon_button(ui, cell(2), Id::unique("zoom-fit"), false, pal, icons::fit).on_hover_text(tip).clicked() {
            self.fit_or_frame(visible, filtered);
        }
    }

    /// How far apart the dots are, next to the zoom buttons.
    pub fn density_slider(&mut self, ui: &mut Ui, panel: Rect, density: &mut f32, pal: &Palette) {
        let lift = if self.scales[0].is_some() { 26.0 } else { 0.0 };
        let rect = Rect::from_min_size(pos2(panel.right() - 42.0 - 168.0, panel.bottom() - 36.0 - lift), vec2(168.0, 26.0));
        ui.painter().rect_filled(rect, 4.0, pal.panel.gamma_multiply(0.93));
        ui.painter().text(rect.left_center() + vec2(9.0, 0.0), eframe::egui::Align2::LEFT_CENTER, "Density", font(12.0), pal.text);
        let slider = Rect::from_min_max(pos2(rect.left() + 60.0, rect.top() + 4.0), rect.max - vec2(6.0, 4.0));
        let text = format!("{:.0}%", *density * 100.0);
        widgets::slider(ui, slider, Id::unique("density"), density, super::prefs::DENSITY, &text, pal)
            .0
            .on_hover_text("Lower gives every dot more room, higher keeps like closer to like. Double-click to reset");
    }

    pub fn fit_or_frame(&mut self, visible: &[bool], filtered: bool) {
        if filtered && self.is_home() { self.frame(visible) } else { self.fit() }
    }

    #[cfg(test)]
    pub fn spot_for_tests(&self, panel: Rect, sample: u32) -> Pos2 {
        let whole = self.fit_into(panel).1;
        let p = self.to[sample as usize];
        whole.center() + vec2(p[0] - self.camera.center[0], p[1] - self.camera.center[1]) * whole.size() * self.camera.zoom
    }
}

fn axis_position(at: f32, parked: f32) -> f32 {
    parked + (1.0 - parked) * at
}

/// Small enough to leave a gap between dots that are `gap` apart, large enough to see.
fn dot_radius(gap: f32, zoom: f32) -> f32 {
    ((gap * 0.32).clamp(0.9, 2.6) * zoom.powf(0.4)).min(5.5)
}

/// The areas where one type, or one pack, has most of the dots. The main ones come first.
fn regions(library: &Library, points: &[Point], chosen: &[usize], by_pack: bool) -> Vec<Region> {
    const COLUMNS: usize = 48;
    const ROWS: usize = 32;
    const AREAS: usize = 14;
    let packs = if by_pack { library.packs() } else { Vec::new() };
    let cell = |p: &Point| ((p[0].clamp(0.0, 0.999) * COLUMNS as f32) as usize, (p[1].clamp(0.0, 0.999) * ROWS as f32) as usize);
    let mut all = vec![0usize; COLUMNS * ROWS];
    let mut dots: std::collections::HashMap<Name, Vec<usize>> = Default::default();
    for &i in chosen {
        let (x, y) = cell(&points[i]);
        all[y * COLUMNS + x] += 1;
        let sample = &library.samples[i];
        let name = if by_pack { Name::Pack(packs[sample.folder as usize]) } else { Name::Type(sample.kind()) };
        dots.entry(name).or_default().push(i);
    }
    let near = |(x, y): (usize, usize), (px, py): (usize, usize)| x.abs_diff(px) <= 2 && y.abs_diff(py) <= 1;
    let least = (chosen.len() / 2500).max(5);
    let mut found = Vec::new();
    for (name, dots) in dots {
        let mut grid = vec![0f32; COLUMNS * ROWS];
        for i in &dots {
            let (x, y) = cell(&points[*i]);
            for (dx, dy, weight) in [(0i32, 0i32, 1.0f32), (1, 0, 0.6), (-1, 0, 0.6), (0, 1, 0.6), (0, -1, 0.6)] {
                let (x, y) = (x as i32 + dx, y as i32 + dy);
                if (0..COLUMNS as i32).contains(&x) && (0..ROWS as i32).contains(&y) {
                    grid[y as usize * COLUMNS + x as usize] += weight;
                }
            }
        }
        let first = found.len();
        for _ in 0..AREAS {
            let (peak, height) = grid.iter().enumerate().fold((0, 0f32), |b, (i, v)| if *v > b.1 { (i, *v) } else { b });
            if height <= 0.0 {
                break;
            }
            let peak = (peak % COLUMNS, peak / COLUMNS);
            let around: Vec<&Point> = dots.iter().map(|i| &points[*i]).filter(|p| near(cell(p), peak)).collect();
            let everyone: usize = (0..COLUMNS * ROWS).filter(|c| near((c % COLUMNS, c / COLUMNS), peak)).map(|c| all[c]).sum();
            if around.len() >= least && around.len() * 5 >= everyone * 2 {
                let at = [0, 1].map(|d| around.iter().map(|p| p[d]).sum::<f32>() / around.len() as f32);
                found.push(Region { name, at, dots: around.len(), main: false });
            }
            // Neighbouring areas start where this one ends.
            for (i, value) in grid.iter_mut().enumerate() {
                let (x, y) = (i % COLUMNS, i / COLUMNS);
                if x.abs_diff(peak.0) <= 4 && y.abs_diff(peak.1) <= 2 {
                    *value = 0.0;
                }
            }
        }
        if let Some(main) = found[first..].iter_mut().max_by_key(|r| r.dots) {
            main.main = true;
        }
    }
    found.sort_by(|a, b| (b.main, b.dots, a.at[0]).partial_cmp(&(a.main, a.dots, b.at[0])).unwrap());
    found
}

/// A folder's name, without repeating the one it's in: "Trap Drums" in "Maker", for "Maker - Trap Drums".
pub(crate) fn pack_name(library: &Library, folder: u32) -> String {
    let folder = &library.folders[folder as usize];
    let short = folder.parent.and_then(|parent| {
        let rest = folder.name.strip_prefix(library.folders[parent as usize].name.as_str())?;
        let short = rest.trim_start_matches([' ', '-', '_']);
        (rest.len() > short.len() && short.len() > 2).then(|| short.to_owned())
    });
    short.unwrap_or_else(|| folder.name.clone())
}

/// A direction and distance for each dot, always the same, as if random: up to 1 long.
fn scatter(i: u32) -> Vec2 {
    let mixed = (i ^ (i >> 15)).wrapping_mul(0x2c1b_3c6d);
    let mixed = (mixed ^ (mixed >> 12)).wrapping_mul(0x297a_2d39);
    let mixed = mixed ^ (mixed >> 15);
    let (angle, length) = ((mixed & 0xffff) as f32 / 65536.0, (mixed >> 16) as f32 / 65536.0);
    Vec2::angled(angle * std::f32::consts::TAU) * length.sqrt()
}

fn add_dot(mesh: &mut Mesh, center: Pos2, radius: f32, color: Color32) {
    let first = mesh.vertices.len() as u32;
    // The disc fills three quarters of the texture; the rest is its soft edge.
    let half = radius * 4.0 / 3.0;
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        mesh.vertices.push(Vertex { pos: center + vec2(x * 2.0 - 1.0, y * 2.0 - 1.0) * half, uv: pos2(x, y), color });
    }
    mesh.indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
}

fn dot_texture(ctx: &Context) -> TextureHandle {
    const SIZE: usize = 24;
    let middle = SIZE as f32 / 2.0;
    let pixels = (0..SIZE * SIZE)
        .map(|i| {
            let (x, y) = ((i % SIZE) as f32 + 0.5 - middle, (i / SIZE) as f32 + 0.5 - middle);
            let edge = middle * 0.75 - (x * x + y * y).sqrt();
            Color32::from_white_alpha(((edge / 2.0 + 0.5).clamp(0.0, 1.0) * 255.0) as u8)
        })
        .collect();
    ctx.load_texture("dot", ColorImage::new([SIZE, SIZE], pixels), TextureOptions::LINEAR)
}

/// The facts about a sample, shortest first, for one line.
pub(crate) fn facts(sample: &Sample) -> Vec<String> {
    let d = &sample.descriptors;
    let mut facts = vec![Property::Length.format(d.duration)];
    match (sample.key, d.pitch) {
        (Some(key), Some(pitch)) if key.mode.is_none() && (pitch.round() as i32).rem_euclid(12) == key.root as i32 => {
            facts.push(note_name(pitch));
        }
        (Some(key), _) => facts.push(key.to_string()),
        _ => {}
    }
    if let Some(bpm) = sample.bpm {
        facts.push(Property::Tempo.format(bpm));
    }
    facts
}

/// The current sample's name next to its ring.
fn name_tag(painter: &Painter, panel: Rect, at: Pos2, radius: f32, sample: &Sample, pal: &Palette) {
    if !panel.contains(at) {
        return;
    }
    let galley = painter.layout_no_wrap(shorten(painter, &sample.name, 12.0, 200.0), font(12.0), pal.text);
    let offset = radius.max(3.0) + 24.0;
    let size = galley.size() + vec2(12.0, 6.0);
    let left = if at.x + offset + size.x < panel.right() - 6.0 { at.x + offset } else { at.x - offset - size.x };
    // Without room on either side it goes underneath.
    let (left, top) = if left < panel.left() + 6.0 {
        let most = (panel.right() - 6.0 - size.x).max(panel.left() + 6.0);
        ((at.x - size.x / 2.0).clamp(panel.left() + 6.0, most), at.y + offset)
    } else {
        (left, at.y - size.y / 2.0)
    };
    let rect = Rect::from_min_size(pos2(left, top), size);
    painter.rect_filled(rect, 4.0, pal.panel.gamma_multiply(0.93));
    painter.rect_stroke(rect, 4.0, Stroke::new(1.0f32, pal.text.gamma_multiply(0.3)), StrokeKind::Inside);
    painter.galley(rect.min + vec2(6.0, 3.0), galley, pal.text);
}

fn tooltip(painter: &Painter, panel: Rect, at: Pos2, radius: f32, sample: &Sample, light: f32, pal: &Palette) {
    let name = shorten(painter, &sample.name, 13.0, 260.0);
    let name = painter.layout_no_wrap(name, font(13.0), pal.text);
    let kind = sample.kind();
    let details = format!("{}   {}", kind.label(), facts(sample).join("   "));
    let details = painter.layout_no_wrap(details, font(11.0), pal.text_dim);
    let size = vec2(name.size().x.max(details.size().x) + 46.0, 40.0);
    // To the upper right, unless there's no room.
    let x = if at.x + 16.0 + size.x < panel.right() - 8.0 { at.x + 16.0 } else { at.x - 16.0 - size.x };
    let y = if at.y - 14.0 - size.y > panel.top() + 8.0 { at.y - 14.0 - size.y } else { at.y + 14.0 + radius };
    let rect = Rect::from_min_size(pos2(x.max(panel.left() + 8.0), y), size);
    popup_frame(painter, rect, pal);
    let icon = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(20.0));
    icons::kind(painter, icon, kind, theme::kind_color(kind, light));
    painter.galley(pos2(rect.left() + 38.0, rect.top() + 5.0), name, pal.text);
    painter.galley(pos2(rect.left() + 38.0, rect.top() + 22.0), details, pal.text_dim);
}

/// Cuts text off with an ellipsis where it stops fitting. Sample names differ at the end more often
/// than at the start, so the cut goes in the middle.
pub(crate) fn shorten(painter: &Painter, text: &str, size: f32, width: f32) -> String {
    let fits = |text: &str| painter.layout_no_wrap(text.to_owned(), font(size), Color32::WHITE).size().x <= width;
    if fits(text) {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut low, mut high) = (0, chars.len());
    let cut = |keep: usize| {
        let front = keep * 2 / 5;
        let back = keep - front;
        format!("{}…{}", chars[..front].iter().collect::<String>().trim_end(), chars[chars.len() - back..].iter().collect::<String>().trim_start())
    };
    while low + 1 < high {
        let middle = (low + high) / 2;
        if fits(&cut(middle)) { low = middle } else { high = middle }
    }
    cut(low)
}
