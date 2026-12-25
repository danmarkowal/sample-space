//! Windows: OLE drag and drop and the clipboard's file list.

use std::path::{Path, PathBuf};
use std::process::Command;

use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};

use super::{DragTracker, Picture, PlatformError, existing};

struct Window(RawWindowHandle);

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the handle is of the app's own window, which is drawing a frame right now.
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

/// Windows runs the drag inside this call, so it returns when it's over.
pub fn start_drag(window: RawWindowHandle, files: &[PathBuf], picture: Picture, tracker: &DragTracker) -> Result<(), PlatformError> {
    let files = existing(files)?.into_iter().map(Path::to_path_buf).collect();
    let image = drag::Image::Raw(picture.png());
    // The files have to stay in their packs, so only copies are offered.
    let options = drag::Options { mode: drag::DragMode::Copy, ..Default::default() };
    tracker.set(true);
    let result = drag::start_drag(&Window(window), drag::DragItem::Files(files), image, |_, _| {}, options);
    tracker.set(false);
    result.map_err(|error| PlatformError::new(error.to_string()))
}

#[repr(C)]
#[derive(Default)]
struct Point {
    x: i32,
    y: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetCursorPos(point: *mut Point) -> i32;
    fn ScreenToClient(window: *mut std::ffi::c_void, point: *mut Point) -> i32;
    fn GetDpiForWindow(window: *mut std::ffi::c_void) -> u32;
}

pub fn pointer(window: RawWindowHandle) -> Option<(f32, f32)> {
    let RawWindowHandle::Win32(handle) = window else {
        return None;
    };
    let window = handle.hwnd.get() as *mut std::ffi::c_void;
    let mut at = Point::default();
    // SAFETY: the handle is of the app's own window, and the point outlives the calls.
    let dpi = unsafe {
        if GetCursorPos(&mut at) == 0 || ScreenToClient(window, &mut at) == 0 {
            return None;
        }
        GetDpiForWindow(window)
    };
    let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
    Some((at.x as f32 / scale, at.y as f32 / scale))
}

pub fn copy_files(files: &[PathBuf]) -> Result<(), PlatformError> {
    let paths: Vec<String> = existing(files)?.into_iter().map(|path| path.to_string_lossy().into_owned()).collect();
    let _clipboard = clipboard_win::Clipboard::new_attempts(10).map_err(|error| PlatformError::new(error.to_string()))?;
    clipboard_win::raw::set_file_list(&paths).map_err(|error| PlatformError::new(error.to_string()))
}

pub fn reveal_command(path: &Path) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("explorer");
    // Explorer has its own idea of quoting, so the argument goes in as it is.
    command.raw_arg(format!("/select,\"{}\"", path.display()));
    command
}
