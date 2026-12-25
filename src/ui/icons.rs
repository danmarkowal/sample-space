//! Icons, drawn with lines on a 16 by 16 grid so they're sharp at any size and take any colour.

use std::f32::consts::{PI, TAU};

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, vec2};

use crate::classify::taxonomy::Kind;
use crate::library::Trait;

struct Pen<'a> {
    painter: &'a Painter,
    origin: Pos2,
    scale: f32,
    color: Color32,
}

impl<'a> Pen<'a> {
    fn new(painter: &'a Painter, rect: Rect, color: Color32) -> Self {
        Self { painter, origin: rect.min, scale: rect.width() / 16.0, color }
    }

    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.scale
    }

    fn stroke(&self) -> Stroke {
        Stroke::new((1.4 * self.scale).max(1.0), self.color)
    }

    fn line(&self, points: &[(f32, f32)]) {
        self.painter.add(Shape::line(points.iter().map(|(x, y)| self.at(*x, *y)).collect(), self.stroke()));
    }

    fn shape(&self, points: &[(f32, f32)]) {
        self.painter.add(Shape::closed_line(points.iter().map(|(x, y)| self.at(*x, *y)).collect(), self.stroke()));
    }

    fn solid(&self, points: &[(f32, f32)]) {
        let points = points.iter().map(|(x, y)| self.at(*x, *y)).collect();
        self.painter.add(Shape::convex_polygon(points, self.color, Stroke::NONE));
    }

    fn circle(&self, x: f32, y: f32, r: f32) {
        self.painter.circle_stroke(self.at(x, y), r * self.scale, self.stroke());
    }

    fn dot(&self, x: f32, y: f32, r: f32) {
        self.painter.circle_filled(self.at(x, y), r * self.scale, self.color);
    }

    /// An elliptical arc; angles in turns, clockwise from the right.
    fn arc(&self, x: f32, y: f32, rx: f32, ry: f32, from: f32, to: f32) {
        let points: Vec<(f32, f32)> = (0..=18)
            .map(|i| {
                let angle = TAU * (from + (to - from) * i as f32 / 18.0);
                (x + rx * angle.cos(), y + ry * angle.sin())
            })
            .collect();
        self.line(&points);
    }

    /// `y(t)` drawn from left to right, `t` going from 0 to 1.
    fn curve(&self, from: f32, to: f32, y: impl Fn(f32) -> f32) {
        let points: Vec<(f32, f32)> = (0..=24)
            .map(|i| {
                let t = i as f32 / 24.0;
                (from + (to - from) * t, y(t))
            })
            .collect();
        self.line(&points);
    }

    /// A drum seen from the side, a bit from above.
    fn drum(&self, top: f32, bottom: f32, half: f32) {
        self.arc(8.0, top, half, 2.0, 0.0, 1.0);
        self.line(&[(8.0 - half, top), (8.0 - half, bottom)]);
        self.line(&[(8.0 + half, top), (8.0 + half, bottom)]);
        self.arc(8.0, bottom, half, 2.0, 0.0, 0.5);
    }
}

/// Bars that skip and break off.
fn glitch(p: &Pen) {
    p.line(&[(1.0, 4.0), (9.0, 4.0)]);
    p.line(&[(6.0, 8.0), (15.0, 8.0)]);
    p.line(&[(2.6, 12.0), (7.0, 12.0)]);
    p.line(&[(10.0, 12.0), (12.0, 12.0)]);
    p.line(&[(12.0, 4.0), (13.4, 4.0)]);
    p.line(&[(1.6, 8.0), (3.0, 8.0)]);
}

