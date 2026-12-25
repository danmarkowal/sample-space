//! The packs in the sidebar: choose which ones the samples come from, add some, or take them out.

use std::path::PathBuf;

use eframe::egui::{self, Align2, CursorIcon, Id, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2};

use super::map::{pack_name, shorten};
use super::theme::{Palette, lerp_color};
use super::widgets::{self, font, hover_t};
use super::{App, center_of, icons, samples, thousands, tilde};
use crate::filter::Rule;

const ROW: f32 = 24.0;
const PAD: f32 = 12.0;
const FOOTER: f32 = 46.0;
const REMOVE: &str = "Remove this pack. Its files stay where they are";

enum Action {
    /// Look only in this one.
    Only(u32),
    Exclude(u32, bool),
    Remove(PathBuf),
    Fold(String),
    Add(PathBuf),
}

pub(super) struct Row {
    pub folder: u32,
    name: String,
    count: usize,
    depth: usize,
    /// `None` without anything below it.
    open: Option<bool>,
    /// Whether its samples are in the results. `None` if only some of them are.
    pub included: Option<bool>,
    only: bool,
    /// The filter shows it.
    shown: bool,
    /// The current sample is in it, and in none of the open rows below it.
    here: bool,
}

fn fold_key(root: bool, path: &std::path::Path) -> String {
    format!("{}:{}", if root { "root" } else { "folder" }, path.display())
}

impl App {
    /// `dropping` is there while folders are dragged over the window: whether they're over this.
    pub(super) fn packs(&mut self, ui: &mut Ui, area: Rect, dropping: Option<bool>, pal: &Palette) {
        let header = Rect::from_min_size(area.min, vec2(area.width(), 36.0));
        let count = self.places.iter().filter(|p| p.pack).count();
        let none = self.roots_known && self.roots.folders.is_empty();
        let text = match count {
            _ if none => "No packs yet".to_owned(),
            1 => "1 pack".to_owned(),
            _ => format!("{} packs", thousands(count)),
        };
        ui.painter().text(header.left_center() + vec2(PAD, 0.0), Align2::LEFT_CENTER, text, font(14.0), pal.text);
        let link = Rect::from_min_max(pos2(header.right() - 80.0, header.top() + 7.0), pos2(header.right() - PAD, header.bottom() - 7.0));
        if self.prefs.excluded.values().any(|on| *on) {
            if widgets::link(ui, link, Id::unique("include-all"), "Include all", Align2::RIGHT_CENTER, pal).clicked() {
                self.prefs.excluded.clear();
            }
        } else if !self.filter.folders.is_empty()
            && widgets::link(ui, link, Id::unique("all-packs"), "Show all", Align2::RIGHT_CENTER, pal).clicked()
        {
            self.filter.folders.clear();
        }

        let body = Rect::from_min_max(pos2(area.left(), header.bottom()), pos2(area.right(), area.bottom() - FOOTER));
        let rows = self.pack_rows();
        let mut action = None;
        let mut content = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("packs"));
        content.spacing_mut().item_spacing = Vec2::ZERO;
        content.spacing_mut().scroll = egui::style::ScrollStyle::floating();
        ScrollArea::vertical().id_salt("packs").auto_shrink([false, false]).show(&mut content, |ui| {
            if none {
                action = self.first_packs(ui, pal);
            }
            for row in &rows {
                action = self.pack_row(ui, row, pal).or(action.take());
            }
            for root in self.bare_roots() {
                action = self.bare_row(ui, root, pal).or(action.take());
            }
            if !self.roots.removed.is_empty() {
                let folded = !self.is_open("removed-packs");
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                let response = ui.interact(rect, Id::unique("removed-packs"), Sense::click());
                let hover = hover_t(ui.ctx(), response.id, response.hovered());
                let open_t = ui.ctx().animate_bool_with_time(response.id.with("open"), !folded, 0.14);
                let y = rect.center().y + 2.0;
                let painter = ui.painter();
                let line = rect.top() + 5.0;
                painter.line_segment([pos2(rect.left() + PAD, line), pos2(rect.right() - PAD, line)], Stroke::new(1.0f32, pal.field));
                widgets::paint_fold_triangle(painter, pos2(rect.left() + PAD + 4.0, y), 7.5, open_t, lerp_color(pal.text_dim, pal.text, hover));
                let title = format!("Removed ({})", self.roots.removed.len());
                painter.text(pos2(rect.left() + PAD + 15.0, y), Align2::LEFT_CENTER, title, font(13.0), pal.text);
                if response.clicked() {
                    action = Some(Action::Fold("removed-packs".into()));
                }
                for (i, folder) in self.roots.removed.iter().enumerate().filter(|_| !folded) {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    let link = Rect::from_min_max(pos2(rect.right() - PAD - 54.0, rect.top()), rect.max - vec2(PAD, 0.0));
                    let name = shorten(ui.painter(), &super::name_of(folder), 12.5, link.left() - rect.left() - PAD - 15.0);
                    let at = pos2(rect.left() + PAD + 15.0, rect.center().y);
                    ui.painter().text(at, Align2::LEFT_CENTER, name, font(12.5), pal.text_dim);
                    ui.interact(rect, Id::unique("removed").with(i), Sense::hover()).on_hover_text(tilde(folder));
                    if widgets::link(ui, link, Id::unique("add-back").with(i), "Add back", Align2::RIGHT_CENTER, pal).clicked() {
                        action = Some(Action::Add(folder.clone()));
                    }
                }
            }
            ui.add_space(8.0);
        });

