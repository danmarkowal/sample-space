// Without this Windows opens a console next to the window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui::{self, ViewportBuilder};
use raw_window_handle::HasWindowHandle;
use sample_space::platform::{self, DragTracker, PlatformError};
use sample_space::ui::{self, Request, prefs};

/// The width of the traffic lights, which sit in the top bar on macOS.
const WINDOW_BUTTONS: f32 = 66.0;

fn main() -> eframe::Result {
    // Analysing uses every core it's given. Leaving some keeps the computer usable meanwhile.
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let threads = cores.saturating_sub(cores / 5 + 1).max(1);
    let _ = rayon::ThreadPoolBuilder::new().num_threads(threads).build_global();

    // An app bundle on macOS has its icon already. It has to be said that there's none to set, or
    // eframe replaces it with its own logo.
    let bundled = cfg!(target_os = "macos")
        && std::env::current_exe().is_ok_and(|path| path.parent().is_some_and(|folder| folder.ends_with("Contents/MacOS")));
    let icon = if bundled {
        egui::IconData::default()
    } else {
        eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default()
    };
    let mut viewport = ViewportBuilder::default()
        .with_icon(icon)
        .with_title("Sample Space")
        .with_app_id("com.danmarkowal.sample-space")
        .with_inner_size(ui::DEFAULT_SIZE)
        .with_min_inner_size(ui::MIN_SIZE);
    if cfg!(target_os = "macos") {
        viewport = viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    }
    // For trying things out without touching the real library.
    let folder = std::env::var_os("SAMPLE_SPACE_FOLDER").map_or_else(prefs::app_folder, Into::into);
    let options = eframe::NativeOptions {
        viewport,
        persist_window: true,
        persistence_path: Some(folder.join("window.ron")),
        ..Default::default()
    };
    eframe::run_native(
        "Sample Space",
        options,
        Box::new(move |context| {
            std::fs::create_dir_all(&folder)?;
            #[cfg(target_os = "macos")]
            if let Ok(handle) = context.window_handle() {
                platform::keep_still(handle.as_raw());
            }
            Ok(Box::new(Window { app: ui::App::new(&context.egui_ctx, &folder), drag: DragTracker::default(), release: false }))
        }),
    )
}

struct Window {
    app: ui::App,
    drag: DragTracker,
    /// Windows keeps the mouse-up that ends a drag to itself, so the interface is told about it.
    release: bool,
}

impl eframe::App for Window {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if std::mem::take(&mut self.release) {
            let pos = ctx.input(|i| i.pointer.latest_pos()).unwrap_or_default();
            let button = egui::PointerButton::Primary;
            let modifiers = egui::Modifiers::NONE;
            input.events.push(egui::Event::PointerButton { pos, button, pressed: false, modifiers });
            input.events.push(egui::Event::PointerGone);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let inset = if cfg!(target_os = "macos") && !fullscreen { WINDOW_BUTTONS } else { 0.0 };
        if ctx.input(|i| !i.raw.hovered_files.is_empty() || !i.raw.dropped_files.is_empty()) {
            let pointer = frame.window_handle().ok().and_then(|handle| platform::pointer(handle.as_raw()));
            self.app.files_at(pointer.map(|(x, y)| egui::pos2(x, y) / ctx.zoom_factor()));
        }
        self.app.update(ui, inset);
        for request in self.app.take_requests() {
            self.carry_out(&ctx, frame, request);
        }
    }

    /// The interface keeps its own preferences. What it's scrolled to and such needn't be kept.
    fn persist_egui_memory(&self) -> bool {
        false
    }
}

impl Window {
    fn carry_out(&mut self, ctx: &egui::Context, frame: &eframe::Frame, request: Request) {
        match request {
            Request::Drag { files, color, wave } => {
                if self.drag.is_active() {
                    return;
                }
                let picture = platform::drag_picture(color, &wave, files.len());
                let result = match frame.window_handle() {
                    Ok(handle) => platform::start_drag(handle.as_raw(), &files, picture, &self.drag),
                    Err(error) => Err(PlatformError::Failed(error.to_string())),
                };
                if cfg!(windows) {
                    self.release = true;
                    ctx.request_repaint();
                }
                match result {
                    Ok(()) | Err(PlatformError::ButtonReleased) => {}
                    Err(error) => self.app.show_problem(ctx, format!("Couldn't drag the files: {error}")),
                }
            }
            Request::Copy(files) => match platform::copy_files(&files) {
                Ok(()) => self.app.show_success(ctx, format!("Copied {}", ui::samples(files.len()))),
                Err(error) => self.app.show_problem(ctx, format!("Couldn't copy: {error}")),
            },
            Request::Reveal(path) => {
                if let Err(error) = platform::reveal(&path) {
                    self.app.show_problem(ctx, format!("Couldn't show the file: {error}"));
                }
            }
        }
    }
}
