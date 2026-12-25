//! Small custom-painted, animated controls in a flat, blocky style.

use std::f32::consts::{PI, TAU};

use eframe::egui::{
    Align2, Color32, Context, CursorIcon, FontId, Id, Painter, Pos2, Rect, Response, Sense,
    Shadow, Shape, Stroke, StrokeKind, Ui, Vec2, emath::easing, pos2, vec2,
};

use super::theme::{Palette, lerp_color};

pub(crate) const HOVER_TIME: f32 = 0.10;
pub(crate) const PRESS_TIME: f32 = 0.06;

pub(crate) fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub(crate) fn hover_t(ctx: &Context, id: Id, hovered: bool) -> f32 {
    ctx.animate_bool_with_time(id.with("hover"), hovered, HOVER_TIME)
}

pub(crate) fn press_t(ctx: &Context, id: Id, pressed: bool) -> f32 {
    ctx.animate_bool_with_time(id.with("press"), pressed, PRESS_TIME)
}

/// A square check box. The box pops when toggled and the tick is drawn in stroke by stroke.
/// `highlight` lights the box up as if hovered, for when its label is hovered.
pub(crate) fn checkbox(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    checked: &mut bool,
    highlight: bool,
    pal: &Palette,
) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    if response.clicked() {
        *checked = !*checked;
    }
    paint_checkbox(ui, rect, &response, Some(*checked), highlight, pal);
    response
}

/// The box itself, for a `response` that can cover more than that. A `checked` of `None` means some
/// of what it's for is, and some isn't.
pub(crate) fn paint_checkbox(ui: &Ui, rect: Rect, response: &Response, checked: Option<bool>, highlight: bool, pal: &Palette) {
    let id = response.id;
    let ctx = ui.ctx();
    let fill_t = ctx.animate_bool_with_time_and_easing(id.with("fill"), checked != Some(false), 0.16, easing::cubic_out);
    let tick_t = ctx.animate_bool_with_time_and_easing(id.with("tick"), checked == Some(true), 0.24, easing::cubic_in_out);
    let dash_t = ctx.animate_bool_with_time_and_easing(id.with("dash"), checked.is_none(), 0.16, easing::cubic_out);
    let hover = hover_t(ctx, id, response.hovered() || highlight);
    let press = press_t(ctx, id, response.is_pointer_button_down_on());

    let pop = (fill_t * PI).sin() * 0.12;
    let scale = 1.0 - 0.12 * press + pop;
    let rect = Rect::from_center_size(rect.center(), rect.size() * scale);
    let off = lerp_color(pal.field, pal.field_hover, hover);
    let on = lerp_color(pal.accent, pal.accent_hover, hover);
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, lerp_color(off, on, fill_t));

    if tick_t > 0.0 {
        let at = |x: f32, y: f32| rect.min + vec2(x, y) * rect.size();
        let tick = [at(0.24, 0.53), at(0.42, 0.71), at(0.77, 0.31)];
        let points = partial_polyline(&tick, tick_t);
        if points.len() >= 2 {
            painter.add(Shape::line(points, Stroke::new(rect.width() * 0.12, pal.check)));
        }
    }
    if dash_t > 0.0 {
        let half = vec2(rect.width() * 0.26 * dash_t, 0.0);
        painter.line_segment([rect.center() - half, rect.center() + half], Stroke::new(rect.width() * 0.13, pal.check));
    }
}

/// The first `t` (0..1) of a polyline, by length.
fn partial_polyline(points: &[Pos2], t: f32) -> Vec<Pos2> {
    let total: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut remaining = total * t.clamp(0.0, 1.0);
    let mut out = vec![points[0]];
    for w in points.windows(2) {
        let length = w[0].distance(w[1]);
        if remaining >= length {
            out.push(w[1]);
            remaining -= length;
        } else {
            if remaining > 0.0 {
                out.push(w[0] + (w[1] - w[0]) * (remaining / length));
            }
            break;
        }
    }
    out
}

/// The settings button. The gear turns by one tooth when the menu opens.
pub(crate) fn gear_button(ui: &mut Ui, rect: Rect, id: Id, open: bool, pal: &Palette) -> Response {
    let response = ui.interact(rect.expand(4.0), id, Sense::click());
    let ctx = ui.ctx();
    let hover = hover_t(ctx, id, response.hovered());
    let press = press_t(ctx, id, response.is_pointer_button_down_on());
    let open_t = ctx.animate_bool_with_time_and_easing(id.with("open"), open, 0.32, easing::cubic_out);

    let teeth = 8;
    let angle = open_t * TAU / teeth as f32 + hover * 0.12;
    let color = lerp_color(lerp_color(pal.text, pal.text_dim, 0.15 * (1.0 - hover)), pal.accent, open_t);
    let radius = rect.width() * 0.5 * (1.0 - 0.1 * press);
    paint_gear(ui.painter(), rect.center(), radius, angle, teeth, color, pal.bar);
    response
}