pub(crate) fn kind(painter: &Painter, rect: Rect, kind: Kind, color: Color32) {
    let p = Pen::new(painter, rect, color);
    match kind {
        Kind::Drums => {
            p.drum(7.0, 12.0, 5.5);
            p.line(&[(3.0, 1.5), (7.0, 5.5)]);
            p.line(&[(13.0, 1.5), (9.0, 5.5)]);
        }
        // The front of a bass drum, with its feet.
        Kind::Kick => {
            p.circle(8.0, 7.5, 5.7);
            p.dot(8.0, 7.5, 1.8);
            p.line(&[(4.0, 11.8), (2.6, 14.6)]);
            p.line(&[(12.0, 11.8), (13.4, 14.6)]);
        }
        Kind::Snare => {
            p.drum(5.0, 11.5, 6.2);
            p.line(&[(4.5, 7.2), (4.5, 13.2)]);
            p.line(&[(8.0, 7.6), (8.0, 13.6)]);
            p.line(&[(11.5, 7.2), (11.5, 13.2)]);
        }
        // Two hands and the sound between them.
        Kind::Clap => {
            p.line(&[(2.0, 14.0), (6.8, 5.8)]);
            p.line(&[(14.0, 14.0), (9.2, 5.8)]);
            p.line(&[(4.8, 14.6), (8.0, 9.0), (11.2, 14.6)]);
            p.line(&[(8.0, 1.0), (8.0, 3.4)]);
            p.line(&[(3.8, 2.2), (5.0, 4.0)]);
            p.line(&[(12.2, 2.2), (11.0, 4.0)]);
        }
        Kind::Hat => hat(&p, 1.4),
        Kind::ClosedHat => hat(&p, 0.0),
        Kind::OpenHat => hat(&p, 3.2),
        Kind::Cymbal => cymbal(&p, 0.0),
        Kind::Crash => {
            cymbal(&p, -0.12);
            p.line(&[(3.0, 1.2), (4.2, 3.2)]);
            p.line(&[(8.4, 0.6), (8.4, 2.8)]);
            p.line(&[(13.4, 1.6), (12.2, 3.4)]);
        }
        Kind::Ride => {
            cymbal(&p, 0.0);
            p.line(&[(14.6, 1.0), (10.4, 5.4)]);
            p.dot(10.4, 5.4, 1.2);
        }
        // A cowbell.
        Kind::Percussion => {
            p.shape(&[(5.6, 4.0), (10.4, 4.0), (13.4, 13.5), (2.6, 13.5)]);
            p.line(&[(6.5, 4.0), (6.5, 1.6), (9.5, 1.6), (9.5, 4.0)]);
        }
        Kind::DrumLoop => {
            repeat(&p);
            p.dot(8.0, 8.0, 1.8);
        }
        Kind::Break => {
            repeat(&p);
            p.line(&[(8.8, 5.0), (6.8, 8.2), (9.2, 8.2), (7.2, 11.4)]);
        }
        Kind::TopLoop => {
            repeat(&p);
            p.line(&[(5.4, 7.2), (10.6, 7.2)]);
            p.line(&[(5.4, 9.2), (10.6, 9.2)]);
        }
        Kind::Fill => {
            for (x, top) in [(2.5, 11.0), (6.2, 8.0), (9.8, 5.0), (13.5, 2.0)] {
                p.line(&[(x, 14.0), (x, top)]);
            }
        }
        Kind::Bass => p.curve(1.0, 15.0, |t| 8.0 - 5.4 * (t * TAU).sin()),
        Kind::Sub => {
            p.curve(1.0, 15.0, |t| 6.4 - 4.0 * (t * TAU).sin());
            p.line(&[(3.0, 14.0), (13.0, 14.0)]);
        }
        // Two joined notes.
        Kind::Melodic => {
            p.line(&[(5.4, 12.2), (5.4, 3.4), (13.2, 1.8), (13.2, 10.6)]);
            p.dot(3.8, 12.4, 2.2);
            p.dot(11.6, 10.8, 2.2);
        }
        Kind::Synth => p.line(&[(1.0, 11.5), (5.5, 3.5), (5.5, 12.5), (10.0, 3.5), (10.0, 12.5), (14.5, 3.5), (14.5, 11.5)]),
        Kind::Keys => {
            p.shape(&[(1.5, 3.0), (14.5, 3.0), (14.5, 13.0), (1.5, 13.0)]);
            for x in [5.8, 10.2] {
                p.line(&[(x, 9.0), (x, 13.0)]);
                p.solid(&[(x - 1.2, 3.0), (x + 1.2, 3.0), (x + 1.2, 9.0), (x - 1.2, 9.0)]);
            }
        }
        Kind::Guitar => {
            p.circle(5.0, 11.0, 3.9);
            p.dot(5.0, 11.0, 1.2);
            p.line(&[(7.8, 8.2), (13.4, 2.6)]);
            p.line(&[(12.0, 1.4), (14.6, 4.0)]);
        }
        Kind::Orchestral => {
            for (i, x) in [4.0, 8.0, 12.0].into_iter().enumerate() {
                p.line(&[(x, 1.5), (x, 14.5)]);
                p.dot(x, 5.0 + 3.0 * i as f32, 1.4);
            }
        }
        Kind::Vocal => {
            p.line(&[(5.4, 4.2), (5.4, 7.6)]);
            p.line(&[(10.6, 4.2), (10.6, 7.6)]);
            p.arc(8.0, 4.0, 2.6, 2.6, 0.5, 1.0);
            p.arc(8.0, 7.6, 2.6, 2.6, 0.0, 0.5);
            p.arc(8.0, 7.6, 5.0, 4.8, 0.0, 0.5);
            p.line(&[(8.0, 12.4), (8.0, 15.0)]);
        }
        // The microphone with a note next to it.
        Kind::Sung => {
            p.line(&[(2.9, 4.0), (2.9, 7.4)]);
            p.line(&[(7.1, 4.0), (7.1, 7.4)]);
            p.arc(5.0, 3.9, 2.1, 2.1, 0.5, 1.0);
            p.arc(5.0, 7.4, 2.1, 2.1, 0.0, 0.5);
            p.arc(5.0, 7.4, 4.0, 4.4, 0.0, 0.5);
            p.line(&[(5.0, 11.8), (5.0, 14.6)]);
            p.line(&[(13.0, 11.6), (13.0, 4.4), (15.4, 6.6)]);
            p.dot(11.6, 11.8, 1.7);
        }
        Kind::Spoken => {
            p.shape(&[(1.6, 2.6), (14.4, 2.6), (14.4, 11.0), (7.4, 11.0), (4.2, 14.4), (4.2, 11.0), (1.6, 11.0)]);
            p.line(&[(4.8, 5.6), (11.2, 5.6)]);
            p.line(&[(4.8, 8.2), (9.2, 8.2)]);
        }
        Kind::Chop => {
            for (x, h) in [(2.0, 3.0), (5.0, 5.4), (11.0, 5.4), (14.0, 3.0)] {
                p.line(&[(x, 8.0 - h), (x, 8.0 + h)]);
            }
            for y in [2.0, 6.0, 10.0, 14.0] {
                p.dot(8.0, y, 0.8);
            }
        }
        Kind::Vocoder => {
            p.shape(&[(2.5, 5.0), (13.5, 5.0), (13.5, 13.5), (2.5, 13.5)]);
            p.dot(5.8, 8.2, 1.1);
            p.dot(10.2, 8.2, 1.1);
            p.line(&[(5.2, 11.2), (10.8, 11.2)]);
            p.line(&[(8.0, 5.0), (8.0, 1.8)]);
        }
        Kind::Effect => sparkle(&p, 8.0, 8.0, 6.4),
        Kind::Riser => {
            p.curve(1.5, 13.6, |t| 13.8 - 11.0 * t * t);
            p.line(&[(9.6, 2.6), (13.8, 2.4), (14.2, 6.6)]);
        }
        Kind::Downlifter => {
            p.curve(1.5, 13.6, |t| 2.2 + 11.0 * t.sqrt());
            p.line(&[(10.0, 14.0), (14.0, 13.6), (13.4, 9.6)]);
        }
        Kind::Impact => {
            for i in 0..8 {
                let direction = Vec2::angled(TAU * i as f32 / 8.0);
                let reach = if i % 2 == 0 { 6.8 } else { 5.2 };
                p.line(&[(8.0 + direction.x * 3.0, 8.0 + direction.y * 3.0), (8.0 + direction.x * reach, 8.0 + direction.y * reach)]);
            }
            p.dot(8.0, 8.0, 1.4);
        }
        Kind::Reverse => {
            p.line(&[(14.5, 3.0), (1.5, 8.0), (14.5, 13.0)]);
            p.line(&[(14.5, 3.0), (14.5, 13.0)]);
        }
        Kind::Ambience => {
            for (y, shift) in [(4.0, 0.0), (8.0, 0.4), (12.0, 0.0)] {
                p.curve(1.0, 15.0, |t| y - 1.4 * ((t * 1.5 + shift) * TAU).sin());
            }
        }
    }
}

