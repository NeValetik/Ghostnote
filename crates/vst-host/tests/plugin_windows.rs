//! Opens the windows of real plugins and uses them like a person would. Does nothing unless told
//! which plugins, separated by `;`:
//!
//! `GHOSTNOTE_TEST_WINDOWS="plugins/vst3/Dexed.vst3" cargo test -p vst-host --test plugin_windows`
//!
//! With `GHOSTNOTE_TEST_PICTURES=<folder>`, pictures of the windows are kept there. It is a program
//! of its own because macOS only has windows on the main thread, which tests don't run on.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use dspf_api::{DspfEvent, DspfHostInfo};
use dspf_host::PluginInstance;
use vst_host::{EditorHandle, VstFormat};

/// What the app heard: `(tag, key, pressed, repeated)`.
static HEARD: Mutex<Vec<(u32, &'static str, bool, bool)>> = Mutex::new(Vec::new());

fn main() {
    let Ok(plugins) = std::env::var("GHOSTNOTE_TEST_WINDOWS") else {
        println!("GHOSTNOTE_TEST_WINDOWS is not set: no plugin windows to test");
        return;
    };
    let pictures = std::env::var_os("GHOSTNOTE_TEST_PICTURES").map(PathBuf::from);
    let plugins: Vec<&str> = plugins.split(';').filter(|p| !p.is_empty()).collect();
    assert!(!plugins.is_empty());
    system::start();
    vst_host::set_key_forwarder(Box::new(|tag, code, down, repeat| HEARD.lock().unwrap().push((tag, code, down, repeat))));
    for path in plugins {
        println!("{path}");
        use_windows_of(Path::new(path), pictures.as_deref());
    }
}

fn step(what: &str) {
    println!("  {what}");
}

fn wait(milliseconds: u64) {
    system::run(Duration::from_millis(milliseconds));
}

fn load(path: &Path) -> (Box<dyn PluginInstance>, EditorHandle) {
    let vst3 = path.extension().is_some_and(|e| e == "vst3");
    let format = if vst3 { VstFormat::Vst3 } else { VstFormat::Vst2 };
    let (plugin, _, editor) = vst_host::load(format, path, 48_000.0).unwrap_or_else(|e| panic!("{e}"));
    (plugin, editor)
}

fn play(plugin: &mut dyn PluginInstance) {
    let host = DspfHostInfo { sample_rate: 48_000.0, bpm: 120.0, is_playing: true };
    let (mut l, mut r) = ([0.0; 512], [0.0; 512]);
    plugin.process(&mut l, &mut r, &[DspfEvent::note_on(0, 60, 0.8)], &host);
    assert!(l.iter().chain(&r).all(|s| s.is_finite()));
}

fn use_windows_of(path: &Path, pictures: Option<&Path>) {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let look = |id: isize, when: &str| {
        let file = pictures.map(|p| p.join(format!("{name} {when}.png")));
        if let Some(plain) = system::picture(id, file.as_deref()) {
            println!("    {:.0}% of it in one color", plain * 100.0);
            assert!(plain < 0.9, "nothing is drawn: {when}");
        }
    };
    let (mut one, one_editor) = load(path);
    let (mut two, two_editor) = load(path);

    step("open");
    let a = one_editor.open_editor("One", 0, 1).unwrap();
    wait(1500);
    assert!(a.is_open());
    look(a.id(), "first");
    play(&mut *one);

    step("open another");
    let b = two_editor.open_editor("Two", 0, 2).unwrap();
    wait(1200);
    assert!(a.is_open() && b.is_open() && a.id() != b.id());
    look(b.id(), "second");
    play(&mut *two);

    if system::CAN_TYPE {
        step("play notes");
        HEARD.lock().unwrap().clear();
        system::key(b.id(), true);
        wait(1500);
        system::key(b.id(), false);
        wait(200);
        let heard = std::mem::take(&mut *HEARD.lock().unwrap());
        println!("    held for 1.5 s: {} repeats", heard.iter().filter(|h| h.3).count());
        let once: Vec<_> = heard.into_iter().filter(|h| !h.3).collect();
        assert_eq!(once, [(2, "KeyZ", true, false), (2, "KeyZ", false, false)]);

        step("close with a key held");
        system::key(b.id(), true);
        wait(200);
        b.close();
        let last = HEARD.lock().unwrap().last().copied();
        assert_eq!(last, Some((2, "KeyZ", false, false)));
        system::key(a.id(), false);
    } else {
        step("close the second");
        b.close();
    }
    wait(300);
    assert!(!b.is_open() && a.is_open());
    drop(two_editor);
    drop(two);
    wait(300);

    step("the first still works");
    a.focus();
    wait(300);
    look(a.id(), "after the second closed");

    step("resize");
    system::grow(a.id());
    wait(800);
    assert!(a.is_open());
    look(a.id(), "resized");

    step("close with its button");
    system::press_close(a.id());
    wait(400);
    assert!(!a.is_open());
    // Neither does anything any more.
    a.close();
    a.focus();

    step("open again");
    let a = one_editor.open_editor("One", 0, 1).unwrap();
    wait(1000);
    look(a.id(), "opened again");
    play(&mut *one);
    a.close();
    assert!(!a.is_open());
    drop(one_editor);
    drop(one);
    wait(300);
}

#[cfg(windows)]
mod system {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    pub const CAN_TYPE: bool = false;

    pub fn start() {}

    pub fn run(time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            vst_host::pump_messages();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn picture(_id: isize, _file: Option<&Path>) -> Option<f32> {
        None
    }

    pub fn key(_id: isize, _down: bool) {}

    pub fn grow(id: isize) {
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(id as HWND, &mut r);
            let (w, h) = (r.right - r.left + 90, r.bottom - r.top + 60);
            SetWindowPos(id as HWND, std::ptr::null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER);
        }
    }

    pub fn press_close(id: isize) {
        unsafe { PostMessageW(id as HWND, WM_CLOSE, 0, 0) };
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use objc2::runtime::AnyObject;
    use objc2::{MainThreadMarker, msg_send, sel};
    use objc2::rc::{Retained, autoreleasepool};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSView,
        NSWindow,
    };
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSObjectProtocol, NSPoint, NSString};

    pub const CAN_TYPE: bool = true;

    fn app() -> Retained<NSApplication> {
        NSApplication::sharedApplication(MainThreadMarker::new().unwrap())
    }

    fn window(id: isize) -> Retained<NSWindow> {
        app().windowWithWindowNumber(id).expect("a window")
    }

    pub fn start() {
        let app = app();
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        app.finishLaunching();
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        run(Duration::from_millis(500));
    }

    pub fn run(time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            autoreleasepool(|_| {
                let soon = NSDate::dateWithTimeIntervalSinceNow(0.01);
                let mode = unsafe { NSDefaultRunLoopMode };
                let event = app().nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, Some(&soon), mode, true);
                if let Some(event) = event {
                    app().sendEvent(&event);
                }
            });
        }
    }

    /// How much of the window is in one color.
    pub fn picture(id: isize, file: Option<&Path>) -> Option<f32> {
        let temporary = std::env::temp_dir().join("ghostnote-window.png");
        let file = file.unwrap_or(&temporary);
        let _ = std::fs::remove_file(file);
        let done = std::process::Command::new("screencapture").args(["-x", "-o", &format!("-l{id}")]).arg(file).status();
        assert!(done.is_ok_and(|s| s.success()), "screencapture failed");
        if window(id).contentView().is_some_and(|v| lacks_opengl(&v)) {
            println!("    can't be drawn: this Mac has no graphics hardware for the plugin's OpenGL");
            return None;
        }
        Some(super::plain(&image::open(file).unwrap().to_rgb8()))
    }

    /// Some plugins insist on OpenGL hardware, which virtual Macs don't have. They draw nothing
    /// there, in any program. Their view is then left without a pixel format.
    fn lacks_opengl(view: &NSView) -> bool {
        let without = view.respondsToSelector(sel!(pixelFormat)) && {
            let format: Option<Retained<AnyObject>> = unsafe { msg_send![view, pixelFormat] };
            format.is_none()
        };
        without || view.subviews().iter().any(|v| lacks_opengl(&v))
    }

    pub fn key(id: isize, down: bool) {
        let kind = if down { NSEventType::KeyDown } else { NSEventType::KeyUp };
        let z = NSString::from_str("z");
        let none = NSEventModifierFlags::empty();
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            kind, NSPoint::new(0.0, 0.0), none, 0.0, id, None, &z, &z, false, 6,
        );
        app().postEvent_atStart(&event.unwrap(), false);
    }

    pub fn grow(id: isize) {
        let w = window(id);
        let mut frame = w.frame();
        frame.size.width += 90.0;
        frame.size.height += 60.0;
        w.setFrame_display(frame, true);
    }

    pub fn press_close(id: isize) {
        window(id).performClose(None);
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::ffi::{c_int, c_void};
    use std::path::Path;
    use std::time::{Duration, Instant};

    use x11rb::protocol::xproto::*;
    use x11rb::protocol::xtest::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;
    use x11rb::{CURRENT_TIME, NONE};

    pub const CAN_TYPE: bool = true;
    /// Z, as X11 counts keys.
    const KEY_Z: u8 = 52;

    thread_local! {
        static DISPLAY: RustConnection = x11rb::connect(None).expect("a display").0;
    }

    pub fn start() {}

    /// The loop GTK runs in the app.
    pub fn run(time: Duration) {
        type Iterate = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
        let end = Instant::now() + time;
        let glib = unsafe { libloading::Library::new("libglib-2.0.so.0") }.unwrap();
        let iterate = unsafe { glib.get::<Iterate>(b"g_main_context_iteration\0") }.unwrap();
        while Instant::now() < end {
            if unsafe { iterate(std::ptr::null_mut(), 0) } == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// How much of the window is in one color.
    pub fn picture(id: isize, file: Option<&Path>) -> Option<f32> {
        DISPLAY.with(|x| {
            let id = id as Window;
            let size = x.get_geometry(id).unwrap().reply().unwrap();
            let (w, h) = (size.width, size.height);
            let image = x.get_image(ImageFormat::Z_PIXMAP, id, 0, 0, w, h, !0).unwrap().reply().unwrap();
            let rgb = image.data.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
            let image = image::RgbImage::from_raw(w.into(), h.into(), rgb).unwrap();
            if let Some(file) = file {
                image.save(file).unwrap();
            }
            Some(super::plain(&image))
        })
    }

    /// With the pointer over the plugin: that is where keys go then.
    pub fn key(id: isize, down: bool) {
        DISPLAY.with(|x| {
            if down {
                x.warp_pointer(NONE, id as Window, 0, 0, 0, 0, 60, 60).unwrap();
            }
            let kind = if down { KEY_PRESS_EVENT } else { KEY_RELEASE_EVENT };
            x.xtest_fake_input(kind, KEY_Z, CURRENT_TIME, NONE, 0, 0, 0).unwrap();
            x.sync().unwrap();
        });
    }

    pub fn grow(id: isize) {
        DISPLAY.with(|x| {
            let id = id as Window;
            let size = x.get_geometry(id).unwrap().reply().unwrap();
            let bigger = ConfigureWindowAux::new().width(u32::from(size.width) + 90).height(u32::from(size.height) + 60);
            x.configure_window(id, &bigger).unwrap();
            x.sync().unwrap();
        });
    }

    pub fn press_close(id: isize) {
        DISPLAY.with(|x| {
            let id = id as Window;
            let atom = |name: &[u8]| x.intern_atom(false, name).unwrap().reply().unwrap().atom;
            let event = ClientMessageEvent::new(32, id, atom(b"WM_PROTOCOLS"), [atom(b"WM_DELETE_WINDOW"), 0, 0, 0, 0]);
            x.send_event(false, id, EventMask::NO_EVENT, event).unwrap();
            x.sync().unwrap();
        });
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn plain(image: &image::RgbImage) -> f32 {
    let mut counts = std::collections::HashMap::new();
    image.pixels().for_each(|p| *counts.entry(p.0).or_insert(0) += 1);
    *counts.values().max().unwrap() as f32 / (image.width() * image.height()) as f32
}
