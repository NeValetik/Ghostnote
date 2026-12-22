//! Plugin windows on macOS: an `NSWindow` whose content the plugin adds its own view to. A window
//! is known by its window number.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDidBecomeActiveNotification, NSApplicationDidResignActiveNotification,
    NSBackingStoreType, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSFloatingWindowLevel,
    NSNormalWindowLevel, NSText, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowDelegate, NSWindowStyleMask,
    NSWindowTabbingMode,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSObjectProtocol, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize,
    NSString, NSTimer,
};
use vst3::Steinberg::{IPlugFrame, IPlugFrameTrait, IPlugView, IPlugViewTrait, ViewRect, kInvalidArgument, kResultFalse, kResultOk, tresult};
use vst3::{Class, ComRef, ComWrapper};

use super::HeldKeys;
use super::keys::from_mac_key_code;
use super::view::PluginView;
use crate::EditorHandle;

/// How often VST2 plugins get to draw, in seconds.
const IDLE_INTERVAL: f64 = 0.03;

struct Window {
    window: Retained<NSWindow>,
    delegate: Retained<Delegate>,
    view: PluginView,
    frame: ComWrapper<PlugFrame>,
    timer: Option<Retained<NSTimer>>,
    keys: HeldKeys,
}

thread_local! {
    static WINDOWS: RefCell<HashMap<isize, Rc<Window>>> = RefCell::new(HashMap::new());
}

/// Plugins may open and close windows themselves while they are called, so nothing stays borrowed.
fn find(id: isize) -> Option<Rc<Window>> {
    WINDOWS.with_borrow(|w| w.get(&id).cloned())
}

define_class!(
    /// The plugin's view sits in the top left corner of this one.
    // SAFETY: NSView may be subclassed, and Content has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "GhostnotePluginContent"]
    struct Content;

    impl Content {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl Content {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

define_class!(
    // SAFETY: NSObject may be subclassed, and Delegate has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GhostnotePluginWindowDelegate"]
    #[ivars = isize]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _window: &NSWindow) -> bool {
            close(*self.ivars());
            // Already done.
            false
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            let Some(w) = find(*self.ivars()) else { return };
            if let Some(content) = w.window.contentView() {
                let size = content.frame().size;
                w.view.follow(size.width.round() as i32, size.height.round() as i32);
            }
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            // Whoever has the keyboard now hears about the keys being let go, not this window.
            if let Some(w) = find(*self.ivars()) {
                w.keys.release_all();
            }
        }
    }

    impl Delegate {
        #[unsafe(method(ghostnoteCameToFront:))]
        fn came_to_front(&self, _notification: &NSNotification) {
            if let Some(w) = find(*self.ivars()) {
                w.window.setLevel(NSFloatingWindowLevel);
            }
        }

        #[unsafe(method(ghostnoteWentBehind:))]
        fn went_behind(&self, _notification: &NSNotification) {
            if let Some(w) = find(*self.ivars()) {
                w.window.setLevel(NSNormalWindowLevel);
            }
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker, id: isize) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(id);
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // Plugin windows stay above Ghostnote's own window, but not above other programs.
        let center = NSNotificationCenter::defaultCenter();
        unsafe {
            center.addObserver_selector_name_object(&this, sel!(ghostnoteCameToFront:), Some(NSApplicationDidBecomeActiveNotification), None);
            center.addObserver_selector_name_object(&this, sel!(ghostnoteWentBehind:), Some(NSApplicationDidResignActiveNotification), None);
        }
        this
    }
}

/// Lets a VST3 plugin ask for a different window size.
struct PlugFrame {
    /// `None` once the window is closed.
    window: RefCell<Option<Retained<NSWindow>>>,
}

impl Class for PlugFrame {
    type Interfaces = (IPlugFrame,);
}

impl IPlugFrameTrait for PlugFrame {
    unsafe fn resizeView(&self, view: *mut IPlugView, new_size: *mut ViewRect) -> tresult {
        if new_size.is_null() {
            return kInvalidArgument;
        }
        if MainThreadMarker::new().is_none() {
            return kResultFalse;
        }
        let Some(window) = self.window.borrow().clone() else { return kResultFalse };
        let r = unsafe { *new_size };
        set_content_size(&window, r.right - r.left, r.bottom - r.top);
        if let Some(v) = unsafe { ComRef::from_raw(view) } {
            unsafe { v.onSize(new_size) };
        }
        kResultOk
    }
}

fn content_rect(width: i32, height: i32) -> NSRect {
    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width.max(64) as f64, height.max(48) as f64))
}

/// Keeps the title bar where it is: windows are placed by their bottom left corner.
fn set_content_size(window: &NSWindow, width: i32, height: i32) {
    let old = window.frame();
    let mut new = window.frameRectForContentRect(content_rect(width, height));
    new.origin = NSPoint::new(old.origin.x, old.origin.y + old.size.height - new.size.height);
    window.setFrame_display(new, true);
}