/// Two cymbals on a stand, `gap` apart.
fn hat(p: &Pen, gap: f32) {
    let middle = 6.4;
    p.arc(8.0, middle - gap / 2.0, 6.6, 2.4, 0.5, 1.0);
    p.line(&[(1.4, middle - gap / 2.0), (14.6, middle - gap / 2.0)]);
    let lower = middle + gap / 2.0 + if gap == 0.0 { 0.0 } else { 0.6 };
    p.arc(8.0, lower, 6.6, 2.4, 0.0, 0.5);
    if gap > 0.0 {
        p.line(&[(1.4, lower), (14.6, lower)]);
    }
    p.line(&[(8.0, lower + 2.4), (8.0, 15.0)]);
    p.line(&[(8.0, 1.4), (8.0, middle - gap / 2.0 - 2.4)]);
}

fn cymbal(p: &Pen, tilt: f32) {
    let points: Vec<(f32, f32)> = (0..=24)
        .map(|i| {
            let angle = TAU * i as f32 / 24.0;
            let v = vec2(6.6 * angle.cos(), 1.9 * angle.sin());
            let (sin, cos) = (tilt * TAU / 2.0).sin_cos();
            (8.0 + v.x * cos - v.y * sin, 6.4 + v.x * sin + v.y * cos)
        })
        .collect();
    p.shape(&points);
    p.line(&[(8.0, 8.4), (8.0, 15.0)]);
    p.line(&[(5.0, 15.0), (11.0, 15.0)]);
}

