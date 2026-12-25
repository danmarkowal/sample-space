//! Everything that pops up: the axis and colour menus, the settings, and changing a sample's type.

use eframe::egui::{
    Align2, Area, Context, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense, Stroke, Ui, Vec2, emath::TSTransform, emath::easing,
    pos2, vec2,
};

use super::map::{Axis, ColorBy};
use super::theme::{Palette, ThemeType, kind_color};
use super::widgets::{self, font, hover_t};
use super::{App, icons, keys, popup_origin};
use crate::classify::taxonomy::Kind;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Menu {
    X,
    Y,
    Color,
    Settings,
    Kind,
    Search,
    Keys,
}

/// How the entries of the open menu are laid out, for the arrow keys.
#[derive(Clone, Copy, Default)]
pub(super) struct Grid {
    pub rows: usize,
    pub count: usize,
    pub selected: usize,
}

impl App {
    pub(super) fn toggle_menu(&mut self, menu: Menu, anchor: Rect) {
        self.menu = if self.menu == Some(menu) { None } else { Some(menu) };
        self.menu_anchor = anchor;
        self.menu_at = None;
    }

    /// The entry of a menu the arrow keys are on, and whether Enter was pressed there. The pointer
    /// and the keys move the same highlight.
    fn menu_cursor(&mut self, menu: Menu, grid: Grid) -> (Option<usize>, Option<usize>) {
        if self.menu != Some(menu) {
            return (None, None);
        }
        self.menu_grid = grid;
        let entered = std::mem::take(&mut self.menu_enter);
        (self.menu_at, self.menu_at.filter(|_| entered))
    }

    /// Moves the highlight of the open menu.
    pub(super) fn move_in_menu(&mut self, columns: isize, rows: isize) {
        let Grid { rows: height, count, selected } = self.menu_grid;
        let at = self.menu_at.unwrap_or(selected) as isize + columns * height as isize + rows;
        if (0..count as isize).contains(&at) {
            self.menu_at = Some(at as usize);
        } else {
            self.menu_at.get_or_insert(selected);
        }
    }

    pub(super) fn menus(&mut self, ctx: &Context, light: f32, pal: &Palette) {
        let axes: Vec<Axis> = Axis::all().collect();
        let labels: Vec<&str> = axes.iter().map(|a| a.label()).collect();
        for (menu, name, value) in [(Menu::X, "x-menu", self.prefs.x), (Menu::Y, "y-menu", self.prefs.y)] {
            let selected = axes.iter().position(|a| *a == value).unwrap_or(0);
            if let Some(picked) = self.choices(ctx, menu, name, &labels, selected, pal) {
                match menu {
                    Menu::X => self.prefs.x = axes[picked],
                    _ => self.prefs.y = axes[picked],
                }
                self.map.fit();
            }
        }
        let colors: Vec<ColorBy> = ColorBy::all().collect();
        let labels: Vec<&str> = colors.iter().map(|c| c.label()).collect();
        let selected = colors.iter().position(|c| *c == self.prefs.color).unwrap_or(0);
        if let Some(picked) = self.choices(ctx, Menu::Color, "color-menu", &labels, selected, pal) {
            self.prefs.color = colors[picked];
        }
        self.kind_menu(ctx, light, pal);
        self.settings(ctx, pal);
        self.search_menu(ctx, pal);
        self.key_list(ctx, pal);
    }

