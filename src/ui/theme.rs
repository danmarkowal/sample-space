use eframe::egui::{Color32, Stroke, Visuals};
use serde::{Deserialize, Serialize};

use crate::classify::taxonomy::Kind;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum ThemeType {
    #[default]
    #[serde(rename = "dark")]
    Dark,
    #[serde(rename = "light")]
    Light,
}

/// Every colour of the interface: the dark ones are the same as in Rolling Sampler Clone, the light
/// ones have more contrast than there. The sounds have their own (see [`kind_color`]). Switching themes blends between two palettes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Palette {
    /// Top bar.
    pub bar: Color32,
    /// The band around the panels.
    pub band: Color32,
    pub panel: Color32,
    /// Neutral controls (the unit field, an unticked box).
    pub field: Color32,
    pub field_hover: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    /// Text on an accent fill.
    pub on_accent: Color32,
    pub check: Color32,
    pub popup: Color32,
    pub popup_border: Color32,
    pub shadow: Color32,
    pub warning: Color32,
}

pub(crate) const DARK: Palette = Palette {
    bar: Color32::from_rgb(31, 31, 31),
    band: Color32::from_rgb(15, 15, 15),
    panel: Color32::from_rgb(31, 31, 31),
    field: Color32::from_rgb(46, 46, 46),
    field_hover: Color32::from_rgb(60, 60, 60),
    text: Color32::from_rgb(209, 209, 209),
    text_dim: Color32::from_rgb(128, 128, 128),
    accent: Color32::from_rgb(64, 158, 245),
    accent_hover: Color32::from_rgb(94, 175, 250),
    on_accent: Color32::from_rgb(240, 244, 248),
    check: Color32::from_rgb(24, 24, 24),
    popup: Color32::from_rgb(40, 40, 40),
    popup_border: Color32::from_rgb(60, 60, 60),
    shadow: Color32::from_black_alpha(120),
    warning: Color32::from_rgb(245, 166, 35),
};

pub(crate) const LIGHT: Palette = Palette {
    bar: Color32::from_rgb(248, 248, 248),
    band: Color32::from_rgb(222, 222, 222),
    panel: Color32::from_rgb(248, 248, 248),
    field: Color32::from_rgb(218, 218, 218),
    field_hover: Color32::from_rgb(203, 203, 203),
    text: Color32::from_rgb(26, 26, 26),
    text_dim: Color32::from_rgb(92, 92, 92),
    accent: Color32::from_rgb(20, 116, 224),
    accent_hover: Color32::from_rgb(48, 136, 238),
    on_accent: Color32::from_rgb(255, 255, 255),
    check: Color32::from_rgb(255, 255, 255),
    popup: Color32::from_rgb(255, 255, 255),
    popup_border: Color32::from_rgb(190, 190, 190),
    shadow: Color32::from_black_alpha(60),
    warning: Color32::from_rgb(184, 92, 0),
};

/// Blends two colours component-wise.
pub(crate) fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

impl Palette {
    pub fn lerp(a: &Palette, b: &Palette, t: f32) -> Palette {
        Palette {
            bar: lerp_color(a.bar, b.bar, t),
            band: lerp_color(a.band, b.band, t),
            panel: lerp_color(a.panel, b.panel, t),
            field: lerp_color(a.field, b.field, t),
            field_hover: lerp_color(a.field_hover, b.field_hover, t),
            text: lerp_color(a.text, b.text, t),
            text_dim: lerp_color(a.text_dim, b.text_dim, t),
            accent: lerp_color(a.accent, b.accent, t),
            accent_hover: lerp_color(a.accent_hover, b.accent_hover, t),
            on_accent: lerp_color(a.on_accent, b.on_accent, t),
            check: lerp_color(a.check, b.check, t),
            popup: lerp_color(a.popup, b.popup, t),
            popup_border: lerp_color(a.popup_border, b.popup_border, t),
            shadow: lerp_color(a.shadow, b.shadow, t),
            warning: lerp_color(a.warning, b.warning, t),
        }
    }

    /// How solid something that's switched off is, given how solid it is on the dark theme. Grey
    /// gets hard to read a lot sooner on a light background.
    pub fn faded(&self, on_dark: f32) -> f32 {
        let light = ((self.panel.r() as f32 - DARK.panel.r() as f32) / (LIGHT.panel.r() - DARK.panel.r()) as f32).clamp(0.0, 1.0);
        on_dark + (0.64 - on_dark).max(0.0) * light
    }