/// Most of a circle with an arrow head: it goes around.
fn repeat(p: &Pen) {
    p.arc(8.0, 8.0, 6.2, 6.2, -0.16, 0.7);
    p.line(&[(8.2, 0.0), (11.4, 2.8), (7.6, 4.4)]);
}

fn sparkle(p: &Pen, x: f32, y: f32, r: f32) {
    let points: Vec<(f32, f32)> = (0..8)
        .map(|i| {
            let direction = Vec2::angled(TAU * i as f32 / 8.0 - PI / 2.0);
            let reach = if i % 2 == 0 { r } else { r * 0.34 };
            (x + direction.x * reach, y + direction.y * reach)
        })
        .collect();
    p.shape(&points);
}

pub(crate) fn character(painter: &Painter, rect: Rect, what: Trait, color: Color32) {
    let p = Pen::new(painter, rect, color);
    match what {
        Trait::Tonal => p.curve(1.0, 15.0, |t| 8.0 - 4.6 * (t * 2.0 * TAU).sin()),
        Trait::Atonal => {
            for (x, y) in [(3.0, 4.0), (8.4, 2.6), (12.8, 5.8), (5.2, 9.0), (10.2, 9.6), (2.8, 13.0), (13.4, 13.0), (7.6, 13.6)] {
                p.dot(x, y, 1.2);
            }
        }
        Trait::Chromatic => p.line(&[(1.0, 14.0), (4.0, 14.0), (4.0, 10.6), (7.0, 10.6), (7.0, 7.2), (10.0, 7.2), (10.0, 3.8), (15.0, 3.8)]),
        Trait::Noisy => { Pen::new(painter, rect, color).line(&[(1.0, 8.0), (2.6, 4.2), (4.0, 11.4), (5.6, 2.6), (7.2, 13.0), (8.8, 4.0), (10.4, 11.8), (12.0, 5.2), (13.4, 9.8), (15.0, 8.0)]) }
        Trait::Glitchy => glitch(&Pen::new(painter, rect, color)),
        Trait::Evolving => p.curve(1.0, 15.0, |t| 8.0 - 6.0 * t * (t * t * 3.5 * TAU).sin()),
        Trait::Punchy => p.line(&[(1.0, 13.6), (3.6, 13.6), (5.2, 1.8), (7.4, 10.0), (10.0, 12.4), (15.0, 13.6)]),
        Trait::Soft => p.curve(1.0, 15.0, |t| 13.0 - 9.0 * (t * PI).sin().powi(2)),
        Trait::Bright => {
            p.circle(8.0, 8.0, 3.0);
            for i in 0..8 {
                let d = Vec2::angled(TAU * i as f32 / 8.0);
                p.line(&[(8.0 + d.x * 5.0, 8.0 + d.y * 5.0), (8.0 + d.x * 7.0, 8.0 + d.y * 7.0)]);
            }
        }
        Trait::Dark => {
            p.arc(8.0, 8.0, 6.2, 6.2, 0.06, 0.70);
            p.arc(11.4, 4.8, 5.4, 5.4, 0.165, 0.60);
        }
        Trait::Wide => {
            p.line(&[(8.0, 3.0), (8.0, 13.0)]);
            p.line(&[(5.6, 8.0), (1.2, 8.0)]);
            p.line(&[(3.6, 5.4), (1.2, 8.0), (3.6, 10.6)]);
            p.line(&[(10.4, 8.0), (14.8, 8.0)]);
            p.line(&[(12.4, 5.4), (14.8, 8.0), (12.4, 10.6)]);
        }
        // One that's off on its own.
        Trait::Rare => {
            for (x, y) in [(2.8, 13.2), (6.0, 11.6), (3.2, 9.6), (6.8, 14.4)] {
                p.dot(x, y, 1.1);
            }
            sparkle(&p, 11.2, 5.0, 4.4);
        }
    }
}

