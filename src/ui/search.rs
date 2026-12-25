//! The search field: words to find in names, and packs or folders to look in.

use eframe::egui::{self, Align2, CursorIcon, Id, Key, Modifiers, Rect, ScrollArea, Sense, TextEdit, Ui, Vec2, emath::easing, pos2, vec2};

use super::map::{pack_name, shorten};
use super::menus::{Menu, popup};
use super::theme::{Palette, lerp_color};
use super::widgets::{self, font, hover_t};
use super::{App, icons, popup_origin, samples, thousands};
use crate::filter::Rule;
use crate::library::Library;
use crate::query::Query;

const ROW: f32 = 26.0;
const WIDTH: f32 = 380.0;
const MOST_ROWS: usize = 12;
/// What the search found of a genre, above the packs.
const GENRE: f32 = 46.0;

/// A pack or a folder that can be searched in.
pub(super) struct Place {
    pub folder: u32,
    pub name: String,
    /// The folder it's in.
    pub within: String,
    /// The names of everything above it and its own, only letters and digits.
    search: String,
    own: String,
    pub count: usize,
    pub pack: bool,
}

fn plain(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub(super) fn places(library: &Library) -> Vec<Place> {
    let folders = &library.folders;
    let packs: std::collections::HashSet<u32> = library.samples.iter().map(|s| s.folder).collect::<std::collections::HashSet<_>>().into_iter().map({
        let packs = library.packs();
        move |f| packs[f as usize]
    }).collect();
    let mut counts = vec![0usize; folders.len()];
    for sample in &library.samples {
        let mut at = Some(sample.folder);
        while let Some(folder) = at {
            counts[folder as usize] += 1;
            at = folders[folder as usize].parent;
        }
    }
    let mut places: Vec<Place> = (0..folders.len() as u32)
        .filter(|f| counts[*f as usize] > 0)
        .map(|folder| {
            let line = std::iter::successors(Some(folder), |f| folders[*f as usize].parent);
            let names: Vec<String> = line.map(|f| plain(&folders[f as usize].name)).collect();
            Place {
                folder,
                name: pack_name(library, folder),
                within: folders[folder as usize].parent.map_or(String::new(), |p| folders[p as usize].name.clone()),
                // The library's own folder is above everything, so finding that says nothing.
                search: names[..names.len().max(2) - 1].join(" "),
                own: names[0].clone(),
                count: counts[folder as usize],
                pack: packs.contains(&folder),
            }
        })
        .collect();
    places.sort_by_cached_key(|p| (p.within.to_lowercase(), p.name.to_lowercase()));
    places
}

/// The packs for an empty search, otherwise every pack and folder with all of the words, those
/// where the name itself has them first.
fn matching<'a>(places: &'a [Place], text: &str) -> Vec<&'a Place> {
    let words: Vec<String> = text.split_whitespace().filter(|w| !w.starts_with('-')).map(plain).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return places.iter().filter(|p| p.pack).collect();
    }
    let whole = words.concat();
    let mut found: Vec<&Place> =
        places.iter().filter(|p| p.search.contains(&whole) || words.iter().all(|w| p.search.contains(w.as_str()))).collect();
    found.sort_by_key(|p| {
        let own = p.own.contains(&whole) || words.iter().all(|w| p.own.contains(w.as_str()));
        (!own, !p.pack, !p.own.starts_with(&words[0]), std::cmp::Reverse(p.count))
    });
    found.truncate(100);
    found
}

impl App {
    fn chosen_places(&self) -> Vec<u32> {
        let mut chosen: Vec<u32> = self.filter.folders.nodes(Rule::Show).collect();
        chosen.sort_unstable();
        chosen
    }

    /// When a genre is searched for: how much there is of it, and how it's known.
    fn genre_found(&self) -> Option<(String, String)> {
        let genre = Query::new(&self.filter.text, self.library.genres).genre()?;
        let shown = self.library.samples.iter().zip(&self.outcome.visible).filter(|(_, shown)| **shown).map(|(sample, _)| sample);
        let (mut heard, mut all) = (0, 0);
        for sample in shown {
            all += 1;
            heard += (sample.named_genres & genre.bit() == 0 && sample.fitting_genres & genre.bit() != 0) as usize;
        }
        let details = match (all - heard, heard) {
            (0, 0) => "Nothing that fits the rest of the search and the filters".to_owned(),
            (named, 0) => format!("{} from packs or files that say so", thousands(named)),
            (0, heard) => format!("{} that would fit", thousands(heard)),
            (named, heard) => format!("{} from packs or files that say so, {} others that fit", thousands(named), thousands(heard)),
        };
        Some((format!("{}: {}", genre.label(), samples(all)), details))
    }

    fn toggle_place(&mut self, folder: u32) {
        self.filter.folders.toggle(folder, Rule::Show);
        // What was typed was the pack's name, not something to find in it.
        self.filter.text.clear();
        self.search_at = None;
        self.focus_search = true;
    }

