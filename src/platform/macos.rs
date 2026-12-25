//! macOS: AppKit drag sessions and the general pasteboard. Ported from Rolling Sampler Clone.
//!
//! AppKit swallows the mouse-up that ends a drag, so when the session finishes a synthetic one is
//! sent to the window's view on the next run loop pass. That keeps the interface from thinking the
//! button is still held down.

use std::cell::RefCell;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Bool, ClassBuilder, Imp, NSObject, ProtocolObject, Sel};
use objc2::{AllocAnyThread, ClassType, Encode, MainThreadMarker, Message, msg_send, sel};
use objc2_app_kit::{
    NSBitmapImageRep, NSDeviceRGBColorSpace, NSDraggingItem, NSEvent, NSEventModifierFlags, NSEventType, NSImage, NSPasteboard,
    NSPasteboardWriting, NSView, NSWindow, NSWorkspace,
};
use objc2_foundation::{NSArray, NSInteger, NSPoint, NSProcessInfo, NSRect, NSSize, NSString, NSUInteger, NSURL};
use raw_window_handle::RawWindowHandle;

use super::{DragTracker, Picture, PlatformError, existing};

struct ActiveDrag {
    view: Retained<NSView>,
    tracker: DragTracker,
}

thread_local! {
    // AppKit runs drag sessions on the main thread, one at a time.
    static ACTIVE_DRAG: RefCell<Option<ActiveDrag>> = const { RefCell::new(None) };
}

/// Returns as soon as the session has started; `tracker` tells when it's over.
pub fn start_drag(window: RawWindowHandle, files: &[PathBuf], picture: Picture, tracker: &DragTracker) -> Result<(), PlatformError> {
    MainThreadMarker::new().ok_or(PlatformError::new("not called on the main thread"))?;
    // After a quick flick the button can be up already. AppKit would then leave the picture stuck
    // to the pointer until the next click.
    if NSEvent::pressedMouseButtons() & 1 == 0 {
        return Err(PlatformError::ButtonReleased);
    }
    let RawWindowHandle::AppKit(handle) = window else {
        return Err(PlatformError::new("the window has no view"));
    };
    // SAFETY: the handle is of the app's own window, whose view lives as long as the window, and
    // this runs on the main thread while the window is drawing a frame.
    let view: Retained<NSView> = unsafe { handle.ns_view.cast::<NSView>().as_ref() }.retain();
    let window = view.window().ok_or(PlatformError::new("the view has no window"))?;

    let location_in_window = window.mouseLocationOutsideOfEventStream();
    let location = view.convertPoint_fromView(location_in_window, None);
    let picture = image(&picture);
    let mut items = Vec::new();
    for (i, file) in existing(files)?.into_iter().enumerate() {
        let url = file_url(file)?;
        let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), ProtocolObject::from_ref(&*url));
        // The first file's picture stands for all of them.
        let shown = if i == 0 { picture.clone() } else { None };
        let icon = shown.or_else(|| (i == 0).then(|| NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&file.to_string_lossy()))));
        let size = icon.as_ref().map_or(NSSize::new(1.0, 1.0), |icon| icon.size());
        let frame = NSRect::new(NSPoint::new(location.x - size.width * 0.5, location.y - size.height * 0.5), size);
        let contents: Option<&AnyObject> = icon.as_deref().map(|icon| icon.as_ref());
        // SAFETY: an `NSImage` is a valid dragging image, and so is none at all.
        unsafe { item.setDraggingFrame_contents(frame, contents) };
        items.push(item);
    }
    let items = NSArray::from_retained_slice(&items);
    let event = mouse_event(NSEventType::LeftMouseDragged, location_in_window, &window)
        .ok_or(PlatformError::new("couldn't create the drag event"))?;

    ACTIVE_DRAG.with(|active| *active.borrow_mut() = Some(ActiveDrag { view: view.clone(), tracker: tracker.clone() }));
    tracker.set(true);
    // SAFETY: `items` holds `NSDraggingItem`s, `event` is a mouse-dragged event for this window
    // and the source implements the required `NSDraggingSource` method.
    let session: Option<Retained<AnyObject>> =
        unsafe { msg_send![&*view, beginDraggingSessionWithItems: &*items, event: &*event, source: helper()] };
    if session.is_none() {
        ACTIVE_DRAG.with(|active| active.borrow_mut().take());
        tracker.set(false);
        return Err(PlatformError::new("the system refused to start the drag"));
    }
    Ok(())
}

pub fn pointer(window: RawWindowHandle) -> Option<(f32, f32)> {
    MainThreadMarker::new()?;
    let RawWindowHandle::AppKit(handle) = window else {
        return None;
    };
    // SAFETY: as in `start_drag`.
    let view: Retained<NSView> = unsafe { handle.ns_view.cast::<NSView>().as_ref() }.retain();
    let at = view.convertPoint_fromView(view.window()?.mouseLocationOutsideOfEventStream(), None);
    let y = if view.isFlipped() { at.y } else { view.bounds().size.height - at.y };
    Some((at.x as f32, y as f32))
}

