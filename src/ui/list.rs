//! The list on the right: the walk or the favourites, to select from and take into a DAW.

use eframe::egui::{self, Align2, CursorIcon, Id, Rect, ScrollArea, Sense, Ui, Vec2, pos2, vec2};

use super::map::{PANEL_RADIUS, facts, shorten};
use super::theme::{Palette, kind_color, lerp_color};
use super::widgets::{self, font, hover_t, press_t};
use super::{App, Tab, command, describe, icons, paint_wave, samples};

const ROW: f32 = 42.0;
const FOOTER: f32 = 84.0;

impl App {
    pub(super) fn list(&mut self, ui: &mut Ui, panel: Rect, light: f32, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let painter = ui.painter().clone();
        painter.rect_filled(panel, PANEL_RADIUS, pal.panel);
        let tabs = Rect::from_min_size(panel.min + vec2(10.0, 9.0), vec2(panel.width() - 20.0, 22.0));
        let mut tab = self.tab as usize;
        if widgets::segmented(ui, tabs, Id::unique("list-tab"), &["Walk", "Favourites"], &mut tab, pal) {
            self.show_tab([Tab::Walk, Tab::Favourites][tab]);
        }

        let items = self.listed();
        let body = Rect::from_min_max(pos2(panel.left(), tabs.bottom() + 8.0), pos2(panel.right(), panel.bottom() - if items.is_empty() { 0.0 } else { FOOTER }));
        if items.is_empty() {
            let (icon, text): (fn(&egui::Painter, Rect, egui::Color32), _) = match self.tab {
                Tab::Walk => (icons::walk, "Pick a sample and press Nudge. Each press steps to a similar one and adds it here, ready for a drum rack. Enter adds the current sample."),
                Tab::Favourites => (|p, r, c| icons::heart(p, r, c, 0.0), "Press F to keep the current sample here."),
            };
            let center = body.center() - vec2(0.0, 20.0);
            icon(&painter, Rect::from_center_size(center - vec2(0.0, 40.0), Vec2::splat(26.0)), pal.text_dim);
            let galley = painter.layout(text.to_owned(), font(12.5), pal.text_dim, body.width() - 44.0);
            painter.galley(center - vec2(galley.size().x / 2.0, 12.0), galley, pal.text_dim);
            return;
        }

        let mut clicked = None;
        let mut dragged = None;
        let mut removed = None;
        let mut content = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("list"));
        content.spacing_mut().item_spacing = Vec2::ZERO;
        content.spacing_mut().scroll = egui::style::ScrollStyle::floating();
        let follow = self.tab == Tab::Walk && self.walk.last() == self.current.as_ref();
        let mut area = ScrollArea::vertical().id_salt(self.tab as u8).auto_shrink([false, false]).stick_to_bottom(follow);
        if let Some(row) = self.list_to.take() {
            // Just far enough to have the row in view.
            let top = row as f32 * ROW;
            let offset = self.list_offset.min(top).max(top + ROW - body.height());
            area = area.stick_to_bottom(false).vertical_scroll_offset(offset.max(0.0));
        }
        let shown = area.show_rows(&mut content, ROW, items.len(), |ui, range| {
            for i in range {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                let sample = &self.library.samples[items[i] as usize];
                let id = Id::unique("listed").with(items[i]);
                let response = ui.interact(rect, id, Sense::click_and_drag());
                let remove = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), Vec2::splat(20.0));
                let over = response.hovered() || ui.rect_contains_pointer(remove);
                let hover = hover_t(&ctx, id, over);
                let selected = ctx.animate_bool_with_time(id.with("selected"), self.selected.contains(&items[i]), 0.1);
                let current = self.current == Some(items[i]);
                let painter = ui.painter();
                let back = rect.shrink2(vec2(5.0, 1.0));
                painter.rect_filled(back, 3.0, pal.field.gamma_multiply(0.75 * hover));
                painter.rect_filled(back, 3.0, pal.accent.gamma_multiply(0.34 * selected));
                let color = kind_color(sample.kind(), light);
                if current {
                    painter.rect_filled(Rect::from_min_size(back.min, vec2(2.5, back.height())), 1.0, pal.text);
                }
                icons::kind(painter, Rect::from_center_size(pos2(rect.left() + 23.0, rect.center().y), Vec2::splat(17.0)), sample.kind(), color);
                let left = rect.left() + 40.0;
                let room = rect.right() - left - if over { 36.0 } else { 14.0 };
                let name = shorten(painter, &sample.name, 12.0, room);
                painter.text(pos2(left, rect.top() + 14.0), Align2::LEFT_CENTER, name, font(12.0), pal.text);
                let facts = facts(sample).into_iter().take(2).collect::<Vec<_>>().join("   ");
                let facts = painter.text(pos2(left, rect.top() + 29.0), Align2::LEFT_CENTER, facts, font(10.5), pal.text_dim);
                let wave = Rect::from_min_max(pos2(facts.right().max(left + 62.0) + 8.0, rect.top() + 23.0), pos2(left + room, rect.top() + 35.0));
                if wave.width() > 20.0 {
                    paint_wave(painter, wave, &sample.wave, |_, _| color.gamma_multiply(0.7 + 0.25 * light));
                }
                if over
                    && widgets::icon_button(ui, remove, id.with("remove"), false, pal, |p, r, c| icons::cross(p, r.shrink(3.5), c))
                        .on_hover_text("Take off the list")
                        .clicked()
                {
                    removed = Some(items[i]);
                }
                if response.clicked() {
                    clicked = Some(i);
                }
                if response.drag_started() {
                    dragged = Some(items[i]);
                }
                response.on_hover_text(describe(sample));
            }
        });
        self.list_offset = shown.state.clamped_offset().y;

        if let Some(i) = clicked {
            let modifiers = ctx.input(|i| i.modifiers);
            let from = self.select_from.filter(|from| *from < items.len()).unwrap_or(i);
            if modifiers.shift {
                let range = from.min(i)..=from.max(i);
                self.selected = items[range].iter().copied().collect();
            } else if modifiers.command {
                if !self.selected.remove(&items[i]) {
                    self.selected.insert(items[i]);
                }
                self.select_from = Some(i);
            } else {
                self.selected = [items[i]].into();
                self.select_from = Some(i);
                self.go_to(&ctx, items[i]);
            }
        }
        if let Some(sample) = dragged {
            // Dragging something that's selected takes the whole selection along.
            let files = if self.selected.contains(&sample) { self.chosen() } else { vec![sample] };
            self.drag_out(&files);
        }
        if let Some(sample) = removed {
            self.take_off(&ctx, &[sample].into());
        }
        self.list_footer(ui, Rect::from_min_max(pos2(panel.left(), body.bottom()), panel.max), pal);
    }

    fn list_footer(&mut self, ui: &mut Ui, area: Rect, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let chosen = self.chosen();
        if chosen.is_empty() {
            return;
        }
        let painter = ui.painter().clone();
        let handle = Rect::from_min_size(area.min + vec2(10.0, 8.0), vec2(area.width() - 20.0, 36.0));
        let id = Id::unique("drag-handle");
        let response = ui.interact(handle, id, Sense::click_and_drag());
        let hover = hover_t(&ctx, id, response.hovered());
        let press = press_t(&ctx, id, response.is_pointer_button_down_on());
        painter.rect_filled(handle.shrink(press), 2.0, lerp_color(pal.field, pal.field_hover, hover));
        let text = painter.layout_no_wrap(format!("Drag {} out", samples(chosen.len())), font(13.0), pal.text);
        let x = handle.center().x - (text.size().x + 22.0) / 2.0;
        // The icon lifts a little, as if it's about to be picked up.
        let icon = Rect::from_center_size(pos2(x + 7.0, handle.center().y - 1.5 * hover), Vec2::splat(14.0));
        icons::drag_out(&painter, icon, lerp_color(pal.text, pal.accent, hover));
        painter.galley(pos2(x + 22.0, handle.center().y - text.size().y / 2.0), text, pal.text);
        if response.hovered() {
            ctx.set_cursor_icon(CursorIcon::Grab);
        }
        if response.drag_started() {
            self.drag_out(&chosen);
        }
        response.on_hover_text("Drag onto a drum rack to put each sample on a pad of its own. Click samples above to take only some");

        let mut left = handle.left();
        let row = handle.bottom() + 6.0;
        let mut button = |ui: &mut Ui, name: &str, tip: String, paint: fn(&egui::Painter, Rect, egui::Color32)| {
            let rect = Rect::from_min_size(pos2(left, row), Vec2::splat(26.0));
            left += 30.0;
            widgets::icon_button(ui, rect, Id::unique("list-action").with(name), false, pal, paint).on_hover_text(tip).clicked()
        };
        let copy = button(ui, "copy", format!("Copy the files ({} copies what's selected)", command("C")), icons::copy);
        let save = button(ui, "save", "Save numbered copies to a folder…".into(), icons::save);
        let undo = self.tab == Tab::Walk && button(ui, "undo", format!("Undo the last change to the walk ({})", command("Z")), icons::undo);
        if copy {
            self.copy(&chosen);
        }
        if save {
            self.choose_export(&ctx);
        }
        if undo {
            self.undo_walk(&ctx);
        }
        if self.tab == Tab::Walk {
            let clear = Rect::from_min_size(pos2(handle.right() - 90.0, row), vec2(90.0, 26.0));
            if widgets::link(ui, clear, Id::unique("new-walk"), "Start a new walk", Align2::RIGHT_CENTER, pal).clicked() {
                self.remember_walk();
                self.walk.clear();
                self.selected.clear();
                self.select_from = None;
            }
        }
    }
}