    /// A menu in two columns, with a highlight that glides to whatever is under the pointer.
    fn choices(&mut self, ctx: &Context, menu: Menu, name: &str, labels: &[&str], selected: usize, pal: &Palette) -> Option<usize> {
        const CELL: Vec2 = vec2(116.0, 25.0);
        const PAD: f32 = 5.0;
        let id = Id::unique(name);
        let t = ctx.animate_bool_with_time_and_easing(id, self.menu == Some(menu), 0.14, easing::cubic_out);
        if t <= 0.0 {
            return None;
        }
        let rows = labels.len().div_ceil(2);
        let size = vec2(2.0 * CELL.x, rows as f32 * CELL.y) + Vec2::splat(2.0 * PAD);
        // While it fades out another menu may have taken over the anchor.
        let anchor_id = id.with("anchor");
        if self.menu == Some(menu) {
            ctx.data_mut(|d| d.insert_temp(anchor_id, self.menu_anchor));
        }
        let anchor: Rect = ctx.data(|d| d.get_temp(anchor_id)).unwrap_or(self.menu_anchor);
        let position = pos2(anchor.left(), anchor.bottom() + 4.0 - (1.0 - t) * 6.0);
        let (at, mut picked) = self.menu_cursor(menu, Grid { rows, count: labels.len(), selected });
        let mut pointed = None;
        let popup = popup(ctx, id, position, size, popup_origin(anchor), t, pal, |ui, rect| {
            let place = |i: usize| (i / rows, i % rows);
            let cell = |x: f32, y: f32| Rect::from_min_size(rect.min + Vec2::splat(PAD) + vec2(x * CELL.x, y * CELL.y), CELL).shrink(1.0);
            let mut hovered = None;
            for i in 0..labels.len() {
                let (x, y) = place(i);
                let response = ui.interact(cell(x as f32, y as f32), id.with(i), Sense::click());
                if response.hovered() {
                    hovered = Some(i);
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if response.clicked() {
                    picked = Some(i);
                }
            }
            let moving = ui.input(|i| i.pointer.is_moving());
            pointed = hovered.filter(|_| moving);
            let hovered = pointed.or(at).or(hovered);
            let (x, y) = place(hovered.unwrap_or(selected));
            let x = ui.ctx().animate_value_with_time(id.with("x"), x as f32, 0.08);
            let y = ui.ctx().animate_value_with_time(id.with("y"), y as f32, 0.08);
            let on = ui.ctx().animate_bool_with_time(id.with("on"), hovered.is_some_and(|h| h != selected), 0.1);
            let painter = ui.painter();
            painter.rect_filled(cell(x, y), 2.0, pal.field.gamma_multiply(on));
            let (sx, sy) = place(selected);
            painter.rect_filled(cell(sx as f32, sy as f32), 2.0, pal.accent);
            for (i, label) in labels.iter().enumerate() {
                let (x, y) = place(i);
                let color = if i == selected { pal.on_accent } else { pal.text };
                painter.text(cell(x as f32, y as f32).left_center() + vec2(9.0, 0.0), Align2::LEFT_CENTER, *label, font(13.0), color);
            }
        });
        if self.menu == Some(menu) && pointed.is_some() {
            self.menu_at = pointed;
        }
        if picked.is_some() {
            self.menu = None;
        }
        self.close_outside(ctx, menu, popup);
        picked
    }

    pub(super) fn close_outside(&mut self, ctx: &Context, menu: Menu, popup: Rect) {
        if self.menu != Some(menu) {
            return;
        }
        let outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|p| !popup.contains(p) && !self.menu_anchor.expand(4.0).contains(p))
        });
        if outside {
            self.menu = None;
            self.map.ignore_current_press();
        }
    }

    /// For when a sample was taken for something it isn't.
    fn kind_menu(&mut self, ctx: &Context, light: f32, pal: &Palette) {
        const CELL: Vec2 = vec2(146.0, 25.0);
        const COLUMNS: usize = 5;
        const PAD: f32 = 6.0;
        let id = Id::unique("kind-menu");
        let open = self.menu == Some(Menu::Kind) && self.current.is_some();
        let t = ctx.animate_bool_with_time_and_easing(id, open, 0.14, easing::cubic_out);
        let Some(current) = self.current.filter(|_| t > 0.0) else {
            return;
        };
        let sample = &self.library.samples[current as usize];
        let (kind, overridden) = (sample.kind(), sample.marks.kind.is_some());
        let rows = Kind::COUNT.div_ceil(COLUMNS);
        let size = vec2(COLUMNS as f32 * CELL.x, rows as f32 * CELL.y + 26.0) + Vec2::splat(2.0 * PAD);
        let anchor = self.menu_anchor;
        let position = pos2(anchor.left(), anchor.top() - 8.0 - size.y + (1.0 - t) * 6.0);
        let (at, entered) = self.menu_cursor(Menu::Kind, Grid { rows, count: Kind::COUNT, selected: kind.index() });
        let mut picked = entered.map(|i| Some(Kind::ALL[i]));
        let popup = popup(ctx, id, position, size, anchor.center_top(), t, pal, |ui, rect| {
            for (i, &option) in Kind::ALL.iter().enumerate() {
                let corner = rect.min + Vec2::splat(PAD) + vec2((i / rows) as f32 * CELL.x, (i % rows) as f32 * CELL.y);
                let cell = Rect::from_min_size(corner, CELL).shrink(1.0);
                let response = ui.interact(cell, id.with(i), Sense::click());
                let hover = hover_t(ui.ctx(), response.id, response.hovered() || at == Some(i));
                let on = option == kind;
                let painter = ui.painter();
                painter.rect_filled(cell, 2.0, if on { pal.accent } else { pal.field.gamma_multiply(hover) });
                let x = cell.left() + 6.0 + option.depth() as f32 * 9.0;
                let icon = Rect::from_center_size(pos2(x + 7.0, cell.center().y), Vec2::splat(14.0));
                icons::kind(painter, icon, option, if on { pal.on_accent } else { kind_color(option, light) });
                painter.text(pos2(x + 20.0, cell.center().y), Align2::LEFT_CENTER, option.label(), font(12.5), if on { pal.on_accent } else { pal.text });
                if response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if response.clicked() {
                    picked = Some(Some(option));
                }
            }
            let footer = Rect::from_min_max(pos2(rect.left() + 14.0, rect.bottom() - 28.0), rect.max - vec2(14.0, 4.0));
            if overridden {
                if widgets::link(ui, footer, id.with("reset"), "Go back to the detected type", Align2::LEFT_CENTER, pal).clicked() {
                    picked = Some(None);
                }
            } else {
                ui.painter().text(footer.left_center(), Align2::LEFT_CENTER, "Pick the right type for this sample", font(12.0), pal.text_dim);
            }
        });
        if let Some(kind) = picked {
            self.library.samples[current as usize].marks.kind = kind;
            self.save_marks(current);
            self.library.refresh();
            self.menu = None;
        }
        self.close_outside(ctx, Menu::Kind, popup);
    }

    fn settings(&mut self, ctx: &Context, pal: &Palette) {
        const COLUMN: f32 = 196.0;
        const GUTTER: f32 = 24.0;
        const ROW: f32 = 29.0;
        let id = Id::unique("settings-menu");
        let t = ctx.animate_bool_with_time_and_easing(id, self.menu == Some(Menu::Settings), 0.16, easing::cubic_out);
        if t <= 0.0 {
            return;
        }
        let anchor_id = id.with("anchor");
        if self.menu == Some(Menu::Settings) {
            ctx.data_mut(|d| d.insert_temp(anchor_id, self.menu_anchor));
        }
        let anchor: Rect = ctx.data(|d| d.get_temp(anchor_id)).unwrap_or(self.menu_anchor);
        let size = vec2(2.0 * COLUMN + GUTTER + 24.0, 8.0 + 3.0 * ROW + 4.0 + 36.0);
        let position = pos2(anchor.right() + 4.0 - size.x, anchor.bottom() + 12.0 - (1.0 - t) * 6.0);
        let mut keys = false;
        let popup = popup(ctx, id, position, size, popup_origin(anchor), t, pal, |ui, rect| {
            let cell = |column: usize, row: usize| {
                Rect::from_min_size(rect.min + vec2(12.0 + column as f32 * (COLUMN + GUTTER), 8.0 + row as f32 * ROW), vec2(COLUMN, 28.0))
            };
            let line = Stroke::new(1.0f32, pal.popup_border);
            let painter = ui.painter().clone();
            let split = cell(0, 3).top() + 4.0;
            let x = cell(1, 0).left() - GUTTER / 2.0;
            painter.line_segment([pos2(x, rect.top() + 12.0), pos2(x, split - 8.0)], line);
            painter.line_segment([pos2(rect.left() + 12.0, split), pos2(rect.right() - 12.0, split)], line);

            let row = cell(0, 0);
            painter.text(row.left_center(), Align2::LEFT_CENTER, "Theme", font(13.0), pal.text);
            let toggle = Rect::from_min_size(pos2(row.right() - 110.0, row.center().y - 11.0), vec2(110.0, 22.0));
            let mut theme = (self.prefs.theme == ThemeType::Light) as usize;
            if widgets::segmented(ui, toggle, Id::unique("theme-toggle"), &["Dark", "Light"], &mut theme, pal) {
                self.prefs.theme = if theme == 0 { ThemeType::Dark } else { ThemeType::Light };
            }

            let row = cell(0, 1);
            painter.text(row.left_center(), Align2::LEFT_CENTER, "Volume", font(13.0), pal.text);
            let slider = Rect::from_min_size(pos2(row.right() - 110.0, row.center().y - 10.0), vec2(110.0, 20.0));
            // Louder in even steps to the ear.
            let mut level = self.prefs.volume.sqrt();
            let text = format!("{:.0}%", level * 100.0);
            let (_, changed) = widgets::slider(ui, slider, Id::unique("volume"), &mut level, 0.9, &text, pal);
            if changed {
                self.prefs.volume = level * level;
                self.player.set_volume(self.prefs.volume);
            }

            let p = &mut self.prefs;
            check_row(ui, cell(0, 2), "even-loudness", "Even out loudness", "Play every sample about equally loud. The files aren't changed", &mut p.even_loudness, pal);
            check_row(ui, cell(1, 0), "play-on-hover", "Play on hover", "Play samples as the pointer passes over them, without clicking", &mut p.play_on_hover, pal);
            check_row(ui, cell(1, 1), "show-hints", "Show hints", "Show what you can do at the bottom of the map", &mut p.show_hints, pal);
            check_row(ui, cell(1, 2), "show-duplicates", "Show duplicates", "Show every copy of a sound that's in several packs", &mut p.show_duplicates, pal);

            let link = Rect::from_min_size(pos2(rect.left() + 12.0, split + 6.0), vec2(150.0, 24.0));
            keys = widgets::link(ui, link, Id::unique("show-keys"), "Keyboard shortcuts (?)", Align2::LEFT_CENTER, pal).clicked();
        });
        self.close_outside(ctx, Menu::Settings, popup);
        if keys {
            self.toggle_menu(Menu::Keys, Rect::NOTHING);
        }
    }

    /// Everything the keyboard does.
    fn key_list(&mut self, ctx: &Context, pal: &Palette) {
        const ROW: f32 = 24.0;
        let id = Id::unique("keys-menu");
        let t = ctx.animate_bool_with_time_and_easing(id, self.menu == Some(Menu::Keys), 0.16, easing::cubic_out);
        if t <= 0.0 {
            return;
        }
        let columns = keys::list();
        let rows = columns.iter().map(|groups| groups.iter().map(|(_, keys)| keys.len() + 1).sum::<usize>() as f32 * ROW + (groups.len() - 1) as f32 * 10.0);
        let width = 316.0;
        let size = vec2(columns.len() as f32 * width + 24.0, rows.fold(0.0, f32::max) + 24.0);
        let screen = ctx.content_rect();
        let position = screen.center() - size / 2.0 - vec2(0.0, (1.0 - t) * 6.0);
        let popup = popup(ctx, id, position, size, screen.center(), t, pal, |ui, rect| {
            let painter = ui.painter();
            for (c, groups) in columns.iter().enumerate() {
                let left = rect.left() + 20.0 + c as f32 * width;
                let mut y = rect.top() + 12.0 + ROW / 2.0;
                for (title, keys) in groups.iter() {
                    painter.text(pos2(left, y), Align2::LEFT_CENTER, title, font(14.0), pal.text);
                    y += ROW;
                    for (key, what) in keys.iter() {
                        let galley = painter.layout_no_wrap(key.clone(), font(12.0), pal.text);
                        let cap = Rect::from_min_size(pos2(left, y - 9.0), vec2(galley.size().x + 12.0, 18.0));
                        painter.rect_filled(cap, 3.0, pal.field);
                        painter.galley(pos2(left + 6.0, y - galley.size().y / 2.0), galley, pal.text);
                        painter.text(pos2(left + 118.0, y), Align2::LEFT_CENTER, what, font(12.5), pal.text_dim);
                        y += ROW;
                    }
                    y += 10.0;
                }
            }
        });
        self.close_outside(ctx, Menu::Keys, popup);
    }
}

