//! What the window toolkit doesn't provide: dragging files into other apps, putting files on the
//! clipboard, and showing them in the file manager.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as system;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

#[cfg(not(any(target_os = "macos", windows)))]
mod unsupported;
#[cfg(not(any(target_os = "macos", windows)))]
use unsupported as system;

/// Drags `files` out of the window, with `picture` under the pointer. Has to be called on the main
/// thread while the mouse button is down.
pub use system::start_drag;
/// Where the pointer is in the window, from the top left in the system's points. The window toolkit
/// doesn't tell while something from another app is dragged over it. `None` if there's no telling.
pub use system::pointer;
/// Leaves moving the window to the interface. Only macOS needs to be told.
#[cfg(target_os = "macos")]
pub use system::keep_still;
/// Puts files on the clipboard, like the file manager does.
pub use system::copy_files;

#[derive(Debug)]
pub enum PlatformError {
    /// The mouse button was released before the drag could start.
    ButtonReleased,
    Failed(String),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlatformError::ButtonReleased => write!(f, "the mouse button was released"),
            PlatformError::Failed(reason) => write!(f, "{reason}"),
        }
    }
}

impl PlatformError {
    fn new(reason: impl Into<String>) -> Self {
        PlatformError::Failed(reason.into())
    }
}

/// Tells whether a drag is on. The system runs it, and says when it's over.
#[derive(Clone, Default)]
pub struct DragTracker(Arc<AtomicBool>);

impl DragTracker {
    pub fn is_active(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    fn set(&self, active: bool) {
        self.0.store(active, Ordering::Release);
    }
}

/// An image with premultiplied alpha, two pixels to a point.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// The picture as a PNG file, without compression.
    pub fn png(&self) -> Vec<u8> {
        let mut raw = Vec::with_capacity(self.rgba.len() + self.height);
        for row in self.rgba.chunks(self.width * 4) {
            raw.push(0);
            for pixel in row.chunks(4) {
                // PNG wants the colors without the alpha multiplied in.
                let alpha = pixel[3].max(1) as u32;
                raw.extend(pixel[..3].iter().map(|v| (*v as u32 * 255 / alpha).min(255) as u8));
                raw.push(pixel[3]);
            }
        }
        let mut data = vec![0x78, 0x01];
        let mut blocks = raw.chunks(65_535).peekable();
        while let Some(block) = blocks.next() {
            data.push(blocks.peek().is_none() as u8);
            data.extend((block.len() as u16).to_le_bytes());
            data.extend((!(block.len() as u16)).to_le_bytes());
            data.extend(block);
        }
        let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), v| ((a + *v as u32) % 65_521, (b + a + *v as u32) % 65_521));
        data.extend((b << 16 | a).to_be_bytes());

        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |name: &[u8; 4], content: &[u8]| {
            out.extend((content.len() as u32).to_be_bytes());
            let start = out.len();
            out.extend(name);
            out.extend(content);
            let crc = !out[start..].iter().fold(!0u32, |crc, byte| {
                (0..8).fold(crc ^ *byte as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 })
            });
            out.extend(crc.to_be_bytes());
        };
        let mut header = Vec::new();
        header.extend((self.width as u32).to_be_bytes());
        header.extend((self.height as u32).to_be_bytes());
        header.extend([8, 6, 0, 0, 0]);
        chunk(b"IHDR", &header);
        chunk(b"IDAT", &data);
        chunk(b"IEND", &[]);
        out
    }
}

/// A card with a sample's waveform, and more cards behind it if there are several.
pub fn drag_picture(color: [u8; 3], wave: &[u8], files: usize) -> Picture {
    const CARD: (i32, i32) = (264, 76);
    const STEP: i32 = 10;
    let behind = files.saturating_sub(1).min(2) as i32;
    let (width, height) = (CARD.0 + behind * STEP, CARD.1 + behind * STEP);
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    // How much of a pixel a card with round corners covers.
    let inside = |x: f32, y: f32| {
        let (w, h, r) = (CARD.0 as f32 / 2.0, CARD.1 as f32 / 2.0, 12.0);
        let (dx, dy) = (((x - w).abs() - w + r).max(0.0), ((y - h).abs() - h + r).max(0.0));
        (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
    };
    let columns = (wave.len() / 2).max(1);
    let level = |x: f32| {
        let at = ((x - 20.0) / (CARD.0 as f32 - 40.0) * columns as f32) as usize;
        (wave.get(at * 2).copied().unwrap_or(0) as f32 / 255.0).sqrt()
    };
    for card in (0..=behind).rev() {
        let offset = card * STEP;
        let shade = 0.93 - 0.2 * card as f32;
        for y in 0..CARD.1 {
            for x in 0..CARD.0 {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let cover = inside(fx, fy) * shade;
                let on_wave = card == 0
                    && (20..CARD.0 - 20).contains(&x)
                    && x % 4 < 3
                    && (fy - CARD.1 as f32 / 2.0).abs() < (level(fx) * 27.0).max(1.0);
                let ink = if on_wave { color } else { [0x2a; 3] };
                let at = (((y + offset) * width + x + offset) * 4) as usize;
                for (channel, value) in ink.iter().chain(&[255u8]).enumerate() {
                    let under = rgba[at + channel] as f32;
                    rgba[at + channel] = (*value as f32 * cover + under * (1.0 - cover)).round() as u8;
                }
            }
        }
    }
    Picture { width: width as usize, height: height as usize, rgba }
}

/// Shows a file in Finder or Explorer.
pub fn reveal(path: &Path) -> Result<(), PlatformError> {
    if !path.exists() {
        return Err(PlatformError::new("the file isn't there anymore"));
    }
    let mut command = system::reveal_command(path);
    let mut child = command.spawn().map_err(|error| PlatformError::new(error.to_string()))?;
    // Waiting for it elsewhere keeps finished processes from piling up.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Files that are still where they were.
fn existing(files: &[PathBuf]) -> Result<Vec<&Path>, PlatformError> {
    let found: Vec<&Path> = files.iter().map(PathBuf::as_path).filter(|path| path.exists()).collect();
    if found.is_empty() { Err(PlatformError::new("the files aren't there anymore")) } else { Ok(found) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_pictures_show_the_wave_and_the_stack() {
        let wave: Vec<u8> = (0..160).flat_map(|_| [255, 128]).collect();
        let one = drag_picture([250, 80, 90], &wave, 1);
        let many = drag_picture([250, 80, 90], &wave, 9);
        assert_eq!(one.rgba.len(), one.width * one.height * 4);
        assert!(many.width > one.width && many.height > one.height);
        let middle = (one.height / 2 * one.width + one.width / 2) * 4;
        assert!(one.rgba[middle] > 200 && one.rgba[middle + 1] < 110, "the wave has the sample's color");
        assert_eq!(one.rgba[3], 0, "the corners are clear");
        // Premultiplied: no channel exceeds alpha.
        assert!(many.rgba.chunks(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
    }
}