/// Sees the keys typed into plugin windows before the plugin does.
fn watch_keyboard() {
    thread_local! {
        static WATCHING: Cell<bool> = const { Cell::new(false) };
    }
    if WATCHING.replace(true) {
        return;
    }
    let handler = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        // Swallowed keys are not played a second time by the plugin's own keyboard.
        if take_key(unsafe { event.as_ref() }) { std::ptr::null_mut() } else { event.as_ptr() }
    });
    let mask = NSEventMask::KeyDown | NSEventMask::KeyUp;
    // Watches as long as the app runs.
    std::mem::forget(unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &handler) });
}

fn take_key(event: &NSEvent) -> bool {
    let (Some(w), Some(code)) = (find(event.windowNumber()), from_mac_key_code(event.keyCode())) else {
        return false;
    };
    if event.r#type() == NSEventType::KeyUp {
        return w.keys.release(code);
    }
    let modifiers = NSEventModifierFlags::Command | NSEventModifierFlags::Control | NSEventModifierFlags::Option;
    let typing = w.window.firstResponder().is_some_and(|r| r.downcast_ref::<NSText>().is_some());
    !event.modifierFlags().intersects(modifiers) && !typing && w.keys.press(code)
}

pub fn open(handle: &EditorHandle, title: &str, _owner: isize, tag: u32) -> Result<isize, String> {
    let mtm = MainThreadMarker::new().ok_or("Plugin windows open on the main thread")?;
    // Ask the plugin for its view before making a window, so failures leave nothing behind.
    let view = PluginView::create(handle)?;
    let (width, height) = view.size().unwrap_or((640, 420));

    let mut style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
    if view.resizable() {
        style |= NSWindowStyleMask::Resizable;
    }
    let rect = content_rect(width, height);
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // `Retained` lets go of it.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(title));
    window.setTabbingMode(NSWindowTabbingMode::Disallowed);
    // Shown next to Ghostnote when that fills the screen.
    window.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenAuxiliary);
    let content = Content::new(mtm, rect);
    window.setContentView(Some(&content));

    let frame = ComWrapper::new(PlugFrame { window: RefCell::new(Some(window.clone())) });
    let frame_ptr = frame.as_com_ref::<IPlugFrame>().map_or(std::ptr::null_mut(), |f| f.as_ptr());
    if let Err(e) = view.attach(Retained::as_ptr(&content) as *mut c_void, frame_ptr) {
        frame.window.take();
        window.close();
        return Err(e);
    }
    // Some plugins only know their size once they are open.
    if let Some((width, height)) = view.size() {
        set_content_size(&window, width, height);
    }

    let id = window.windowNumber();
    let timer = matches!(view, PluginView::Vst2(_)).then(|| {
        let idle = RcBlock::new(move |_: NonNull<NSTimer>| {
            if let Some(w) = find(id) {
                w.view.idle();
            }
        });
        unsafe {
            let timer = NSTimer::timerWithTimeInterval_repeats_block(IDLE_INTERVAL, true, &idle);
            // Also while a knob is dragged or a menu is open.
            NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            timer
        }
    });
    let delegate = Delegate::new(mtm, id);
    window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    if NSApplication::sharedApplication(mtm).isActive() {
        window.setLevel(NSFloatingWindowLevel);
    }
    watch_keyboard();
    let open = Window { window: window.clone(), delegate, view, frame, timer, keys: HeldKeys::new(tag) };
    WINDOWS.with_borrow_mut(|w| w.insert(id, Rc::new(open)));
    window.center();
    window.makeKeyAndOrderFront(None);
    Ok(id)
}

pub fn is_open(id: isize) -> bool {
    find(id).is_some()
}

pub fn focus(id: isize) {
    let Some(w) = find(id) else { return };
    if w.window.isMiniaturized() {
        w.window.deminiaturize(None);
    }
    w.window.makeKeyAndOrderFront(None);
}

pub fn close(id: isize) {
    let Some(w) = WINDOWS.with_borrow_mut(|w| w.remove(&id)) else { return };
    w.keys.release_all();
    if let Some(timer) = &w.timer {
        timer.invalidate();
    }
    let observer: &AnyObject = &w.delegate;
    unsafe { NSNotificationCenter::defaultCenter().removeObserver(observer) };
    w.window.setDelegate(None);
    w.view.detach();
    w.frame.window.take();
    w.window.close();
    // This may be the window's own close button calling: keep both until the event is over.
    let _ = Retained::autorelease_ptr(w.window.clone());
    let _ = Retained::autorelease_ptr(w.delegate.clone());
}