pub(crate) fn heart(painter: &Painter, rect: Rect, color: Color32, filled: f32) {
    let p = Pen::new(painter, rect, color);
    let points: Vec<(f32, f32)> = (0..=32)
        // The curve crawls near the dip and the tip, where points on top of each other make spikes.
        .filter(|i| ![1, 2, 14, 15, 17, 18, 30, 31].contains(i))
        .map(|i| {
            let t = TAU * i as f32 / 32.0;
            let x = 16.0 * t.sin().powi(3);
            let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            (8.0 + x * 0.42, 7.4 - y * 0.42)
        })
        .collect();
    let tip = points.len() / 2;
    if filled > 0.0 {
        // Two convex halves, since the whole isn't.
        let fill = color.gamma_multiply(filled);
        for half in [&points[..=tip], &points[tip..]] {
            let points = half.iter().map(|(x, y)| p.at(*x, *y)).collect();
            painter.add(Shape::convex_polygon(points, fill, Stroke::NONE));
        }
    }
    p.line(&points);
}

/// A window with a panel at its left or right side, which is filled in when it's open.
pub(crate) fn side_panel(painter: &Painter, rect: Rect, color: Color32, right: bool, open: f32) {
    let p = Pen::new(painter, rect, color);
    let x = |x: f32| if right { 16.0 - x } else { x };
    let part = [p.at(x(1.5), 2.8), p.at(x(6.2), 13.2)];
    painter.rect_filled(Rect::from_two_pos(part[0], part[1]), 0.0, color.gamma_multiply(0.5 * open));
    p.shape(&[(1.5, 2.8), (14.5, 2.8), (14.5, 13.2), (1.5, 13.2)]);
    p.line(&[(x(6.2), 2.8), (x(6.2), 13.2)]);
}

