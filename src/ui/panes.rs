//! The panels on either side of the map: how wide they are, and whether they're there at all.

use eframe::egui::{Context, CursorIcon, Id, Rect, Sense, Ui, emath::easing, pos2, vec2};
use serde::{Deserialize, Serialize};

use super::theme::{Palette, lerp_color};
use super::widgets::{self, hover_t};
use super::{App, BAND_MARGIN, icons, shortcut};
use crate::filter::Filter;

pub(super) const LEFT: usize = 0;
pub(super) const RIGHT: usize = 1;
/// To start with.
pub(super) const WIDTHS: [f32; 2] = [226.0, 236.0];
const NARROWEST: f32 = 200.0;
const WIDEST: f32 = 420.0;
/// Dragged to less than this, a panel closes.
const CLOSES: f32 = 120.0;
/// What the panels always leave for the map.
const MAP: f32 = 300.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Pane {
    pub open: bool,
    /// As the user set it. In a narrow window it may get less.
    pub width: f32,
}

impl Default for Pane {
    fn default() -> Self {
        Self { open: true, width: WIDTHS[LEFT] }
    }
}

pub(super) struct Split {
    pub sides: [Rect; 2],
    /// 0 to 1, for panels on their way in or out.
    pub shown: [f32; 2],
    pub map: Rect,
}

#[derive(Clone, Copy)]
pub(super) struct Grip {
    /// From the panel's edge to the pointer.
    offset: f32,
    /// How wide the panel was before, which it is again when it's opened after dragging it shut.
    width: f32,
}

/// Narrows the panels where they'd leave too little for the map, a wide one more than a narrow one.
fn fit(room: f32, wanted: [f32; 2], shown: [f32; 2]) -> [f32; 2] {
    let wanted = wanted.map(|w| w.clamp(NARROWEST, WIDEST));
    let sum = |values: [f32; 2]| values[0] * shown[0] + values[1] * shown[1];
    let over = (sum(wanted) - room).max(0.0);
    let spare = sum(wanted.map(|w| w - NARROWEST));
    let share = if spare > 0.0 { (over / spare).min(1.0) } else { 0.0 };
    wanted.map(|w| w - (w - NARROWEST) * share)
}

impl App {
    fn pane(&mut self, side: usize) -> &mut Pane {
        if side == LEFT { &mut self.prefs.sidebar } else { &mut self.prefs.list }
    }

    pub(super) fn toggle_pane(&mut self, side: usize) {
        let pane = self.pane(side);
        pane.open = !pane.open;
    }

    /// Divides the area above the deck. A panel that closes slides out of the window.
    pub(super) fn split(&mut self, ctx: &Context, area: Rect) -> Split {
        // Packs are dropped on the sidebar, so it's there for them.
        let open = [self.prefs.sidebar.open || self.files_over.1, self.prefs.list.open];
        let shown = [LEFT, RIGHT].map(|side| {
            ctx.animate_bool_with_time_and_easing(Id::unique("pane").with(side), open[side], 0.2, easing::cubic_in_out)
        });
        let widths = fit(area.width() - MAP - 2.0 * BAND_MARGIN, [self.prefs.sidebar.width, self.prefs.list.width], shown);
        let taken = [LEFT, RIGHT].map(|side| (widths[side] + BAND_MARGIN) * shown[side]);
        let map = Rect::from_min_max(pos2(area.left() + taken[LEFT], area.top()), pos2(area.right() - taken[RIGHT], area.bottom()));
        let sidebar = Rect::from_min_size(pos2(map.left() - BAND_MARGIN - widths[LEFT], area.top()), vec2(widths[LEFT], area.height()));
        let list = Rect::from_min_size(pos2(map.right() + BAND_MARGIN, area.top()), vec2(widths[RIGHT], area.height()));
        Split { sides: [sidebar, list], shown, map }
    }