fn paint_gear(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    angle: f32,
    teeth: usize,
    color: Color32,
    hole: Color32,
) {
    let body = radius * 0.72;
    let root = body * 0.9;
    let half_tip = radius * 0.17;
    let half_root = radius * 0.24;
    for i in 0..teeth {
        let direction = Vec2::angled(angle + i as f32 * TAU / teeth as f32);
        let across = direction.rot90();
        let points = vec![
            center + direction * root - across * half_root,
            center + direction * radius - across * half_tip,
            center + direction * radius + across * half_tip,
            center + direction * root + across * half_root,
        ];
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    }
    painter.circle_filled(center, body, color);
    painter.circle_filled(center, radius * 0.3, hole);
}

/// A flat push button with a text label. It stands out while `on`, when it's what to do next.
pub(crate) fn main_button(ui: &mut Ui, rect: Rect, id: Id, label: &str, on: bool, pal: &Palette) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let ctx = ui.ctx();
    let hover = hover_t(ctx, id, response.hovered());
    let press = press_t(ctx, id, response.is_pointer_button_down_on());
    let on_t = ctx.animate_bool_with_time(id.with("on"), on, 0.16);
    let field = rect.shrink(press);
    let fill = lerp_color(lerp_color(pal.field, pal.field_hover, hover), lerp_color(pal.accent, pal.accent_hover, hover), on_t);
    let painter = ui.painter();
    painter.rect_filled(field, 2.0, fill);
    painter.text(field.center(), Align2::CENTER_CENTER, label, font(13.0), lerp_color(pal.text, pal.on_accent, on_t));
    response
}

/// A horizontal slider in the style of the value fields: the filled part shows `value` (0 to 1),
/// with `text` on top. Press or drag to set it, scroll to nudge it, double-click to put it back to
/// `default`. Returns the response and whether the value changed.
pub(crate) fn slider(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    value: &mut f32,
    default: f32,
    text: &str,
    pal: &Palette,
) -> (Response, bool) {
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let ctx = ui.ctx().clone();
    let active = response.hovered() || response.dragged();
    let hover = hover_t(&ctx, id, active);
    let before = *value;
    if response.double_clicked() {
        *value = default;
    } else if (response.is_pointer_button_down_on() || response.dragged())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        *value = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    } else if response.hovered() {
        let scroll = ctx.input(|i| i.smooth_scroll_delta.y + i.smooth_scroll_delta.x);
        *value = (*value + scroll * 0.002).clamp(0.0, 1.0);
    }
    if active {
        ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, lerp_color(pal.field, pal.field_hover, hover));
    let split = rect.left() + rect.width() * value.clamp(0.0, 1.0);
    let filled = Rect::from_min_max(rect.min, pos2(split, rect.bottom()));
    let rest = Rect::from_min_max(pos2(split, rect.top()), rect.max);
    painter.rect_filled(filled, 0.0, lerp_color(pal.accent, pal.accent_hover, hover));
    // The text changes colour where the fill ends.
    let clip = painter.clip_rect();
    for (part, color) in [(filled, pal.on_accent), (rest, pal.text)] {
        painter
            .with_clip_rect(part.intersect(clip))
            .text(rect.center(), Align2::CENTER_CENTER, text, font(12.0), color);
    }
    (response, *value != before)
}