    pub(super) fn search_field(&mut self, ui: &mut Ui, rect: Rect, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let id = Id::unique("search");
        let focused = ui.memory(|m| m.has_focus(id));
        let hover = hover_t(&ctx, id.with("frame"), focused || ui.rect_contains_pointer(rect));
        ui.painter().rect_filled(rect, 0.0, lerp_color(pal.field, pal.field_hover, hover));
        let icon = Rect::from_center_size(pos2(rect.left() + 13.0, rect.center().y), Vec2::splat(12.0));
        icons::search(ui.painter(), icon, lerp_color(pal.text_dim, pal.text, hover));

        let chosen = self.chosen_places();
        let mut left = rect.left() + 25.0;
        if !chosen.is_empty() {
            let label = if let [one] = chosen[..] { pack_name(&self.library, one) } else { format!("{} folders", chosen.len()) };
            let galley = ui.painter().layout_no_wrap(shorten(ui.painter(), &label, 12.0, 112.0), font(12.0), pal.on_accent);
            let chip = Rect::from_min_size(pos2(left - 2.0, rect.top() + 2.0), vec2(galley.size().x + 25.0, rect.height() - 4.0));
            let response = ui.interact(chip, Id::unique("search-chip"), Sense::click()).on_hover_text(format!("Only in {label}. Click to look everywhere"));
            let over = hover_t(&ctx, response.id, response.hovered());
            ui.painter().rect_filled(chip, 2.0, lerp_color(pal.accent, pal.accent_hover, over));
            ui.painter().galley(pos2(chip.left() + 6.0, chip.center().y - galley.size().y / 2.0), galley, pal.on_accent);
            icons::cross(ui.painter(), Rect::from_center_size(pos2(chip.right() - 10.0, chip.center().y), Vec2::splat(7.0)), pal.on_accent);
            if response.clicked() {
                chosen.iter().for_each(|f| self.filter.folders.toggle(*f, Rule::Show));
            }
            left = chip.right() + 7.0;
        }

        // The field would use these keys to move its cursor.
        let mut entered = false;
        if focused {
            let found = matching(&self.places, &self.filter.text);
            let (down, up, enter, back) = ctx.input_mut(|i| {
                (
                    i.count_and_consume_key(Modifiers::NONE, Key::ArrowDown),
                    i.count_and_consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::Enter),
                    self.filter.text.is_empty() && i.consume_key(Modifiers::NONE, Key::Backspace),
                )
            });
            if (down > 0 || up > 0) && !found.is_empty() {
                let at = self.search_at.map_or(down as isize - 1 - up as isize, |at| at as isize + down as isize - up as isize);
                self.search_at = (at >= 0).then_some((at as usize).min(found.len() - 1));
                self.search_scroll = true;
                self.menu = Some(Menu::Search);
                self.menu_anchor = rect;
            }
            let picked = self.search_at.and_then(|at| found.get(at)).map(|p| p.folder);
            if enter {
                match picked {
                    Some(folder) => self.toggle_place(folder),
                    None => entered = true,
                }
            }
            if back && let Some(last) = chosen.last() {
                self.filter.folders.toggle(*last, Rule::Show);
            }
        }