macro_rules! simple_icons {
    ($($(#[$note:meta])* $name:ident: $pen:ident $body:block)*) => {
        $($(#[$note])* pub(crate) fn $name(painter: &Painter, rect: Rect, color: Color32) {
            let $pen = Pen::new(painter, rect, color);
            $body
        })*
    };
}

simple_icons! {
    search: p {
        p.circle(6.6, 6.6, 4.6);
        p.line(&[(10.0, 10.0), (14.4, 14.4)]);
    }
    plus: p {
        p.line(&[(8.0, 2.6), (8.0, 13.4)]);
        p.line(&[(2.6, 8.0), (13.4, 8.0)]);
    }
    minus: p { p.line(&[(2.6, 8.0), (13.4, 8.0)]); }
    cross: p {
        p.line(&[(3.6, 3.6), (12.4, 12.4)]);
        p.line(&[(12.4, 3.6), (3.6, 12.4)]);
    }
    /// An arrow that goes round: look again.
    refresh: p {
        let round = (0..=20).map(|i| TAU * (0.08 + 0.82 * i as f32 / 20.0)).map(|a| (8.0 + 5.4 * a.cos(), 8.0 + 5.4 * a.sin()));
        p.line(&round.collect::<Vec<_>>());
        p.line(&[(13.0, 1.4), (12.6, 5.0), (9.0, 4.8)]);
    }
    /// Corners of a frame: show everything.
    fit: p {
        for (x, y, dx, dy) in [(2.0, 2.0, 1.0, 1.0), (14.0, 2.0, -1.0, 1.0), (2.0, 14.0, 1.0, -1.0), (14.0, 14.0, -1.0, -1.0)] {
            p.line(&[(x + 4.0 * dx, y), (x, y), (x, y + 4.0 * dy)]);
        }
    }
    folder: p {
        p.shape(&[(1.5, 3.4), (6.2, 3.4), (7.8, 5.4), (14.5, 5.4), (14.5, 13.2), (1.5, 13.2)]);
    }
    /// An eye with a line through it.
    hidden: p {
        p.arc(8.0, 11.4, 7.6, 7.4, 0.58, 0.92);
        p.arc(8.0, 4.6, 7.6, 7.4, 0.08, 0.42);
        p.line(&[(3.0, 13.6), (13.0, 2.4)]);
    }
    /// An arrow rising out of a tray: drag this out.
    drag_out: p {
        p.line(&[(2.0, 7.5), (2.0, 14.0), (14.0, 14.0), (14.0, 7.5)]);
        p.line(&[(8.0, 10.5), (8.0, 1.5)]);
        p.line(&[(4.5, 5.0), (8.0, 1.5), (11.5, 5.0)]);
    }
    copy: p {
        p.shape(&[(5.4, 5.4), (14.0, 5.4), (14.0, 14.0), (5.4, 14.0)]);
        p.line(&[(3.6, 10.6), (2.0, 10.6), (2.0, 2.0), (10.6, 2.0), (10.6, 3.6)]);
    }
    /// A tray with an arrow going in: save copies here.
    save: p {
        p.line(&[(2.0, 9.5), (2.0, 14.0), (14.0, 14.0), (14.0, 9.5)]);
        p.line(&[(8.0, 1.5), (8.0, 10.5)]);
        p.line(&[(4.5, 7.0), (8.0, 10.5), (11.5, 7.0)]);
    }
    left: p { p.line(&[(10.4, 2.8), (5.2, 8.0), (10.4, 13.2)]); }
    right: p { p.line(&[(5.6, 2.8), (10.8, 8.0), (5.6, 13.2)]); }
    /// An arrow that turns back to the left.
    undo: p {
        let bend = (0..=14).map(|i| TAU * (i as f32 / 28.0 - 0.25)).map(|a| (10.0 + 4.0 * a.cos(), 9.4 + 4.0 * a.sin()));
        let path: Vec<(f32, f32)> = std::iter::once((2.2, 5.4)).chain(bend).chain([(5.4, 13.4)]).collect();
        p.line(&path);
        p.line(&[(5.6, 2.0), (2.2, 5.4), (5.6, 8.8)]);
    }
    /// Steps that wander off.
    walk: p {
        p.line(&[(2.4, 13.0), (5.8, 8.6), (9.4, 10.4), (13.2, 3.6)]);
        p.dot(2.4, 13.0, 1.7);
        p.dot(5.8, 8.6, 1.7);
        p.dot(9.4, 10.4, 1.7);
        p.dot(13.2, 3.6, 2.4);
    }
    /// A die.
    surprise: p {
        p.shape(&[(2.0, 2.0), (14.0, 2.0), (14.0, 14.0), (2.0, 14.0)]);
        p.dot(5.4, 5.4, 1.3);
        p.dot(10.6, 5.4, 1.3);
        p.dot(8.0, 8.0, 1.3);
        p.dot(5.4, 10.6, 1.3);
        p.dot(10.6, 10.6, 1.3);
    }
    reveal: p {
        folder(p.painter, Rect::from_min_size(p.origin, Vec2::splat(16.0 * p.scale)), p.color);
        p.circle(8.0, 9.4, 1.8);
    }
}