/// The window's title bar is hidden, but macOS still moves the window by it, whatever is drawn there:
/// selecting the text in the search field would drag the window along. Views can opt out of that, and
/// winit's doesn't. The free parts of the top bar move the window themselves.
pub fn keep_still(window: RawWindowHandle) {
    let (Some(_), RawWindowHandle::AppKit(handle)) = (MainThreadMarker::new(), window) else {
        return;
    };
    // SAFETY: as in `start_drag`.
    opt_out(unsafe { handle.ns_view.cast::<NSView>().as_ref() });
}

/// Makes `mouseDownCanMoveWindow` a no for views of this class.
fn opt_out(view: &NSView) {
    extern "C-unwind" fn no(_: &AnyObject, _: Sel) -> Bool {
        Bool::NO
    }
    let class: *const AnyClass = view.class();
    let method = sel!(mouseDownCanMoveWindow);
    let types = CString::new(format!("{}@:", Bool::ENCODING)).expect("there are no zeros in it");
    // SAFETY: the function has the signature of the method, which only answers a question. If the
    // class already has one of its own, this does nothing.
    unsafe {
        let function = std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel) -> Bool, Imp>(no);
        class_addMethod(class.cast_mut(), method, function, types.as_ptr());
    }
}

pub fn copy_files(files: &[PathBuf]) -> Result<(), PlatformError> {
    MainThreadMarker::new().ok_or(PlatformError::new("not called on the main thread"))?;
    write_to(&NSPasteboard::generalPasteboard(), files)
}

fn write_to(pasteboard: &NSPasteboard, files: &[PathBuf]) -> Result<(), PlatformError> {
    let urls = existing(files)?.into_iter().map(file_url).collect::<Result<Vec<_>, _>>()?;
    let objects: Vec<_> = urls.into_iter().map(ProtocolObject::<dyn NSPasteboardWriting>::from_retained).collect();
    pasteboard.clearContents();
    if !pasteboard.writeObjects(&NSArray::from_retained_slice(&objects)) {
        return Err(PlatformError::new("the clipboard didn't take the files"));
    }
    Ok(())
}

pub fn reveal_command(path: &Path) -> Command {
    let mut command = Command::new("/usr/bin/open");
    command.arg("-R").arg(path);
    command
}

fn file_url(path: &Path) -> Result<Retained<NSURL>, PlatformError> {
    let path = path.to_str().ok_or(PlatformError::new("the file's name isn't valid text"))?;
    Ok(NSURL::fileURLWithPath(&NSString::from_str(path)))
}

fn mouse_event(kind: NSEventType, location: NSPoint, window: &NSWindow) -> Option<Retained<NSEvent>> {
    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        kind,
        location,
        NSEventModifierFlags::empty(),
        NSProcessInfo::processInfo().systemUptime(),
        window.windowNumber(),
        None,
        0,
        1,
        if kind == NSEventType::LeftMouseUp { 0.0 } else { 1.0 },
    )
}

fn image(picture: &Picture) -> Option<Retained<NSImage>> {
    let (width, height) = (picture.width as NSInteger, picture.height as NSInteger);
    if width == 0 || height == 0 || picture.rgba.len() != picture.width * picture.height * 4 {
        return None;
    }
    // SAFETY: a null `planes` pointer makes the image rep allocate its own pixel buffer, which is
    // `height * bytes_per_row` bytes long. `NSDeviceRGBColorSpace` is an immutable constant.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            width,
            height,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            width * 4,
            32,
        )
    }?;
    let pixels = rep.bitmapData();
    if pixels.is_null() {
        return None;
    }
    // SAFETY: the buffer was sized for exactly `width * height` RGBA pixels above, and
    // `NSBitmapImageRep` expects premultiplied alpha by default, which is what a picture holds.
    unsafe { std::ptr::copy_nonoverlapping(picture.rgba.as_ptr(), pixels, picture.rgba.len()) };
    let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(picture.width as f64 / 2.0, picture.height as f64 / 2.0));
    image.addRepresentation(&rep);
    Some(image)
}

/// The `NSDraggingSource` of every drag. It also runs the work deferred to the next run loop pass.
fn helper() -> &'static AnyObject {
    static SOURCE: OnceLock<usize> = OnceLock::new();
    let source = *SOURCE.get_or_init(|| {
        // SAFETY: `new` on an `NSObject` subclass returns a retained instance. It's never released,
        // so the `'static` reference below stays valid.
        let object: Retained<AnyObject> = unsafe { msg_send![register_class(), new] };
        Retained::into_raw(object) as usize
    });
    // SAFETY: see above.
    unsafe { &*(source as *const AnyObject) }
}

