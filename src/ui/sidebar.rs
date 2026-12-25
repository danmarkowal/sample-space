//! The filters, next to the packs (see [`super::packs`]).

use eframe::egui::{self, Align2, CursorIcon, Id, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::map::{PANEL_RADIUS, shorten};
use super::theme::{Palette, kind_color, lerp_color, note_color};
use super::widgets::{self, font, hover_t};
use super::{App, center_of, icons, keys::KEYS, thousands};
use crate::analysis::key::{Mode, NOTE_NAMES};
use crate::classify::taxonomy::Kind;
use crate::filter::{FormFilter, Rule};
use crate::library::Trait;
use crate::property::Property;

const ROW: f32 = 23.0;
const PAD: f32 = 12.0;

/// What a click on a row of a tree asks for.
enum RowAction {
    None,
    Show,
    Hide,
    Fold,
}

struct Row<'a> {
    label: &'a str,
    count: u32,
    depth: usize,
    /// `None` for a row without anything below it.
    open: Option<bool>,
    rule: Option<Rule>,
    /// Whether its samples are shown, by whatever rule applies to it.
    shown: bool,
    /// The current sample is in it, and in none of the open rows below it.
    here: bool,
    /// It's folded, and there are rules on something in it.
    inside: bool,
}

impl App {
    pub(super) fn sidebar(&mut self, ui: &mut Ui, panel: Rect, light: f32, pal: &Palette) {
        ui.painter().rect_filled(panel, PANEL_RADIUS, pal.panel);
        let tabs = Rect::from_min_size(panel.min + vec2(10.0, 9.0), vec2(panel.width() - 20.0, 22.0));
        let excluded = self.prefs.excluded.values().filter(|on| **on).count();
        let packs = if excluded > 0 { format!("Packs ({excluded} off)") } else { "Packs".to_owned() };
        let dropping = self.files_over.1;
        let mut tab = (self.prefs.show_packs || dropping) as usize;
        if widgets::segmented(ui, tabs, Id::unique("sidebar-tab"), &["Filters", &packs], &mut tab, pal) {
            self.prefs.show_packs = tab == 1;
        }
        let below = Rect::from_min_max(pos2(panel.left(), tabs.bottom()), panel.max);
        if self.prefs.show_packs || dropping {
            self.packs(ui, below, dropping.then(|| self.is_over(panel)), pal);
            let t = ui.ctx().animate_bool_with_time(Id::unique("drop-here"), dropping, 0.14);
            let line = Stroke::new(1.5f32, lerp_color(pal.text_dim, pal.accent, self.is_over(panel) as u8 as f32).gamma_multiply(t));
            ui.painter().rect_stroke(panel, PANEL_RADIUS, line, StrokeKind::Inside);
            return;
        }

        let header = Rect::from_min_size(below.min, vec2(panel.width(), 36.0));
        let total = self.outcome.present.iter().filter(|p| **p).count();
        let active = self.filter.is_active();
        let text = if active { format!("{} of {}", thousands(self.outcome.count), thousands(total)) } else { super::samples(total) };
        ui.painter().text(header.left_center() + vec2(PAD, 0.0), Align2::LEFT_CENTER, text, font(14.0), pal.text);
        if active {
            let clear = Rect::from_min_max(pos2(header.right() - 60.0, header.top() + 8.0), pos2(header.right() - PAD, header.bottom() - 8.0));
            if widgets::link(ui, clear, Id::unique("clear-filters"), "Clear", Align2::RIGHT_CENTER, pal).clicked() {
                self.filter.clear();
            }
        }

        let body = Rect::from_min_max(pos2(panel.left(), header.bottom()), panel.max - vec2(0.0, 4.0));
        let mut content = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("sidebar"));
        content.spacing_mut().item_spacing = Vec2::ZERO;
        content.spacing_mut().scroll = egui::style::ScrollStyle::floating();
        ScrollArea::vertical().auto_shrink([false, false]).show(&mut content, |ui| {
            self.quick_filters(ui, pal);
            if self.section(ui, "type", "Type", pal) {
                self.kinds(ui, light, pal);
            }
            if self.section(ui, "character", "Character", pal) {
                self.traits(ui, pal);
            }
            if self.section(ui, "key", "Key", pal) {
                self.keyboard(ui, light, pal);
            }
            if self.section(ui, "ranges", "Ranges", pal) {
                for property in [Property::Length, Property::Pitch, Property::Tempo, Property::Brightness] {
                    self.range(ui, property, pal);
                }
                ui.add_space(6.0);
            }
            ui.add_space(8.0);
        });
    }

    /// A heading that folds what's below it. Returns whether that's open.
    fn section(&mut self, ui: &mut Ui, key: &str, title: &str, pal: &Palette) -> bool {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        let id = Id::unique("section").with(key);
        let response = ui.interact(rect, id, Sense::click());
        let folded = self.prefs.folded.iter().any(|f| f == key);
        if response.clicked() {
            if folded {
                self.prefs.folded.retain(|f| f != key);
            } else {
                self.prefs.folded.push(key.to_owned());
            }
        }
        let hover = hover_t(ui.ctx(), id, response.hovered());
        let open_t = ui.ctx().animate_bool_with_time(id.with("open"), !folded, 0.14);
        let painter = ui.painter();
        painter.line_segment([rect.left_top() + vec2(PAD, 0.0), rect.right_top() - vec2(PAD, 0.0)], Stroke::new(1.0f32, pal.field));
        let color = lerp_color(pal.text_dim, pal.text, hover);
        widgets::paint_fold_triangle(painter, pos2(rect.left() + PAD + 4.0, rect.center().y + 1.0), 7.5, open_t, color);
        painter.text(pos2(rect.left() + PAD + 15.0, rect.center().y + 1.0), Align2::LEFT_CENTER, title, font(13.0), pal.text);
        !folded
    }

    fn quick_filters(&mut self, ui: &mut Ui, pal: &Palette) {
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
        let row = Rect::from_min_size(area.min + vec2(PAD, 0.0), vec2(area.width() - 2.0 * PAD, 22.0));
        let mut form = self.filter.form as usize;
        if widgets::segmented(ui, row, Id::unique("form"), &["All", "One-shots", "Loops"], &mut form, pal) {
            self.filter.form = [FormFilter::All, FormFilter::OneShots, FormFilter::Loops][form];
        }
        let half = row.width() / 2.0 - 3.0;
        for (i, (label, tip, on)) in [
            ("Favourites", "Only samples you've hearted", &mut self.filter.favourites),
            ("Not played", "Only samples you haven't played yet", &mut self.filter.unplayed),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::from_min_size(row.left_bottom() + vec2(i as f32 * (half + 6.0), 7.0), vec2(half, 22.0));
            let response = ui.interact(rect, Id::unique("quick").with(i), Sense::click()).on_hover_text(tip);
            if response.clicked() {
                *on = !*on;
            }
            let hover = hover_t(ui.ctx(), response.id, response.hovered());
            let on_t = ui.ctx().animate_bool_with_time(response.id.with("on"), *on, 0.12);
            let fill = lerp_color(lerp_color(pal.field, pal.field_hover, hover), lerp_color(pal.accent, pal.accent_hover, hover), on_t);
            ui.painter().rect_filled(rect, 2.0, fill);
            let color = lerp_color(lerp_color(pal.text_dim, pal.text, hover), pal.on_accent, on_t);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font(12.0), color);
        }
    }

    fn kinds(&mut self, ui: &mut Ui, light: f32, pal: &Palette) {
        let at = self.current.map(|i| self.library.samples[i as usize].kind());
        let shown = self.filter.kinds.resolve(Kind::ALL.iter().copied(), Kind::parent);
        for &kind in Kind::ALL {
            // Everything above it has to be unfolded.
            if kind.lineage().skip(1).any(|above| !self.is_open(above.key())) {
                continue;
            }
            let folded = kind.children().next().is_some() && !self.is_open(kind.key());
            let row = Row {
                here: at.is_some_and(|at| at == kind || folded && at.is_within(kind)),
                inside: folded && self.filter.kinds.below(kind, Kind::parent),
                label: kind.label(),
                count: self.outcome.kind_counts[kind.index()],
                depth: kind.depth(),
                open: kind.children().next().map(|_| self.is_open(kind.key())),
                rule: self.filter.kinds.get(kind),
                shown: shown[kind.index()],
            };
            let id = Id::unique("kind").with(kind.key());
            match tree_row(ui, id, &row, pal, |painter, rect, dim| {
                icons::kind(painter, rect, kind, kind_color(kind, light).gamma_multiply(dim));
            }) {
                RowAction::Show => self.filter.kinds.toggle(kind, Rule::Show),
                RowAction::Hide => self.filter.kinds.toggle(kind, Rule::Hide),
                RowAction::Fold => self.flip_open(kind.key()),
                RowAction::None => {}
            }
        }
        ui.add_space(6.0);
    }

    /// Everything starts folded, except for the drums and the library's own folders. Folds that differ from that are remembered.
    pub(super) fn is_open(&self, key: &str) -> bool {
        self.prefs.folded.iter().any(|f| f.strip_prefix('=') == Some(key)) != (key == "drums" || key.starts_with("root:"))
    }

    pub(super) fn flip_open(&mut self, key: &str) {
        let entry = format!("={key}");
        match self.prefs.folded.iter().position(|f| *f == entry) {
            Some(at) => {
                self.prefs.folded.remove(at);
            }
            None => self.prefs.folded.push(entry),
        }
    }

    fn traits(&mut self, ui: &mut Ui, pal: &Palette) {
        let rows = Trait::ALL.len().div_ceil(2);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * 26.0 + 6.0), Sense::hover());
        let half = (area.width() - 2.0 * PAD - 4.0) / 2.0;
        for (i, what) in Trait::ALL.into_iter().enumerate() {
            let at = area.min + vec2(PAD + (i % 2) as f32 * (half + 4.0), (i / 2) as f32 * 26.0);
            let rect = Rect::from_min_size(at, vec2(half, 23.0));
            let id = Id::unique("trait").with(i);
            let count = self.outcome.trait_counts[i];
            let tip = format!("{}. {}+click to hide these", what.explanation(), KEYS.alt);
            let response = ui.interact(rect, id, Sense::click());
            let hover = hover_t(ui.ctx(), id, response.hovered());
            let alt = ui.input(|i| i.modifiers.alt);
            if response.clicked() || response.secondary_clicked() {
                let rule = if alt || response.secondary_clicked() { Rule::Hide } else { Rule::Show };
                if self.filter.traits.insert(what, rule) == Some(rule) {
                    self.filter.traits.remove(&what);
                }
            }
            let rule = self.filter.traits.get(&what).copied();
            let on_t = ui.ctx().animate_bool_with_time(id.with("on"), rule == Some(Rule::Show), 0.12);
            let painter = ui.painter();
            let fill = lerp_color(lerp_color(pal.field.gamma_multiply(0.55), pal.field_hover, hover), pal.accent, on_t);
            painter.rect_filled(rect, 2.0, fill);
            let hidden = rule == Some(Rule::Hide);
            let faint = if count == 0 && rule.is_none() || hidden { pal.faded(0.45) } else { 1.0 };
            let color = lerp_color(pal.text, pal.on_accent, on_t).gamma_multiply(faint);
            icons::character(painter, Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), Vec2::splat(13.0)), what, color);
            let text = painter.text(pos2(rect.left() + 26.0, rect.center().y), Align2::LEFT_CENTER, what.label(), font(12.0), color);
            if hidden {
                painter.line_segment([text.left_center() - vec2(2.0, 0.0), text.right_center() + vec2(2.0, 0.0)], Stroke::new(1.0f32, pal.warning));
            }
            response.on_hover_text(format!("{tip}\n{}", super::samples(count as usize)));
        }
    }

    /// Piano keys to pick roots from: an octave, and as much of the next as there's room for. That
    /// keeps the keys in shape, and about the same size, however wide the panel is.
    fn keyboard(&mut self, ui: &mut Ui, light: f32, pal: &Palette) {
        const NATURALS: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
        const KEY: Vec2 = vec2(28.8, 54.0);
        let across = ui.available_width() - 2.0 * PAD;
        let count = ((across / KEY.x).round() as usize).max(7);
        let width = across / count as f32;
        let height = (width * KEY.y / KEY.x).round();
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height + 38.0), Sense::hover());
        let keys = Rect::from_min_size(area.min + vec2(PAD, 2.0), vec2(across, height));
        let natural = |i: usize| Rect::from_min_size(keys.min + vec2(i as f32 * width, 0.0), vec2(width - 1.5, keys.height()));
        let sharp = |i: usize| {
            Rect::from_min_size(pos2(keys.left() + (i + 1) as f32 * width - width * 0.31 - 0.75, keys.top()), vec2(width * 0.62, keys.height() * 0.58))
        };
        let most = self.outcome.root_counts.iter().max().copied().unwrap_or(0).max(1) as f32;
        // Between the naturals, except after E and B. One at the end would stick out.
        let sharps = (0..count - 1).filter(|i| ![2, 6].contains(&(i % 7)));
        let mut clicked = None;
        // The sharps are on top, so they're asked last and get the pointer first.
        let naturals = (0..count).map(|i| (i, NATURALS[i % 7], natural(i), false));
        for (i, root, rect, is_sharp) in naturals.chain(sharps.map(|i| (i, NATURALS[i % 7] + 1, sharp(i), true))) {
            let id = Id::unique("root").with((root, i / 7));
            let response = ui.interact(rect, id, Sense::click());
            if response.clicked() {
                clicked = Some(root);
            }
            let hover = hover_t(ui.ctx(), id, response.hovered());
            let on_t = ui.ctx().animate_bool_with_time(id.with("on"), self.filter.roots.contains(&root), 0.12);
            let base = if is_sharp { lerp_color(pal.band, pal.text_dim, 0.12) } else { lerp_color(pal.field, pal.text, 0.12) };
            let color = lerp_color(lerp_color(base, pal.text_dim, hover * 0.35), note_color(root, light), on_t);
            let painter = ui.painter();
            if is_sharp {
                painter.rect_filled(rect.expand2(vec2(1.5, 0.0)), 0.0, pal.panel);
            }
            painter.rect_filled(rect, 2.0, color);
            // A bar at the bottom of each key says how common it is.
            let count = self.outcome.root_counts[root as usize];
            let level = Rect::from_min_max(
                pos2(rect.left() + 3.0, rect.bottom() - 5.0),
                pos2(rect.left() + 3.0 + (rect.width() - 6.0) * count as f32 / most, rect.bottom() - 3.0),
            );
            painter.rect_filled(level, 0.0, lerp_color(note_color(root, light), pal.check, on_t));
            if !is_sharp {
                let text = lerp_color(pal.text_dim, pal.check, on_t);
                painter.text(rect.center_bottom() - vec2(0.0, 13.0), Align2::CENTER_CENTER, NOTE_NAMES[root as usize], font(11.0), text);
            }
            response.on_hover_text(format!("{}: {}", NOTE_NAMES[root as usize], super::samples(count as usize)));
        }
        if let Some(root) = clicked {
            match self.filter.roots.iter().position(|r| *r == root) {
                Some(at) => {
                    self.filter.roots.remove(at);
                }
                None => self.filter.roots.push(root),
            }
        }
        let modes = Rect::from_min_size(keys.left_bottom() + vec2(0.0, 8.0), vec2(keys.width(), 22.0));
        let mut mode = match self.filter.mode {
            None => 0,
            Some(Mode::Major) => 1,
            Some(Mode::Minor) => 2,
        };
        if widgets::segmented(ui, modes, Id::unique("mode"), &["Any", "Major", "Minor"], &mut mode, pal) {
            self.filter.mode = [None, Some(Mode::Major), Some(Mode::Minor)][mode];
        }
    }

    fn range(&mut self, ui: &mut Ui, property: Property, pal: &Palette) {
        let limits = self.filter.ranges.get(&property).copied();
        let (scale, bins) = self.scale(property);
        let (mut low, mut high) = limits.map_or((0.0, 1.0), |(low, high)| {
            (if low == f32::NEG_INFINITY { 0.0 } else { scale.position(low) }, if high == f32::INFINITY { 1.0 } else { scale.position(high) })
        });
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
        let row = Rect::from_min_size(area.min + vec2(PAD, 0.0), vec2(area.width() - 2.0 * PAD, 18.0));
        let slider = Rect::from_min_size(row.left_bottom(), vec2(row.width(), 24.0));
        let id = Id::unique("range").with(property.label());
        let (response, changed) = widgets::range_slider(ui, slider, id, &mut low, &mut high, bins, pal);
        let label = |at: f32| property.format(scale.value(at));
        let text = match (low > 0.0, high < 1.0) {
            (false, false) => "Any".to_owned(),
            (true, false) => format!("From {}", label(low)),
            (false, true) => format!("Up to {}", label(high)),
            (true, true) => format!("{} to {}", label(low), label(high)),
        };
        // The ends of the scale let everything through that has a value at all.
        let limits = (
            if low <= 0.0 { f32::NEG_INFINITY } else { scale.value(low) },
            if high >= 1.0 { f32::INFINITY } else { scale.value(high) },
        );
        let painter = ui.painter();
        painter.text(row.left_center(), Align2::LEFT_CENTER, property.label(), font(12.0), pal.text);
        painter.text(row.right_center(), Align2::RIGHT_CENTER, text, font(12.0), pal.text_dim);
        response.on_hover_text("Drag either end. Double-click to reset");
        if changed {
            if low <= 0.0 && high >= 1.0 {
                self.filter.ranges.remove(&property);
            } else {
                self.filter.ranges.insert(property, limits);
            }
        }
    }
}