    /// The gaps next to the map, which make the panels wider or narrower.
    pub(super) fn grips(&mut self, ui: &mut Ui, area: Rect, sides: [Rect; 2], pal: &Palette) {
        let ctx = ui.ctx().clone();
        for side in [LEFT, RIGHT] {
            let id = Id::unique("pane-grip").with(side);
            // Dragged shut, it can still be pulled open again until the button is let go.
            if !self.pane(side).open && !ctx.is_being_dragged(id) {
                continue;
            }
            let edge = if side == LEFT { sides[side].right() } else { sides[side].left() };
            let out = if side == LEFT { 1.0 } else { -1.0 };
            let gap = Rect::from_x_y_ranges(edge.min(edge + out * BAND_MARGIN)..=edge.max(edge + out * BAND_MARGIN), area.y_range());
            let response = ui.interact(gap.expand2(vec2(1.5, 0.0)), id, Sense::click_and_drag());
            if response.drag_started()
                && let Some(from) = ctx.input(|i| i.pointer.press_origin())
            {
                self.grip = Some(Grip { offset: from.x - edge, width: self.pane(side).width });
            }
            if response.dragged()
                && let (Some(grip), Some(pointer)) = (self.grip, response.interact_pointer_pos())
            {
                let to = pointer.x - grip.offset;
                let width = if side == LEFT { to - area.left() } else { area.right() - to };
                let other = if self.pane(1 - side).open { sides[1 - side].width() } else { 0.0 };
                let most = (area.width() - MAP - 2.0 * BAND_MARGIN - other).clamp(NARROWEST, WIDEST);
                *self.pane(side) = if width < CLOSES {
                    Pane { open: false, width: grip.width }
                } else {
                    Pane { open: true, width: width.clamp(NARROWEST, most) }
                };
            }
            if response.double_clicked() {
                self.pane(side).width = WIDTHS[side];
            }
            let active = response.hovered() || response.dragged();
            let t = hover_t(&ctx, id, active);
            let held = ctx.animate_bool_with_time(id.with("held"), response.dragged(), 0.1);
            if active {
                ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if t > 0.0 {
                let line = Rect::from_center_size(gap.center(), vec2(2.0, area.height() - 16.0));
                ui.painter().rect_filled(line, 1.0, lerp_color(pal.text_dim, pal.accent, held).gamma_multiply(t));
            }
            response.on_hover_text_at_pointer("Drag to resize, double-click to reset");
        }
    }

    /// Shows and hides a panel, from the top bar.
    pub(super) fn pane_button(&mut self, ui: &mut Ui, rect: Rect, side: usize, pal: &Palette) {
        let id = Id::unique("pane-button").with(side);
        let open = self.pane(side).open;
        let open_t = ui.ctx().animate_bool_with_time(id.with("open"), open, 0.2);
        let response = widgets::icon_button(ui, rect, id, false, pal, |painter, rect, color| {
            icons::side_panel(painter, rect, color, side == RIGHT, open_t);
        });
        let verb = if open { "Hide" } else { "Show" };
        let mut tip = match side {
            LEFT => shortcut(&format!("{verb} the filters and packs"), "["),
            _ => shortcut(&format!("{verb} the walk and favourites"), "]"),
        };
        // Results that are missing for no visible reason would be a puzzle. What's typed is in the bar.
        if side == LEFT && !open {
            let filtered = Filter { text: String::new(), ..self.filter.clone() }.is_active();
            let excluded = self.prefs.excluded.values().any(|on| *on);
            if filtered || excluded {
                let at = rect.right_top() + vec2(-5.0, 7.0);
                ui.painter().circle_filled(at, 4.5, pal.bar);
                ui.painter().circle_filled(at, 3.0, pal.accent);
                tip += if filtered { "\nFilters are on" } else { "\nSome packs are excluded" };
            }
        }
        if response.on_hover_text(tip).clicked() {
            self.toggle_pane(side);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_give_way_to_the_map() {
        assert_eq!(fit(900.0, WIDTHS, [1.0, 1.0]), WIDTHS);
        let [left, right] = fit(500.0, [400.0, 300.0], [1.0, 1.0]);
        assert!((left + right - 500.0).abs() < 0.01 && left > right && right > NARROWEST);
        assert_eq!(fit(500.0, [400.0, 300.0], [1.0, 0.0])[LEFT], 400.0, "a closed one takes no room");
        assert_eq!(fit(100.0, [5.0, 9000.0], [1.0, 1.0]), [NARROWEST; 2]);
    }
}