        let clear = Rect::from_center_size(pos2(rect.right() - 12.0, rect.center().y), Vec2::splat(18.0));
        let area = Rect::from_min_max(pos2(left, rect.top()), pos2(clear.left(), rect.bottom()));
        let hint = if chosen.is_empty() { "Search names, packs, genres" } else { "Search" };
        let edit = TextEdit::singleline(&mut self.filter.text)
            .id(id)
            .frame(egui::Frame::NONE)
            .hint_text(egui::RichText::new(hint).font(font(13.0)).color(pal.text_dim))
            .font(font(13.0))
            .text_color(pal.text)
            .align(Align2::LEFT_CENTER)
            .desired_width(area.width())
            .margin(egui::Margin::ZERO);
        let response = ui.put(area, edit);
        if std::mem::take(&mut self.focus_search) {
            response.request_focus();
        }
        if response.changed() {
            self.search_at = None;
        }
        if response.gained_focus() || response.changed() {
            self.menu = Some(Menu::Search);
            self.menu_anchor = rect;
        }
        // Escape has taken the focus away by now.
        let escaped = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape));
        if escaped {
            self.filter.text.clear();
        }
        if escaped || entered {
            response.surrender_focus();
            self.search_at = None;
            if self.menu == Some(Menu::Search) {
                self.menu = None;
            }
        }
        if self.menu != Some(Menu::Search) {
            response.on_hover_text("Finds words in file and folder names, and genres: trap snare.\nA minus leaves a word out: kick -808");
        }
        if !self.filter.text.is_empty()
            && widgets::icon_button(ui, clear, Id::unique("clear-search"), false, pal, |p, r, c| icons::cross(p, r.shrink(4.0), c)).clicked()
        {
            self.filter.text.clear();
        }
    }

    /// The packs and folders below the search field.
    pub(super) fn search_menu(&mut self, ctx: &egui::Context, pal: &Palette) {
        let id = Id::unique("search-menu");
        let open = self.menu == Some(Menu::Search) && !self.places.is_empty();
        let t = ctx.animate_bool_with_time_and_easing(id, open, 0.14, easing::cubic_out);
        if t <= 0.0 {
            return;
        }
        let anchor_id = id.with("anchor");
        if open {
            ctx.data_mut(|d| d.insert_temp(anchor_id, self.menu_anchor));
        }
        let anchor: Rect = ctx.data(|d| d.get_temp(anchor_id)).unwrap_or(self.menu_anchor);
        let found = matching(&self.places, &self.filter.text);
        let chosen = self.chosen_places();
        let rows = found.len().clamp(1, MOST_ROWS);
        let genre = self.genre_found();
        let above = if genre.is_some() { GENRE } else { 0.0 };
        let size = vec2(WIDTH, above + 27.0 + rows as f32 * ROW + 6.0);
        let position = pos2(anchor.left(), anchor.bottom() + 4.0 - (1.0 - t) * 6.0);
        let mut clicked = None;
        let scroll = std::mem::take(&mut self.search_scroll);
        let at = self.search_at;
        let shown = popup(ctx, id, position, size, popup_origin(anchor), t, pal, |ui, rect| {
            if let Some((title, details)) = &genre {
                let painter = ui.painter();
                painter.text(pos2(rect.left() + 12.0, rect.top() + 15.0), Align2::LEFT_CENTER, title, font(13.0), pal.text);
                painter.text(pos2(rect.left() + 12.0, rect.top() + 32.0), Align2::LEFT_CENTER, details, font(11.0), pal.text_dim);
                painter.hline(rect.x_range().shrink(12.0), rect.top() + GENRE, egui::Stroke::new(1.0f32, pal.popup_border));
            }
            let rect = Rect::from_min_max(rect.min + vec2(0.0, above), rect.max);
            let title = if plain(&self.filter.text).is_empty() { "Look in a pack" } else { "Look in a pack or folder" };
            let head = pos2(rect.left() + 12.0, rect.top() + 15.0);
            ui.painter().text(head, Align2::LEFT_CENTER, title, font(12.0), pal.text_dim);
            let tip = if found.is_empty() { "" } else { "Up, Down and Enter to choose" };
            ui.painter().text(pos2(rect.right() - 12.0, head.y), Align2::RIGHT_CENTER, tip, font(11.0), pal.text_dim);
            let body = Rect::from_min_max(pos2(rect.left(), rect.top() + 27.0), rect.max - vec2(0.0, 6.0));
            if found.is_empty() {
                let text = "No pack or folder has this name";
                ui.painter().text(body.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, text, font(12.5), pal.text);
                return;
            }
            let mut content = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("places"));
            content.spacing_mut().item_spacing = Vec2::ZERO;
            content.spacing_mut().scroll = egui::style::ScrollStyle::floating();
            ScrollArea::vertical().auto_shrink([false, false]).show(&mut content, |ui| {
                for (i, place) in found.iter().enumerate() {
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    if at == Some(i) && scroll {
                        ui.scroll_to_rect(row, None);
                    }
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    let row_id = id.with(place.folder);
                    let response = ui.interact(row, row_id, Sense::click());
                    let hover = hover_t(ui.ctx(), row_id, response.hovered() || at == Some(i));
                    let on = chosen.contains(&place.folder);
                    let painter = ui.painter();
                    let back = row.shrink2(vec2(5.0, 1.0));
                    painter.rect_filled(back, 2.0, pal.field_hover.gamma_multiply(0.8 * hover));
                    if on {
                        painter.rect_filled(back, 2.0, pal.accent.gamma_multiply(0.32));
                    }
                    if at == Some(i) {
                        painter.rect_filled(Rect::from_min_size(back.min, vec2(2.5, back.height())), 1.0, pal.text);
                    }
                    let y = row.center().y;
                    let color = if place.pack { pal.text } else { pal.text_dim };
                    icons::folder(painter, Rect::from_center_size(pos2(row.left() + 20.0, y), Vec2::splat(12.0)), color);
                    let count = painter.text(pos2(row.right() - 14.0, y), Align2::RIGHT_CENTER, thousands(place.count), font(11.0), pal.text_dim);
                    let within = shorten(painter, &place.within, 11.0, 96.0);
                    let within = painter.text(pos2(count.left() - 12.0, y), Align2::RIGHT_CENTER, within, font(11.0), pal.text_dim);
                    let name = shorten(painter, &place.name, 12.5, within.left() - row.left() - 46.0);
                    painter.text(pos2(row.left() + 34.0, y), Align2::LEFT_CENTER, name, font(12.5), pal.text);
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if response.clicked() {
                        clicked = Some(place.folder);
                    }
                    let folder = &self.library.folders[place.folder as usize];
                    response.on_hover_text(format!("{}\n{}", super::tilde(&folder.path), samples(place.count)));
                }
            });
        });
        if let Some(folder) = clicked {
            self.toggle_place(folder);
        }
        self.close_outside(ctx, Menu::Search, shown);
    }
}