    /// egui visuals for the few stock widgets in use (text entry, tooltips, the resize corner).
    pub fn visuals(&self, dark: bool) -> Visuals {
        let mut visuals = if dark { Visuals::dark() } else { Visuals::light() };
        visuals.panel_fill = self.band;
        visuals.window_fill = self.popup;
        visuals.window_stroke = Stroke::new(1.0f32, self.popup_border);
        visuals.extreme_bg_color = self.field;
        visuals.override_text_color = Some(self.text);
        visuals.selection.bg_fill = self.accent.gamma_multiply(0.45);
        visuals.selection.stroke = Stroke::new(1.0f32, self.text);
        visuals.text_cursor.stroke = Stroke::new(1.5f32, self.text);
        visuals.widgets.noninteractive.fg_stroke.color = self.text_dim;
        visuals.widgets.inactive.fg_stroke.color = self.text_dim;
        visuals.widgets.hovered.fg_stroke.color = self.text;
        visuals.widgets.active.fg_stroke.color = self.text;
        visuals
    }
}

/// The colour of a type of sound. Relatives share a hue: warm for drums, violet for bass, cyan for
/// melodic sounds, magenta for voices, and slate for effects. The interface's own blue stays out of
/// it. The light theme has deeper ones of its own: the bright ones would hardly show on it, and just
/// darkening them makes them muddy and alike. With this many types colour alone can't tell them all apart, so wherever it matters there's
/// an icon or a name next to it.
pub(crate) fn kind_color(kind: Kind, light: f32) -> Color32 {
    let (on_dark, on_light) = match kind {
        Kind::Drums => (0xe8a55a, 0xb5651d),
        Kind::Kick => (0xff4d5e, 0xd40b33),
        Kind::Snare => (0xff8a3d, 0xe96500),
        Kind::Clap => (0xff8cc6, 0xe34a93),
        Kind::Hat => (0xffe14d, 0xa87e00),
        Kind::ClosedHat => (0xffe14d, 0xa87e00),
        Kind::OpenHat => (0x5fc95a, 0x2b9a2b),
        Kind::Cymbal => (0x1faf8f, 0x00876a),
        Kind::Crash => (0x18a085, 0x007560),
        Kind::Ride => (0x55cfb0, 0x0a9a7c),
        Kind::Percussion => (0xc98f4e, 0x8a5a14),
        Kind::DrumLoop => (0xa89080, 0x8a5a44),
        Kind::Break => (0x917a6a, 0x55301f),
        Kind::TopLoop => (0xc7b29f, 0xb0795a),
        Kind::Fill => (0xb59a7a, 0x94702c),
        Kind::Bass => (0x8c6cff, 0x6a3df5),
        Kind::Sub => (0x6b52f0, 0x3d22c9),
        Kind::Melodic => (0x2fc4e0, 0x0090b3),
        Kind::Synth => (0x3bd1e6, 0x0092b8),
        Kind::Keys => (0x9adcf2, 0x5583d8),
        Kind::Guitar => (0x3fa7b8, 0x006a80),
        Kind::Orchestral => (0x74aedb, 0x2a529c),
        Kind::Vocal => (0xdb6ceb, 0xa31fc4),
        Kind::Sung => (0xff62c4, 0xd6189a),
        Kind::Spoken => (0xc7a4ff, 0x8a63d2),
        Kind::Chop => (0xee9bf7, 0xcf5fe0),
        Kind::Vocoder => (0xa94fc9, 0x6f1a8c),
        Kind::Effect => (0x8fa3bd, 0x5b7391),
        Kind::Riser => (0xb4c4d9, 0x7a88bd),
        Kind::Downlifter => (0x6f829c, 0x3f5878),
        Kind::Impact => (0xa0a8b8, 0x66708a),
        Kind::Reverse => (0x7c93a8, 0x4d7288),
        Kind::Ambience => (0x5e7a8c, 0x2f5a6c),
    };
    let color = |rgb: u32| Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
    lerp_color(color(on_dark), color(on_light), light)
}

/// The twelve notes around the colour wheel, a fifth apart next to each other, so keys that go
/// together look alike.
pub(crate) fn note_color(root: u8, light: f32) -> Color32 {
    let position = (root as u32 * 7 % 12) as f32 / 12.0;
    lerp_color(hue(position, 0.62, 0.98), deep(position, 0.95, 0.2), light)
}

/// From low to high for a measured property: one hue, further and further from the background.
pub(crate) fn ramp_color(t: f32, light: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let dark = if t < 0.5 {
        lerp_color(Color32::from_rgb(34, 72, 112), Color32::from_rgb(64, 158, 245), t * 2.0)
    } else {
        lerp_color(Color32::from_rgb(64, 158, 245), Color32::from_rgb(222, 240, 255), t * 2.0 - 1.0)
    };
    let on_light = lerp_color(Color32::from_rgb(96, 164, 222), Color32::from_rgb(8, 24, 74), t);
    lerp_color(dark, on_light, light)
}