/// Shows a popup that fades, slides and grows out of `origin` while `t` goes from 0 to 1.
#[allow(clippy::too_many_arguments)]
pub(super) fn popup(
    ctx: &Context,
    id: Id,
    position: Pos2,
    size: Vec2,
    origin: Pos2,
    t: f32,
    pal: &Palette,
    contents: impl FnOnce(&mut Ui, Rect),
) -> Rect {
    let area = id.with("area");
    let scale = 0.94 + 0.06 * t;
    ctx.set_transform_layer(LayerId::new(Order::Foreground, area), TSTransform::new(origin.to_vec2() * (1.0 - scale), scale));
    Area::new(area)
        .order(Order::Foreground)
        .fixed_pos(position)
        .constrain(false)
        .interactable(t > 0.5)
        .show(ctx, |ui| {
            ui.set_opacity(t);
            let (rect, _) = ui.allocate_exact_size(size, Sense::click_and_drag());
            widgets::popup_frame(ui.painter(), rect, pal);
            contents(ui, rect);
        })
        .response
        .rect
}

/// A label with a check box on the right. Clicking the label toggles it too.
fn check_row(ui: &mut Ui, row: Rect, id: &str, label: &str, tooltip: &str, checked: &mut bool, pal: &Palette) {
    let id = Id::unique(id);
    let label_rect = Rect::from_min_size(row.min, vec2(row.width() - 30.0, row.height()));
    ui.painter().text(row.left_center(), Align2::LEFT_CENTER, label, font(13.0), pal.text);
    let response = ui.interact(label_rect, id.with("label"), Sense::click()).on_hover_text(tooltip);
    if response.clicked() {
        *checked = !*checked;
    }
    let check = Rect::from_center_size(pos2(row.right() - 9.0, row.center().y), Vec2::splat(18.0));
    widgets::checkbox(ui, check, id, checked, response.hovered(), pal).on_hover_text(tooltip);
}
