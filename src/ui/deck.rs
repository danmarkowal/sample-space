//! The deck at the bottom: the current sample, what's like it, and the nudge.

use eframe::egui::{Align2, CursorIcon, Id, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::map::{PANEL_RADIUS, facts, shorten};
use super::menus::Menu;
use super::theme::{Palette, kind_color, lerp_color};
use super::widgets::{self, font, hover_t, press_t};
use super::{App, Request, command, describe, icons, paint_wave, shortcut};
use crate::classify::genre::Genre;
use crate::library::{Sample, Trait};

const PAD: f32 = 14.0;
const NUDGE_WIDTH: f32 = 236.0;

impl App {
    pub(super) fn deck(&mut self, ui: &mut Ui, panel: Rect, light: f32, pal: &Palette) {
        ui.painter().rect_filled(panel, PANEL_RADIUS, pal.panel);
        let nudge = Rect::from_min_max(pos2(panel.right() - NUDGE_WIDTH, panel.top()), panel.max);
        let rest = Rect::from_min_max(panel.min, pos2(nudge.left(), panel.bottom()));
        let middle = rest.left() + (rest.width() * 0.56).clamp(380.0, 640.0);
        let sound = Rect::from_min_max(rest.min, pos2(middle, rest.bottom()));
        let similar = Rect::from_min_max(pos2(middle, rest.top()), rest.max);
        for x in [middle, nudge.left()] {
            ui.painter().line_segment([pos2(x, panel.top() + 14.0), pos2(x, panel.bottom() - 14.0)], Stroke::new(1.0f32, pal.field));
        }
        self.nudge_controls(ui, nudge, pal);
        match self.current {
            Some(current) => {
                self.sound(ui, sound, current, light, pal);
                self.similar_strip(ui, similar, light, pal);
            }
            None => {
                let text = if self.library.is_empty() { "Your samples will show up here" } else { "Click a dot to hear it" };
                ui.painter().text(sound.center(), Align2::CENTER_CENTER, text, font(13.0), pal.text_dim);
                ui.painter().text(similar.center(), Align2::CENTER_CENTER, "Similar sounds will show up here", font(13.0), pal.text_dim);
            }
        }
    }

    fn sound(&mut self, ui: &mut Ui, area: Rect, current: u32, light: f32, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let painter = ui.painter().clone();

        // The type, which is also where to correct it.
        let badge = Rect::from_min_size(area.min + vec2(PAD, 14.0), Vec2::splat(38.0));
        let id = Id::unique("kind-badge");
        self.anchors.insert(Menu::Kind, badge);
        let sample = &self.library.samples[current as usize];
        let kind = sample.kind();
        let color = kind_color(kind, light);
        let response = ui.interact(badge, id, Sense::click());
        let hover = hover_t(&ctx, id, response.hovered());
        painter.rect_filled(badge, 4.0, lerp_color(pal.field, pal.field_hover, hover));
        icons::kind(&painter, super::center_of(badge, 24.0), kind, color);
        let open_menu = response.clicked();
        let source = match (sample.marks.kind.is_some(), sample.verdict.named) {
            (true, _) => "you set this".to_owned(),
            (_, true) => "its name settled it".to_owned(),
            _ => format!("{:.0}% sure", sample.verdict.confidence * 100.0),
        };
        response.on_hover_text(format!("{} ({source})\nClick to change its type (T)", kind.label()));

        let heart = Rect::from_min_size(pos2(area.right() - PAD - 24.0, area.top() + 12.0), Vec2::splat(24.0));
        let reveal = heart.translate(vec2(-26.0, 0.0));
        let left = badge.right() + 12.0;
        let name = shorten(&painter, &sample.name, 15.0, reveal.left() - left - 8.0);
        let name_rect = painter.text(pos2(left, area.top() + 24.0), Align2::LEFT_CENTER, name, font(15.0), pal.text);
        ui.interact(name_rect, Id::unique("name"), Sense::hover()).on_hover_text(describe(sample));

        // The type in words, the facts, and as many traits as fit.
        let mut x = left;
        let y = area.top() + 43.0;
        for text in std::iter::once(kind.label().to_owned()).chain(facts(sample)) {
            let rect = painter.text(pos2(x, y), Align2::LEFT_CENTER, text, font(12.0), pal.text_dim);
            x = rect.right() + 12.0;
        }
        let genres = genres(sample);
        for (genre, told) in genres.iter().take(2) {
            let galley = painter.layout_no_wrap(genre.label().to_owned(), font(11.0), pal.text);
            let chip = Rect::from_min_size(pos2(x, y - 8.5), vec2(galley.size().x + 12.0, 17.0));
            if chip.right() > area.right() - PAD {
                break;
            }
            painter.rect_stroke(chip, 3.0, Stroke::new(1.0f32, pal.field_hover), StrokeKind::Inside);
            painter.galley(pos2(chip.left() + 6.0, y - galley.size().y / 2.0), galley, pal.text);
            let how = if *told { "its name or folder says so" } else { "would fit, going by what's in packs of this genre" };
            let mut tip = format!("{}: {how}", genre.label());
            if genres.len() > 2 {
                let others: Vec<&str> = genres[2..].iter().map(|(g, _)| g.label()).collect();
                tip += &format!("\nAlso fits {}", others.join(", "));
            }
            ui.interact(chip, Id::unique("genre").with(*genre as u8), Sense::hover()).on_hover_text(tip);
            x = chip.right() + 5.0;
        }
        for what in Trait::ALL.into_iter().filter(|t| sample.has(*t)) {
            let galley = painter.layout_no_wrap(what.label().to_owned(), font(11.0), pal.text);
            let chip = Rect::from_min_size(pos2(x, y - 8.5), vec2(galley.size().x + 26.0, 17.0));
            if chip.right() > area.right() - PAD {
                break;
            }
            painter.rect_filled(chip, 3.0, pal.field);
            icons::character(&painter, Rect::from_center_size(pos2(chip.left() + 11.0, y), Vec2::splat(10.0)), what, pal.text_dim);
            painter.galley(pos2(chip.left() + 20.0, y - galley.size().y / 2.0), galley, pal.text);
            ui.interact(chip, Id::unique("chip").with(what as u8), Sense::hover()).on_hover_text(what.explanation());
            x = chip.right() + 5.0;
        }

        let favourite = sample.marks.favourite;
        let path = sample.path.clone();
        let wave_area = Rect::from_min_max(pos2(area.left() + PAD, area.top() + 60.0), pos2(area.right() - PAD, area.bottom() - 10.0));
        let id = Id::unique("wave");
        let response = ui.interact(wave_area, id, Sense::click_and_drag());
        let hover = hover_t(&ctx, id, response.hovered());
        painter.rect_filled(wave_area, 3.0, lerp_color(pal.band, pal.field, 0.35 + 0.4 * hover));
        let position = self.player.position();
        paint_wave(&painter, wave_area.shrink2(vec2(6.0, 4.0)), &sample.wave, |at, bright| {
            let shade = lerp_color(color, pal.text, 0.45 * bright);
            match position {
                Some(position) if at > position => shade.gamma_multiply(0.45),
                _ => shade,
            }
        });
        if hover > 0.0 {
            let icon = Rect::from_center_size(pos2(wave_area.right() - 16.0, wave_area.center().y), Vec2::splat(13.0));
            painter.rect_filled(icon.expand(5.0), 4.0, pal.panel.gamma_multiply(0.85 * hover));
            icons::drag_out(&painter, icon, pal.accent.gamma_multiply(hover));
            ctx.set_cursor_icon(CursorIcon::Grab);
        }
        if response.clicked() {
            self.play(&ctx, current);
        }
        if response.drag_started() {
            self.drag_out(&[current]);
        }
        response.on_hover_text("Click to play, drag into your DAW");

        let paint = |p: &eframe::egui::Painter, r: Rect, c| {
            icons::heart(p, r, if favourite { kind_color(crate::classify::taxonomy::Kind::Kick, light) } else { c }, favourite as u8 as f32)
        };
        let tip = if favourite { "Remove from favourites" } else { "Add to favourites" };
        if widgets::icon_button(ui, heart, Id::unique("favourite"), false, pal, paint).on_hover_text(shortcut(tip, "F")).clicked() {
            self.toggle_favourite(current);
        }
        let tip = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in Explorer" };
        if widgets::icon_button(ui, reveal, Id::unique("reveal"), false, pal, icons::reveal).on_hover_text(tip).clicked() {
            self.requests.push(Request::Reveal(path));
        }
        if open_menu {
            self.toggle_menu(Menu::Kind, badge);
        }
    }

    /// Dots in order of similarity. The arrows step through them.
    fn similar_strip(&mut self, ui: &mut Ui, area: Rect, light: f32, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let painter = ui.painter().clone();
        painter.text(area.min + vec2(PAD, 24.0), Align2::LEFT_CENTER, "Similar", font(14.0), pal.text);
        let y = area.top() + 62.0;
        let back = Rect::from_center_size(pos2(area.left() + PAD + 6.0, y), Vec2::splat(24.0));
        let next = Rect::from_center_size(pos2(area.right() - PAD - 6.0, y), Vec2::splat(24.0));
        if widgets::icon_button(ui, back, Id::unique("similar-back"), false, pal, icons::left).on_hover_text("More like it (Left)").clicked() {
            self.step_similar(&ctx, -1);
        }
        if widgets::icon_button(ui, next, Id::unique("similar-next"), false, pal, icons::right).on_hover_text("Less like it (Right)").clicked() {
            self.step_similar(&ctx, 1);
        }
        let more = Rect::from_min_max(pos2(area.right() - 120.0, area.top() + 14.0), pos2(area.right() - PAD, area.top() + 34.0));
        if self.strip.at > 0
            && widgets::link(ui, more, Id::unique("similar-from"), "Find more like this", Align2::RIGHT_CENTER, pal).clicked()
            && let Some(current) = self.current
        {
            self.find_similar(current);
        }

        let track = Rect::from_min_max(pos2(back.right() + 8.0, y - 16.0), pos2(next.left() - 8.0, y + 16.0));
        let count = ((track.width() / 15.0) as usize).min(self.strip.items.len());
        if count < 2 {
            painter.text(track.center(), Align2::CENTER_CENTER, "Nothing similar with these filters", font(12.0), pal.text_dim);
            return;
        }
        let step = track.width() / count as f32;
        let spot = |i: f32| pos2(track.left() + step * (i + 0.5), y);
        let mut chosen = None;
        let mut hovered = None;
        for i in 0..count {
            let rect = Rect::from_center_size(spot(i as f32), vec2(step, track.height()));
            let id = Id::unique("similar").with(i);
            let response = ui.interact(rect, id, Sense::click_and_drag());
            let hover = hover_t(&ctx, id, response.hovered());
            let sample = &self.library.samples[self.strip.items[i] as usize];
            // Fades with distance, like the likeness does.
            let color = lerp_color(kind_color(sample.kind(), light), pal.panel, (0.55 - 0.2 * light) * i as f32 / count as f32 * (1.0 - hover));
            painter.circle_filled(spot(i as f32), 3.6 + 2.4 * hover, color);
            if response.hovered() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
                hovered = Some(i);
            }
            if response.clicked() {
                chosen = Some(i);
            }
            if response.drag_started() {
                let sample = self.strip.items[i];
                self.drag_out(&[sample]);
            }
        }
        if self.strip.at < count {
            let at = ctx.animate_value_with_time(Id::unique("similar-at"), self.strip.at as f32, 0.12);
            painter.circle_stroke(spot(at), 9.5, Stroke::new(1.5f32, pal.text));
        }
        let label = hovered.unwrap_or(self.strip.at.min(count - 1));
        let sample = &self.library.samples[self.strip.items[label] as usize];
        let text = shorten(&painter, &sample.name, 11.0, area.width() - 2.0 * PAD);
        painter.text(pos2(area.left() + PAD, area.bottom() - 13.0), Align2::LEFT_CENTER, text, font(11.0), pal.text_dim);
        if let Some(i) = chosen {
            let sample = self.strip.items[i];
            self.go_to(&ctx, sample);
        }
    }

    fn nudge_controls(&mut self, ui: &mut Ui, area: Rect, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let id = Id::unique("nudge");
        let surprise = Rect::from_min_size(pos2(area.right() - PAD - 34.0, area.top() + 12.0), vec2(34.0, 34.0));
        let button = Rect::from_min_max(area.min + vec2(PAD, 12.0), pos2(surprise.left() - 6.0, area.top() + 46.0));
        let response = ui.interact(button, id, Sense::click());
        let hover = hover_t(&ctx, id, response.hovered());
        let press = press_t(&ctx, id, response.is_pointer_button_down_on());
        let field = button.shrink(press);
        let ready = self.current.is_some();
        let on = ctx.animate_bool_with_time(id.with("ready"), ready, 0.16);
        let fill = lerp_color(lerp_color(pal.field, pal.field_hover, hover), lerp_color(pal.accent, pal.accent_hover, hover), on);
        let ink = lerp_color(pal.text_dim, pal.on_accent, on);
        let painter = ui.painter().clone();
        painter.rect_filled(field, 2.0, fill);
        let text = painter.layout_no_wrap("Nudge".to_owned(), font(15.0), ink);
        let x = field.center().x - (text.size().x + 24.0) / 2.0;
        // The steps wiggle a little when it's pressed.
        let icon = Rect::from_center_size(pos2(x + 8.0, field.center().y - 2.0 * press), Vec2::splat(16.0));
        icons::walk(&painter, icon, ink);
        painter.galley(pos2(x + 24.0, field.center().y - text.size().y / 2.0), text, ink);
        if response.clicked() {
            self.nudge(&ctx);
        }
        response.on_hover_text(format!(
            "Step to a similar sound in a random direction, and add it to the walk (N). {} undoes it",
            command("Z")
        ));

        let tip = format!("Jump to something unusual you haven't played much (R). {} goes back", command("Z"));
        let id = Id::unique("surprise");
        let response = ui.interact(surprise, id, Sense::click());
        let hover = hover_t(&ctx, id, response.hovered());
        let press = press_t(&ctx, id, response.is_pointer_button_down_on());
        painter.rect_filled(surprise.shrink(press), 2.0, lerp_color(pal.field, pal.field_hover, hover));
        icons::surprise(&painter, super::center_of(surprise, 16.0), pal.text);
        if response.clicked() {
            self.surprise(&ctx);
        }
        response.on_hover_text(tip);

        let row = Rect::from_min_size(pos2(area.left() + PAD, button.bottom() + 11.0), vec2(area.width() - 2.0 * PAD, 20.0));
        painter.text(row.left_center(), Align2::LEFT_CENTER, "Stride", font(12.0), pal.text);
        let slider = Rect::from_min_size(pos2(row.left() + 42.0, row.top()), vec2(76.0, 20.0));
        let mut reach = self.prefs.stride.reach;
        let text = match reach {
            r if r < 0.2 => "Tiny",
            r if r < 0.45 => "Small",
            r if r < 0.75 => "Medium",
            _ => "Large",
        };
        let (response, changed) = widgets::slider(ui, slider, Id::unique("stride"), &mut reach, 0.3, text, pal);
        response.on_hover_text("How different the next sound may be. Double-click to reset");
        if changed {
            self.prefs.stride.reach = reach;
        }
        let check = Rect::from_center_size(pos2(row.right() - 8.0, row.center().y), Vec2::splat(16.0));
        let label = Rect::from_min_max(pos2(slider.right() + 6.0, row.top()), pos2(check.left() - 6.0, row.bottom()));
        painter.text(label.right_center(), Align2::RIGHT_CENTER, "Same type", font(12.0), pal.text);
        let tip = "Stay with the type of sound the walk is on, like hats or claps";
        let over = ui.interact(label, Id::unique("same-type-label"), Sense::click()).on_hover_text(tip);
        if over.clicked() {
            self.prefs.stride.same_kind = !self.prefs.stride.same_kind;
        }
        widgets::checkbox(ui, check, Id::unique("same-type"), &mut self.prefs.stride.same_kind, over.hovered(), pal).on_hover_text(tip);
    }
}

/// The genres a sample is used in, and whether its name says so. Those come first.
fn genres(sample: &Sample) -> Vec<(Genre, bool)> {
    let named = Genre::listed(sample.named_genres).map(|g| (g, true));
    let heard = Genre::listed(sample.genres()).filter(|g| sample.named_genres & g.bit() == 0).map(|g| (g, false));
    named.chain(heard).collect()
}
