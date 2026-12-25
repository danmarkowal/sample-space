//! Other systems, where the app runs but can't hand files to other apps this way yet.

use std::path::{Path, PathBuf};
use std::process::Command;

use raw_window_handle::RawWindowHandle;

use super::{DragTracker, Picture, PlatformError};

pub fn start_drag(_: RawWindowHandle, _: &[PathBuf], _: Picture, _: &DragTracker) -> Result<(), PlatformError> {
    Err(PlatformError::new("not supported on this system yet"))
}

pub fn pointer(_: RawWindowHandle) -> Option<(f32, f32)> {
    None
}

pub fn copy_files(_: &[PathBuf]) -> Result<(), PlatformError> {
    Err(PlatformError::new("not supported on this system yet"))
}

pub fn reveal_command(path: &Path) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(path.parent().unwrap_or(path));
    command
}