        let foot = Rect::from_min_max(pos2(area.left(), area.bottom() - FOOTER), area.max);
        ui.painter().line_segment([foot.left_top() + vec2(PAD, 0.0), foot.right_top() - vec2(PAD, 0.0)], Stroke::new(1.0f32, pal.field));
        let row = Rect::from_center_size(foot.center(), vec2(foot.width() - 2.0 * PAD, 26.0));
        let again = Rect::from_min_max(pos2(row.right() - 26.0, row.top()), row.max);
        let button = if none { row } else { Rect::from_min_max(row.min, pos2(again.left() - 6.0, row.bottom())) };
        let label = if dropping.is_some() { "Drop here to add" } else { "Add packs…" };
        if widgets::main_button(ui, button, Id::unique("add-packs"), label, dropping.unwrap_or(none), pal)
            .on_hover_text("Choose one or more folders, or drop them on this panel")
            .clicked()
        {
            self.choose_roots(ui.ctx());
        }
        if !none
            && widgets::icon_button(ui, again, Id::unique("rescan"), false, pal, icons::refresh)
                .on_hover_text("Look for changes. They show up by themselves, except on some network drives")
                .clicked()
        {
            self.look_for_changes();
        }

        let path = |app: &App, folder: u32| app.library.folders[folder as usize].path.clone();
        match action {
            Some(Action::Only(folder)) => self.filter.folders.toggle(folder, Rule::Show),
            Some(Action::Exclude(folder, on)) => self.exclude(&path(self, folder), on),
            Some(Action::Remove(folder)) => self.remove_folder(ui.ctx(), &folder),
            Some(Action::Fold(key)) => self.flip_open(&key),
            Some(Action::Add(folder)) => self.add_roots(ui.ctx(), vec![folder]),
            None => {}
        }
    }

    /// What to begin with: the places samples tend to be.
    fn first_packs(&self, ui: &mut Ui, pal: &Palette) -> Option<Action> {
        let width = ui.available_width() - 2.0 * PAD;
        let text = "Add the folders your samples are in. Your files stay where they are.";
        let galley = ui.painter().layout(text.to_owned(), font(12.5), pal.text_dim, width);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y + 14.0), Sense::hover());
        ui.painter().galley(rect.min + vec2(PAD, 0.0), galley, pal.text_dim);
        let found: Vec<PathBuf> = super::suggestions().into_iter().filter(|folder| !self.roots.removed.contains(folder)).collect();
        if !found.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
            ui.painter().text(rect.left_center() + vec2(PAD, 0.0), Align2::LEFT_CENTER, "Found on this computer", font(13.0), pal.text);
        }
        let mut action = None;
        for folder in found {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
            let row = Rect::from_min_size(rect.min + vec2(PAD, 0.0), vec2(width, 40.0));
            let id = Id::unique("suggestion").with(&folder);
            let response = ui.interact(row, id, Sense::click());
            let hover = hover_t(ui.ctx(), id, response.hovered());
            let painter = ui.painter();
            painter.rect_filled(row, 2.0, lerp_color(pal.field, pal.field_hover, hover));
            let icon = Rect::from_center_size(pos2(row.left() + 17.0, row.center().y), Vec2::splat(15.0));
            icons::folder(painter, icon, lerp_color(pal.text_dim, pal.text, hover));
            let color = lerp_color(pal.text_dim, pal.accent, hover);
            let add = painter.text(row.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, "Add", font(12.5), color);
            let x = row.left() + 33.0;
            let room = add.left() - x - 8.0;
            let at_home = folder.parent() == dirs_next::home_dir().as_deref();
            let within = if at_home { "Home folder".to_owned() } else { folder.parent().map(tilde).unwrap_or_default() };
            for (text, size, up, color) in [(super::name_of(&folder), 12.5, -7.5, pal.text), (within, 11.0, 8.5, pal.text_dim)] {
                painter.text(pos2(x, row.center().y + up), Align2::LEFT_CENTER, shorten(painter, &text, size, room), font(size), color);
            }
            if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tilde(&folder)).clicked() {
                action = Some(Action::Add(folder));
            }
        }
        action
    }

    /// The folders of the library there are no samples from, so they aren't in its tree.
    fn bare_roots(&self) -> Vec<&PathBuf> {
        self.roots.folders.iter().filter(|root| !self.library.folders.iter().any(|folder| folder.path == **root)).collect()
    }

    /// One of those. All there is to do with it is to remove it.
    fn bare_row(&self, ui: &mut Ui, root: &PathBuf, pal: &Palette) -> Option<Action> {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        let id = Id::unique("pack").with(root);
        let (left, y) = (rect.left() + PAD, rect.center().y);
        let cross = Rect::from_center_size(pos2(rect.right() - PAD - 6.0, y), Vec2::splat(20.0));
        let response = ui.interact(rect, id, Sense::hover());
        let remove = ui.interact(cross, id.with("remove"), Sense::click());
        let over = response.hovered() || remove.hovered();
        let (note, why) = match () {
            _ if self.offline.contains(root) => ("Offline", "Not available right now"),
            _ if self.looking || self.scan.is_some() => ("Listening…", "Looking for samples"),
            _ => ("No samples", "There are no samples in this folder"),
        };
        let hover = hover_t(ui.ctx(), id, over);
        let painter = ui.painter();
        painter.rect_filled(rect.shrink2(vec2(5.0, 1.0)), 2.0, pal.field.gamma_multiply(hover * 0.8));
        icons::folder(painter, Rect::from_center_size(pos2(left + 22.0, y), Vec2::splat(13.0)), pal.text_dim);
        let note = painter.layout_no_wrap(note.to_owned(), font(11.0), pal.text_dim);
        let end = if over { cross.left() } else { rect.right() - PAD - note.size().x };
        let name = shorten(painter, &super::name_of(root), 12.5, end - left - 42.0);
        painter.text(pos2(left + 36.0, y), Align2::LEFT_CENTER, name, font(12.5), pal.text_dim);
        if over {
            icons::cross(painter, center_of(cross, 9.0), if remove.hovered() { pal.warning } else { pal.text_dim });
        } else {
            painter.galley(pos2(end, y - note.size().y / 2.0), note, pal.text_dim);
        }
        let clicked = remove.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(REMOVE).clicked();
        response.on_hover_text(format!("{}\n{why}", tilde(root)));
        clicked.then(|| Action::Remove(root.clone()))
    }

    /// The folders that are unfolded, each with what's below it.
    pub(super) fn pack_rows(&self) -> Vec<Row> {
        let folders = &self.library.folders;
        let parent = |id: u32| folders[id as usize].parent;
        let mut children: Vec<Vec<u32>> = vec![Vec::new(); folders.len()];
        let mut roots = Vec::new();
        for i in 0..folders.len() as u32 {
            match parent(i) {
                Some(parent) => children[parent as usize].push(i),
                None => roots.push(i),
            }
        }
        let mut counts = vec![0usize; folders.len()];
        for place in &self.places {
            if let Some(count) = counts.get_mut(place.folder as usize) {
                *count = place.count;
            }
        }
        let excluded = self.excluded();
        // Whether there are samples in it that are in the results, and ones that aren't.
        let mut mix = vec![[false; 2]; folders.len()];
        self.library.samples.iter().for_each(|s| mix[s.folder as usize][excluded[s.folder as usize] as usize] = true);
        // From the bottom up, since a folder comes after the one it's in.
        for i in (0..folders.len()).rev() {
            if let Some(parent) = folders[i].parent {
                (0..2).for_each(|k| mix[parent as usize][k] |= mix[i][k]);
            }
        }
        let shown = self.filter.folders.resolve(0..folders.len() as u32, parent);
        let start = self.current.map(|i| self.library.samples[i as usize].folder);
        let line: Vec<u32> = std::iter::successors(start, |id| parent(*id)).collect();
        let by_name = |list: &mut Vec<u32>| list.sort_by_cached_key(|i| folders[*i as usize].name.to_lowercase());

        by_name(&mut roots);
        let mut rows = Vec::new();
        let mut stack: Vec<(u32, usize)> = roots.iter().rev().map(|i| (*i, 0)).collect();
        while let Some((id, depth)) = stack.pop() {
            let i = id as usize;
            let below = &mut children[i];
            let open = self.is_open(&fold_key(depth == 0, &folders[i].path));
            rows.push(Row {
                folder: id,
                name: pack_name(&self.library, id),
                count: counts[i],
                depth,
                open: (!below.is_empty()).then_some(open),
                included: (mix[i] != [true, true]).then_some(!excluded[i]),
                only: self.filter.folders.get(id) == Some(Rule::Show),
                shown: shown[i],
                here: line.first() == Some(&id) || !open && line.contains(&id),
            });
            if open {
                by_name(below);
                stack.extend(below.iter().rev().map(|i| (*i, depth + 1)));
            }
        }
        rows
    }

    fn pack_row(&self, ui: &mut Ui, row: &Row, pal: &Palette) -> Option<Action> {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        if !ui.is_rect_visible(rect) {
            return None;
        }
        let path = &self.library.folders[row.folder as usize].path;
        let id = Id::unique("pack").with(path);
        let y = rect.center().y;
        let left = rect.left() + PAD + row.depth as f32 * 13.0;
        let fold = Rect::from_center_size(pos2(left + 4.0, y), vec2(16.0, ROW));
        let tick = Rect::from_center_size(pos2(left + 22.0, y), vec2(20.0, ROW));
        let cross = Rect::from_center_size(pos2(rect.right() - PAD - 6.0, y), Vec2::splat(20.0));

        let response = ui.interact(rect, id, Sense::click());
        let include = ui.interact(tick, id.with("include"), Sense::click());
        let remove = ui.interact(cross, id.with("remove"), Sense::click());
        let over = response.hovered() || include.hovered() || remove.hovered();
        let mut action = None;
        if response.clicked() {
            action = Some(Action::Only(row.folder));
        }
        if include.clicked() || response.secondary_clicked() {
            action = Some(Action::Exclude(row.folder, row.included == Some(true)));
        }
        if remove.clicked() {
            action = Some(Action::Remove(path.clone()));
        }
        if row.open.is_some() && ui.interact(fold, id.with("fold"), Sense::click()).clicked() {
            action = Some(Action::Fold(fold_key(row.depth == 0, path)));
        }

        let ctx = ui.ctx();
        let hover = hover_t(ctx, id, over);
        let on_t = ctx.animate_bool_with_time(id.with("on"), row.only, 0.12);
        let some = row.included != Some(false);
        let some_t = ctx.animate_bool_with_time(id.with("some"), some, 0.14);
        let shown_t = ctx.animate_bool_with_time(id.with("shown"), row.shown && some, 0.14);
        let here_t = ctx.animate_bool_with_time(id.with("here"), row.here, 0.16);
        let painter = ui.painter();
        let back = rect.shrink2(vec2(5.0, 1.0));
        painter.rect_filled(back, 2.0, pal.field.gamma_multiply(hover * 0.8));
        painter.rect_filled(back, 2.0, pal.accent.gamma_multiply(0.32 * on_t));
        painter.rect_filled(Rect::from_min_size(back.min, vec2(2.0, back.height())), 0.0, pal.accent.gamma_multiply(on_t));
        if here_t > 0.0 {
            // Where the current sample is, marked like in the list.
            painter.rect_filled(Rect::from_min_size(back.min, vec2(2.5, back.height())), 1.0, pal.text.gamma_multiply(here_t));
        }
        if let Some(open) = row.open {
            let open_t = ctx.animate_bool_with_time(id.with("open"), open, 0.12);
            widgets::paint_fold_triangle(painter, fold.center(), 6.0, open_t, pal.text_dim);
        }
        widgets::paint_checkbox(ui, center_of(tick, 13.0), &include, row.included, false, pal);
        let offline = row.depth == 0 && self.offline.contains(path);
        let count = if offline { "Offline".to_owned() } else { thousands(row.count) };
        let count = painter.layout_no_wrap(count, font(11.0), pal.text_dim);
        let end = if over { cross.left() } else { rect.right() - PAD - count.size().x };
        let faded = pal.faded(0.45);
        let dim = (faded + (1.0 - faded) * shown_t.min(some_t)).max(0.8 * here_t);
        let name_at = pos2(left + 36.0, y);
        let name = shorten(painter, &row.name, 12.5, end - name_at.x - 6.0);
        painter.text(name_at, Align2::LEFT_CENTER, name, font(12.5), pal.text.gamma_multiply(dim));
        if over {
            icons::cross(painter, center_of(cross, 9.0), if remove.hovered() { pal.warning } else { pal.text_dim });
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        } else {
            painter.galley(pos2(end, y - count.size().y / 2.0), count, pal.text_dim.gamma_multiply(dim));
        }
        include.on_hover_text(match row.included {
            Some(true) => "Exclude its samples from the map and all results",
            Some(false) => "Include its samples again",
            None => "Some of it is excluded. Click to include everything",
        });
        remove.on_hover_text(REMOVE);
        let here = if row.here { "\nThe current sample is in here" } else { "" };
        let offline = if offline { "\nNot available right now. Its samples stay on the map" } else { "" };
        response.on_hover_text(format!("{}\n{}{offline}{here}\nClick to show only this one", tilde(path), samples(row.count)));
        action
    }
}