/// A row of the types: click it to show only that, click the eye to hide it.
fn tree_row(
    ui: &mut Ui,
    id: Id,
    row: &Row,
    pal: &Palette,
    icon: impl FnOnce(&egui::Painter, Rect, f32),
) -> RowAction {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return RowAction::None;
    }
    let mut action = RowAction::None;
    let response = ui.interact(rect, id, Sense::click());
    let left = rect.left() + PAD + row.depth as f32 * 14.0;
    let fold = Rect::from_center_size(pos2(left + 4.0, rect.center().y), Vec2::splat(18.0));
    let eye = Rect::from_center_size(pos2(rect.right() - PAD - 7.0, rect.center().y), Vec2::splat(18.0));
    let eye_response = ui.interact(eye, id.with("hide"), Sense::click());
    let over = response.hovered() || eye_response.hovered();
    let alt = ui.input(|i| i.modifiers.alt);
    if response.clicked() {
        action = if alt { RowAction::Hide } else { RowAction::Show };
    }
    if eye_response.clicked() || response.secondary_clicked() {
        action = RowAction::Hide;
    }
    if row.open.is_some() && ui.interact(fold, id.with("fold"), Sense::click()).clicked() {
        action = RowAction::Fold;
    }

    let ctx = ui.ctx();
    let hover = hover_t(ctx, id, over);
    let on_t = ctx.animate_bool_with_time(id.with("on"), row.rule == Some(Rule::Show), 0.12);
    let shown_t = ctx.animate_bool_with_time(id.with("shown"), row.shown, 0.14);
    let painter = ui.painter();
    let back = rect.shrink2(vec2(5.0, 1.0));
    painter.rect_filled(back, 2.0, pal.field.gamma_multiply(hover * 0.8));
    painter.rect_filled(back, 2.0, pal.accent.gamma_multiply(0.32 * on_t));
    painter.rect_filled(Rect::from_min_size(back.min, vec2(2.0, back.height())), 0.0, pal.accent.gamma_multiply(on_t));

    if let Some(open) = row.open {
        let open_t = ctx.animate_bool_with_time(id.with("open"), open, 0.12);
        widgets::paint_fold_triangle(painter, fold.center(), 6.0, open_t, pal.text_dim);
    }
    let here_t = ctx.animate_bool_with_time(id.with("here"), row.here, 0.16);
    let faded = pal.faded(0.35);
    let dim = (faded + (1.0 - faded) * shown_t).max(here_t);
    let icon_at = pos2(left + 21.0, rect.center().y);
    icon(painter, Rect::from_center_size(icon_at, Vec2::splat(14.0 - 2.5 * here_t)), dim);
    if here_t > 0.0 {
        // The same ring as on the map.
        painter.circle_stroke(icon_at, 9.2, Stroke::new(1.5f32, pal.text.gamma_multiply(here_t)));
    }
    let hidden = row.rule == Some(Rule::Hide);
    if row.inside {
        painter.circle_filled(pos2(left + 4.0, rect.bottom() - 4.0), 2.0, pal.accent);
    }
    let count = painter.layout_no_wrap(thousands(row.count as usize), font(11.0), pal.text_dim);
    let count_left = if over || hidden { eye.left() } else { rect.right() - PAD - count.size().x };
    let room = count_left - (left + 33.0) - 6.0;
    let label = shorten(painter, row.label, 12.5, room);
    let text = painter.text(pos2(left + 33.0, rect.center().y), Align2::LEFT_CENTER, label, font(12.5), pal.text.gamma_multiply(dim));
    if hidden {
        painter.line_segment([text.left_center() - vec2(2.0, 0.0), text.right_center() + vec2(2.0, 0.0)], Stroke::new(1.0f32, pal.warning));
    }
    if over || hidden {
        let color = if hidden { pal.warning } else { lerp_color(pal.text_dim, pal.text, eye_response.hovered() as u8 as f32) };
        icons::hidden(painter, center_of(eye, 13.0), color);
    } else {
        painter.galley(pos2(count_left, rect.center().y - count.size().y / 2.0), count, pal.text_dim.gamma_multiply(dim));
    }
    if over {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    let tip = if row.count > 0 { format!("{}: {}", row.label, super::samples(row.count as usize)) } else { row.label.to_owned() };
    let place = if row.here { "\nThe current sample is in here" } else { "" };
    eye_response.on_hover_text(if hidden { "Stop hiding these" } else { "Hide these" });
    response.on_hover_text(format!("{tip}{place}\nClick to show only these, {}+click to hide them", KEYS.alt));
    action
}