/// A colour for each pack, spread around the wheel by the golden ratio.
pub(crate) fn pack_color(index: usize, light: f32) -> Color32 {
    let at = (index as f32 * 0.618_034).fract();
    let (saturation, brightness) = ([0.6, 0.7, 0.42][index / 3 % 3], [0.98, 0.78, 0.9][index % 3]);
    let on_light = deep(at, [0.92, 1.0, 0.72][index / 3 % 3], [0.24, 0.09, 0.16][index % 3]);
    lerp_color(hue(at, saturation, brightness), on_light, light)
}

fn hue(h: f32, s: f32, v: f32) -> Color32 {
    eframe::egui::ecolor::Hsva::new(h, s, v, 1.0).into()
}

/// The colour with this hue and saturation that's as bright as `luminance` (0 to 1), as measured for
/// contrast. Yellow has to get a lot darker for that, and blue hardly.
fn deep(h: f32, s: f32, luminance: f32) -> Color32 {
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..12 {
        let middle = (low + high) / 2.0;
        if self::luminance(hue(h, s, middle)) < luminance { low = middle } else { high = middle }
    }
    hue(h, s, low)
}

fn luminance(color: Color32) -> f32 {
    let color = eframe::egui::Rgba::from(color);
    0.2126 * color.r() + 0.7152 * color.g() + 0.0722 * color.b()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
        a.max(b) / a.min(b)
    }

    /// How different two colours look, in Oklab. Below about 2 they're the same to most people.
    fn difference(a: Color32, b: Color32) -> f32 {
        let lab = |color: Color32| {
            let c = eframe::egui::Rgba::from(color);
            let l = (0.412_221_5 * c.r() + 0.536_332_5 * c.g() + 0.051_446 * c.b()).cbrt();
            let m = (0.211_903_5 * c.r() + 0.680_699_5 * c.g() + 0.107_397 * c.b()).cbrt();
            let s = (0.088_302_5 * c.r() + 0.281_718_8 * c.g() + 0.629_978_7 * c.b()).cbrt();
            [0.210_454_3 * l + 0.793_617_8 * m - 0.004_072 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904 * l + 0.782_771_8 * m - 0.808_675_8 * s]
        };
        let (a, b) = (lab(a), lab(b));
        100.0 * a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt()
    }

    #[test]
    fn sounds_show_up_on_both_themes() {
        for (theme, light) in [(DARK, 0.0), (LIGHT, 1.0)] {
            let clear = |color: Color32, what: String| {
                let contrast = contrast(color, theme.panel);
                assert!(contrast >= 2.6 + 0.35 * light, "{what} has a contrast of {contrast:.2}, light: {light}");
            };
            Kind::ALL.iter().for_each(|kind| clear(kind_color(*kind, light), format!("{kind:?}")));
            (0..12).for_each(|note| clear(note_color(note, light), format!("note {note}")));
            (0..90).for_each(|pack| clear(pack_color(pack, light), format!("pack {pack}")));
        }
    }

    #[test]
    fn types_next_to_each_other_on_the_map_look_different() {
        use Kind::*;
        let neighbours = [
            (Kick, Snare), (Snare, Clap), (Snare, Percussion), (Clap, Percussion), (ClosedHat, OpenHat), (OpenHat, Ride), (Ride, Crash),
            (OpenHat, Crash), (DrumLoop, TopLoop), (DrumLoop, Break), (DrumLoop, Fill), (TopLoop, Fill), (Fill, Break), (TopLoop, Break),
            (Sub, Bass), (Bass, Synth), (Synth, Keys), (Synth, Guitar), (Keys, Guitar), (Keys, Orchestral), (Synth, Effect), (Vocal, Sung),
            (Vocal, Spoken), (Vocal, Chop), (Sung, Chop), (Vocal, Vocoder), (Spoken, Bass), (Spoken, Chop), (Riser, Impact),
            (Riser, Downlifter), (Effect, Ambience), (Riser, Synth), (Percussion, Synth),
        ];
        for (a, b) in neighbours {
            let difference = difference(kind_color(a, 1.0), kind_color(b, 1.0));
            assert!(difference >= 7.0, "{a:?} and {b:?} differ by {difference:.1}");
        }
    }

    #[test]
    fn text_is_readable_on_what_its_on() {
        let t = LIGHT;
        for (what, ink, under) in [
            ("text", t.text, t.field), ("dim text", t.text_dim, t.panel), ("dim text on controls", t.text_dim, t.field),
            ("text on the accent", t.on_accent, t.accent),
        ] {
            assert!(contrast(ink, under) >= 4.5, "{what}: {:.2}", contrast(ink, under));
        }
        assert!(contrast(t.accent, t.panel) >= 3.0 && contrast(t.warning, t.panel) >= 3.0);
        let off = lerp_color(t.panel, t.text, t.faded(0.35));
        assert!(contrast(off, t.panel) >= 4.5, "switched off: {:.2}", contrast(off, t.panel));
        assert_eq!(DARK.faded(0.35), 0.35);
        // The numbers on sliders are partly on the accent.
        assert!(contrast(t.text, t.accent) >= 3.0);
    }
}
