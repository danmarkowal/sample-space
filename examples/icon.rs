//! Draws the app's icon: `cargo run --release --example icon assets/icon.png`.

use sample_space::platform::Picture;

const SIZE: usize = 1024;

/// Groups of sounds: where, how wide, how they're bent out of shape, and their color.
const BLOBS: [((f32, f32), f32, f32, [u8; 3]); 5] = [
    ((0.300, 0.330), 0.118, 0.4, [0xff, 0x4d, 0x5e]),
    ((0.685, 0.300), 0.098, 2.1, [0x2f, 0xc4, 0xe0]),
    ((0.265, 0.665), 0.088, 4.0, [0xff, 0x9a, 0x3d]),
    ((0.490, 0.745), 0.070, 1.2, [0xff, 0xe1, 0x4d]),
    ((0.700, 0.640), 0.128, 5.2, [0xb4, 0x6c, 0xf5]),
];
/// A walk from one to another.
const WALK: [(f32, f32); 4] = [(0.300, 0.330), (0.430, 0.545), (0.560, 0.435), (0.700, 0.640)];

fn main() {
    let line = |p: (f32, f32), a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
    };
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let soft = |distance: f32| (0.5 - distance * SIZE as f32).clamp(0.0, 1.0);
    for (i, pixel) in rgba.chunks_mut(4).enumerate() {
        let p = ((i % SIZE) as f32 / SIZE as f32, (i / SIZE) as f32 / SIZE as f32);
        // The plate, with the margins and corners macOS icons have. With other ones, macOS 26 puts
        // the icon on a grey plate of its own.
        let (half, round) = (412.0 / 1024.0, 185.4 / 1024.0);
        let (dx, dy) = (((p.0 - 0.5).abs() - half + round).max(0.0), ((p.1 - 0.5).abs() - half + round).max(0.0));
        let plate = soft(dx.hypot(dy) - round);
        let mut color = [0x1c as f32 + 14.0 * (1.0 - p.1); 3];
        let mut paint = |ink: [u8; 3], cover: f32| {
            color.iter_mut().zip(ink).for_each(|(c, ink)| *c += (ink as f32 - *c) * cover);
        };
        for (at, width, turn, ink) in BLOBS {
            let (dx, dy) = (p.0 - at.0, p.1 - at.1);
            let angle = dy.atan2(dx);
            // Not quite round, like the groups on the map.
            let edge = width * (1.0 + 0.055 * (2.0 * angle + turn).sin() + 0.045 * (3.0 * angle - turn).sin());
            paint(ink, soft(dx.hypot(dy) - edge));
        }
        for pair in WALK.windows(2) {
            paint([255; 3], soft(line(p, pair[0], pair[1]) - 0.017));
        }
        for at in WALK {
            paint([255; 3], soft((p.0 - at.0).hypot(p.1 - at.1) - 0.040));
        }
        for (channel, value) in color.iter().chain(&[255.0]).enumerate() {
            pixel[channel] = (value * plate).round() as u8;
        }
    }
    let path = std::env::args().nth(1).expect("say where the icon should go");
    std::fs::write(path, Picture { width: SIZE, height: SIZE, rgba }.png()).expect("the icon can be written");
}