/// The triangle of a fold button: pointing down while the thing it folds is open (`open_t` 1),
/// right while it's folded away (`open_t` 0).
pub(crate) fn paint_fold_triangle(painter: &Painter, center: Pos2, size: f32, open_t: f32, color: Color32) {
    let direction = Vec2::angled(open_t * PI / 2.0);
    let across = direction.rot90();
    // Centred on its centroid, so it turns in place.
    let tip = center + direction * size * 0.58;
    let back = center - direction * size * 0.29;
    let points = vec![tip, back + across * size * 0.5, back - across * size * 0.5];
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// A row of options with a highlight that slides to the selected one.
pub(crate) fn segmented(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    options: &[&str],
    selected: &mut usize,
    pal: &Palette,
) -> bool {
    let ctx = ui.ctx().clone();
    let width = rect.width() / options.len() as f32;
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 2.0, pal.field);

    let mut changed = false;
    let mut hovered = None;
    for (index, _) in options.iter().enumerate() {
        let segment = Rect::from_min_size(rect.min + vec2(width * index as f32, 0.0), vec2(width, rect.height()));
        let response = ui.interact(segment, id.with(index), Sense::click());
        if response.hovered() {
            hovered = Some(index);
        }
        if response.clicked() && *selected != index {
            *selected = index;
            changed = true;
        }
    }

    let position = ctx.animate_value_with_time(id.with("knob"), *selected as f32, 0.16);
    let knob = Rect::from_min_size(rect.min + vec2(width * position, 0.0), vec2(width, rect.height())).shrink(2.0);
    painter.rect_filled(knob, 2.0, pal.accent);

    for (index, label) in options.iter().enumerate() {
        let segment = Rect::from_min_size(rect.min + vec2(width * index as f32, 0.0), vec2(width, rect.height()));
        let on = 1.0 - (position - index as f32).abs().min(1.0);
        let hover = hover_t(&ctx, id.with(index), hovered == Some(index) && *selected != index);
        let idle = lerp_color(pal.text_dim, pal.text, hover);
        painter.text(segment.center(), Align2::CENTER_CENTER, *label, font(12.0), lerp_color(idle, pal.on_accent, on));
    }
    changed
}

/// Background, border and soft shadow of a popup.
pub(crate) fn popup_frame(painter: &Painter, rect: Rect, pal: &Palette) {
    let shadow = Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: pal.shadow,
    };
    painter.add(shadow.as_shape(rect, 4));
    painter.rect_filled(rect, 4.0, pal.popup);
    painter.rect_stroke(rect, 4.0, Stroke::new(1.0f32, pal.popup_border), StrokeKind::Inside);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Info,
    Success,
    Warning,
}

struct Toast {
    text: String,
    tone: Tone,
    shown_at: f64,
}

/// One short message at a time, at the bottom of the map.
#[derive(Default)]
pub(crate) struct Toasts {
    current: Option<Toast>,
}

impl Toasts {
    pub fn show(&mut self, ctx: &Context, text: impl Into<String>, tone: Tone) {
        self.current = Some(Toast {
            text: text.into(),
            tone,
            shown_at: ctx.input(|i| i.time),
        });
    }

    pub fn is_visible(&self) -> bool {
        self.current.is_some()
    }

    pub fn paint(&mut self, ui: &Ui, area: Rect, pal: &Palette) {
        let Some(toast) = &self.current else {
            return;
        };
        let now = ui.input(|i| i.time);
        let life = if toast.tone == Tone::Warning { 3.2 } else { 2.2 };
        let age = (now - toast.shown_at) as f32;
        if age >= life {
            self.current = None;
            return;
        }
        let appear = easing::cubic_out((age / 0.18).min(1.0));
        let vanish = ((life - age) / 0.35).min(1.0);
        let alpha = appear.min(vanish);

        let painter = ui.painter().clone();
        let galley = painter.layout_no_wrap(toast.text.clone(), font(12.0), pal.text);
        let dot = 6.0;
        let size = galley.size() + vec2(24.0 + dot + 8.0, 12.0);
        let center = pos2(area.center().x, area.bottom() - 12.0 - size.y / 2.0 + (1.0 - appear) * 6.0);
        let rect = Rect::from_center_size(center, size);

        let mut faded = painter.clone();
        faded.set_opacity(alpha);
        popup_frame(&faded, rect, pal);
        let dot_color = match toast.tone {
            Tone::Info => pal.text_dim,
            Tone::Success => pal.accent,
            Tone::Warning => pal.warning,
        };
        faded.circle_filled(pos2(rect.left() + 12.0 + dot / 2.0, rect.center().y), dot / 2.0, dot_color);
        faded.galley(
            pos2(rect.left() + 12.0 + dot + 8.0, rect.center().y - galley.size().y / 2.0),
            galley,
            pal.text,
        );
        ui.ctx().request_repaint();
    }
}

/// A square button with an icon. `on` keeps it lit.
pub(crate) fn icon_button(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    on: bool,
    pal: &Palette,
    paint: impl FnOnce(&Painter, Rect, Color32),
) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let hover = hover_t(ui.ctx(), id, response.hovered());
    let press = press_t(ui.ctx(), id, response.is_pointer_button_down_on());
    let on_t = ui.ctx().animate_bool_with_time(id.with("on"), on, 0.12);
    let painter = ui.painter();
    painter.rect_filled(rect.shrink(press), 2.0, pal.field_hover.gamma_multiply(hover * 0.8));
    let idle = lerp_color(pal.text_dim, pal.text, hover);
    let size = rect.size().min_elem().min(16.0) * (1.0 - 0.08 * press);
    paint(painter, Rect::from_center_size(rect.center(), Vec2::splat(size)), lerp_color(idle, pal.accent, on_t));
    response
}