fn register_class() -> &'static AnyClass {
    let mut builder = ClassBuilder::new(c"SampleSpaceDragSource", NSObject::class()).expect("the class is registered once");
    // SAFETY: the signatures match the `NSDraggingSource` methods and the private method, which is
    // only invoked through `performSelector:withObject:afterDelay:`.
    unsafe {
        builder.add_method(
            sel!(draggingSession:sourceOperationMaskForDraggingContext:),
            operation_mask as extern "C-unwind" fn(_, _, _, _) -> _,
        );
        builder.add_method(sel!(draggingSession:endedAtPoint:operation:), session_ended as extern "C-unwind" fn(_, _, _, _, _));
        builder.add_method(sel!(sampleSpaceDeliverMouseUp:), deliver_mouse_up as extern "C-unwind" fn(_, _, _));
    }
    if let Some(protocol) = AnyProtocol::get(c"NSDraggingSource") {
        builder.add_protocol(protocol);
    }
    builder.register()
}

extern "C-unwind" fn operation_mask(_: &AnyObject, _: Sel, _session: *mut AnyObject, context: NSInteger) -> NSUInteger {
    const COPY: NSUInteger = 1;
    // Never offer a move: the files have to stay in their packs. Nothing in the app takes its own
    // samples.
    if context == 0 { COPY } else { 0 }
}

extern "C-unwind" fn session_ended(this: &AnyObject, _: Sel, _session: *mut AnyObject, _point: NSPoint, _operation: NSUInteger) {
    let Some(active) = ACTIVE_DRAG.with(|active| active.borrow_mut().take()) else {
        return;
    };
    active.tracker.set(false);
    // On the next run loop pass rather than now, so it can't arrive while the window is handling
    // another event or drawing a frame.
    // SAFETY: the selector was registered on this class with a matching signature.
    unsafe {
        let _: () =
            msg_send![this, performSelector: sel!(sampleSpaceDeliverMouseUp:), withObject: &*active.view, afterDelay: 0.0f64];
    }
}

extern "C-unwind" fn deliver_mouse_up(_: &AnyObject, _: Sel, view: *mut AnyObject) {
    // SAFETY: only ever scheduled with an `NSView`, which `performSelector` keeps alive until now.
    let Some(view) = (unsafe { view.cast::<NSView>().as_ref() }) else {
        return;
    };
    let Some(window) = view.window() else {
        return;
    };
    let location = window.mouseLocationOutsideOfEventStream();
    let Some(event) = mouse_event(NSEventType::LeftMouseUp, location, &window) else {
        return;
    };
    let local = view.convertPoint_fromView(location, None);
    let size = view.bounds().size;
    // SAFETY: winit's view implements `mouseUp:` and `mouseExited:`.
    unsafe {
        let _: () = msg_send![view, mouseUp: &*event];
        if !(0.0..size.width).contains(&local.x) || !(0.0..size.height).contains(&local.y) {
            let _: () = msg_send![view, mouseExited: &*event];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a pasteboard of its own, so running the tests leaves the user's clipboard alone.
    #[test]
    fn several_files_go_on_a_pasteboard() {
        let folder = std::env::temp_dir().join(format!("sample-space-pasteboard-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let files: Vec<PathBuf> = ["a b.wav", "ü.wav"].iter().map(|name| folder.join(name)).collect();
        files.iter().for_each(|file| std::fs::write(file, "x").unwrap());
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        write_to(&pasteboard, &files).unwrap();
        let items = pasteboard.pasteboardItems().unwrap();
        assert_eq!(items.len(), 2);
        assert!(write_to(&pasteboard, &[folder.join("missing.wav")]).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_view_can_opt_out_of_moving_the_window() {
        // Off the main thread nothing may touch views, but making a class and an empty view is fine
        // for asking what it would answer.
        let class = ClassBuilder::new(c"SampleSpaceTestView", NSView::class()).unwrap().register();
        // SAFETY: `new` on a view returns a retained view.
        let view: Retained<NSView> = unsafe { msg_send![class, new] };
        assert!(view.mouseDownCanMoveWindow(), "the default, which winit's view has too");
        opt_out(&view);
        assert!(!view.mouseDownCanMoveWindow());
        // SAFETY: as above. Other views stay as they are.
        let other: Retained<NSView> = unsafe { msg_send![NSView::class(), new] };
        assert!(other.mouseDownCanMoveWindow());
    }

    #[test]
    fn pictures_become_images() {
        let image = image(&super::super::drag_picture([200, 100, 50], &[255; 320], 3)).unwrap();
        assert!(image.size().width > 100.0);
    }
}