/// Text that acts like a link.
pub(crate) fn link(ui: &mut Ui, rect: Rect, id: Id, label: &str, align: Align2, pal: &Palette) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let hover = hover_t(ui.ctx(), id, response.hovered());
    let press = press_t(ui.ctx(), id, response.is_pointer_button_down_on());
    let at = align.pos_in_rect(&rect) + vec2(press, 0.0);
    ui.painter().text(at, align, label, font(12.0), lerp_color(pal.text_dim, pal.accent, hover));
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

/// A field that opens a menu. The menu itself is up to the caller.
pub(crate) fn menu_field(ui: &mut Ui, rect: Rect, id: Id, text: &str, open: bool, pal: &Palette) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let ctx = ui.ctx();
    let hover = hover_t(ctx, id, response.hovered() || open);
    let press = press_t(ctx, id, response.is_pointer_button_down_on());
    let open_t = ctx.animate_bool_with_time_and_easing(id.with("open"), open, 0.16, easing::cubic_out);
    let field = rect.shrink(press);
    let painter = ui.painter();
    painter.rect_filled(field, 0.0, lerp_color(pal.field, pal.field_hover, hover));
    let clipped = painter.with_clip_rect(field.intersect(painter.clip_rect()));
    clipped.text(field.left_center() + vec2(9.0, 0.0), Align2::LEFT_CENTER, text, font(13.0), pal.text);
    let color = lerp_color(pal.text_dim, pal.text, hover);
    paint_fold_triangle(painter, field.right_center() - vec2(11.0, 0.0), 6.5, 1.0 - 2.0 * open_t, color);
    response
}

/// Two handles on a histogram. `low` and `high` go from 0 to 1. Returns whether they changed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn range_slider(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    low: &mut f32,
    high: &mut f32,
    histogram: &[f32],
    pal: &Palette,
) -> (Response, bool) {
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let ctx = ui.ctx().clone();
    let hover = hover_t(&ctx, id, response.hovered() || response.dragged());
    let before = (*low, *high);
    let grabbed = id.with("grabbed");
    if response.double_clicked() {
        (*low, *high) = (0.0, 1.0);
    } else if (response.is_pointer_button_down_on() || response.dragged())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let at = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        let pressed = ctx.input(|i| i.pointer.any_pressed());
        // The handle that's closer when the press starts is the one that moves.
        let upper = if pressed {
            let upper = (at - *high).abs() < (at - *low).abs() || ((*high - *low).abs() < 1e-3 && at > *high);
            ctx.data_mut(|d| d.insert_temp(grabbed, upper));
            upper
        } else {
            ctx.data(|d| d.get_temp(grabbed)).unwrap_or(true)
        };
        if upper {
            *high = at.max(*low + 0.02).min(1.0);
        } else {
            *low = at.min(*high - 0.02).max(0.0);
        }
    }
    if response.hovered() || response.dragged() {
        ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, lerp_color(pal.field, pal.field_hover, hover * 0.5));
    let narrowed = ctx.animate_bool_with_time(id.with("narrowed"), *low > 0.0 || *high < 1.0, 0.12);
    let inside = lerp_color(pal.text_dim, pal.accent, narrowed);
    let step = rect.width() / histogram.len().max(1) as f32;
    for (i, level) in histogram.iter().enumerate() {
        let middle = (i as f32 + 0.5) / histogram.len() as f32;
        let selected = middle >= *low && middle <= *high;
        let x = rect.left() + i as f32 * step;
        let bar = Rect::from_min_max(pos2(x, rect.bottom() - (rect.height() - 3.0) * level), pos2(x + step - 1.0, rect.bottom()));
        painter.rect_filled(bar, 0.0, if selected { inside } else { pal.text_dim.gamma_multiply(0.35) });
    }
    for edge in [*low, *high] {
        let x = rect.left() + rect.width() * edge;
        let handle = Rect::from_center_size(pos2(x.clamp(rect.left() + 1.0, rect.right() - 1.0), rect.center().y), vec2(2.0, rect.height()));
        painter.rect_filled(handle, 0.0, lerp_color(pal.text, pal.accent_hover, narrowed));
    }
    (response, (*low, *high) != before)
}
