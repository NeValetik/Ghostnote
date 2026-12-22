//! Plugin windows on Linux: X11 windows the plugin puts its own into, as XEmbed describes. On
//! Wayland they go through XWayland, the only way plugins know. A window is known by its X11 id.
//!
//! They have a connection to the display of their own, so nothing here gets in the way of GTK's.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::os::fd::AsRawFd;
use std::rc::Rc;
use std::sync::Mutex;

use vst3::Steinberg::Linux::{IEventHandler, IEventHandlerTrait, IRunLoop, IRunLoopTrait, ITimerHandler, ITimerHandlerTrait};
use vst3::Steinberg::{IPlugFrame, IPlugFrameTrait, IPlugView, IPlugViewTrait, ViewRect, kInvalidArgument, kResultFalse, kResultOk, tresult};
use vst3::{Class, ComPtr, ComRef, ComWrapper};
use x11rb::connection::Connection;
use x11rb::properties::{WmHints, WmSizeHints};
use x11rb::protocol::Event;
use x11rb::protocol::xkb::{ConnectionExt as _, ID as XkbId, PerClientFlag};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

use super::HeldKeys;
use super::glib::Source;
use super::keys::from_scan_code;
use super::view::PluginView;
use crate::EditorHandle;

/// How often VST2 plugins get to draw, in milliseconds.
const IDLE_INTERVAL: u32 = 30;
/// X11 counts keys from 8.
const FIRST_KEY: u8 = 8;

// Messages of the XEmbed protocol.
const XEMBED_EMBEDDED_NOTIFY: u32 = 0;
const XEMBED_WINDOW_ACTIVATE: u32 = 1;
const XEMBED_WINDOW_DEACTIVATE: u32 = 2;
const XEMBED_REQUEST_FOCUS: u32 = 3;
const XEMBED_FOCUS_IN: u32 = 4;
const XEMBED_FOCUS_OUT: u32 = 5;
const XEMBED_MAPPED: u32 = 1;

type XResult<T = ()> = Result<T, x11rb::errors::ReplyOrIdError>;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        UTF8_STRING,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        _NET_ACTIVE_WINDOW,
        _NET_SUPPORTING_WM_CHECK,
        _NET_WM_NAME,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DIALOG,
        _XEMBED,
        _XEMBED_INFO,
    }
}

/// The connection to the display and the plugin windows on it.
struct Host {
    conn: RustConnection,
    root: Window,
    atoms: Atoms,
    windows: RefCell<HashMap<Window, Rc<PluginWindow>>>,
    /// Reads what the display sends. The timer runs while there are windows.
    _reader: RefCell<Option<Source>>,
    timer: RefCell<Option<Source>>,
}

struct PluginWindow {
    id: Window,
    /// The plugin's own window inside this one.
    child: Cell<Option<Window>>,
    view: PluginView,
    frame: ComWrapper<PlugFrame>,
    keys: HeldKeys,
}

thread_local! {
    static HOST: RefCell<Option<Rc<Host>>> = const { RefCell::new(None) };
}

fn host() -> Option<Rc<Host>> {
    HOST.with_borrow(|h| h.clone())
}

/// The connection, made when the first window opens.
fn connect() -> Result<Rc<Host>, String> {
    if let Some(host) = host() {
        return Ok(host);
    }
    let (conn, screen) = x11rb::connect(None)
        .map_err(|e| format!("Plugin windows need an X11 display, or XWayland on Wayland ({e})"))?;
    survive_mistakes();
    let failed = |e: &dyn std::fmt::Display| format!("The display refused a plugin window: {e}");
    let root = conn.setup().roots[screen].root;
    let atoms = Atoms::new(&conn).map_err(|e| failed(&e))?.reply().map_err(|e| failed(&e))?;
    // A held key repeats as presses only, without a release before each.
    let repeats = PerClientFlag::DETECTABLE_AUTO_REPEAT;
    if conn.xkb_use_extension(1, 0).is_ok_and(|c| c.reply().is_ok_and(|r| r.supported)) {
        let none = Default::default();
        let _ = conn.xkb_per_client_flags(u16::from(XkbId::USE_CORE_KBD), repeats, repeats, none, none, none);
    }
    let reader = Source::reader(conn.stream().as_raw_fd(), read_events)?;
    let host = Rc::new(Host {
        conn,
        root,
        atoms,
        windows: RefCell::default(),
        _reader: RefCell::new(Some(reader)),
        timer: RefCell::default(),
    });
    HOST.set(Some(host.clone()));
    Ok(host)
}

/// Xlib, which most plugins use, ends the whole program over the smallest mistake one of them makes
/// unless somebody else decides about it. GTK does, but not on Wayland.
fn survive_mistakes() {
    type Handler = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
    type SetHandler = unsafe extern "C" fn(Option<Handler>) -> Option<Handler>;
    unsafe extern "C" fn ignore(_display: *mut c_void, _error: *mut c_void) -> c_int {
        0
    }
    let Ok(xlib) = (unsafe { libloading::Library::new("libX11.so.6") }) else { return };
    if let Ok(set) = unsafe { xlib.get::<SetHandler>(b"XSetErrorHandler\0") } {
        unsafe {
            // Setting none brings back Xlib's own, and tells which one was there before.
            let current = set(None);
            let default = set(None);
            let same = current.map(|h| h as usize) == default.map(|h| h as usize);
            set(if same { Some(ignore) } else { current });
        }
    }
    // Stays loaded, so that the plugins share it.
    std::mem::forget(xlib);
}

fn read_events() {
    let Some(host) = host() else { return };
    // Only the last of many sizes matters, and plugins are slow to follow each.
    let mut sizes: Vec<(Window, Window, u16, u16)> = Vec::new();
    loop {
        match host.conn.poll_for_event() {
            Ok(Some(event)) => {
                if let Event::ConfigureNotify(e) = &event {
                    sizes.retain(|(event, window, ..)| (*event, *window) != (e.event, e.window));
                    sizes.push((e.event, e.window, e.width, e.height));
                } else {
                    let _ = host.handle(event);
                }
            }
            Ok(None) => break,
            // The display is gone. Its windows went with it.
            Err(_) => {
                let open: Vec<_> = host.windows.borrow().keys().copied().collect();
                open.into_iter().for_each(|id| close(id as isize));
                HOST.take();
                return;
            }
        }
    }
    for (event, window, width, height) in sizes {
        let Some(w) = host.find(event) else { continue };
        if window == w.id {
            w.view.follow(width.into(), height.into());
        } else if w.child.get() == Some(window) && matches!(w.view, PluginView::Vst2(_)) && width >= 64 && height >= 48 {
            // VST2 plugins that change their size do it without asking.
            let _ = host.resize(w.id, width.into(), height.into(), false);
        }
    }
    let _ = host.conn.flush();
}

fn tick() {
    let Some(host) = host() else { return };
    let open: Vec<_> = host.windows.borrow().keys().copied().collect();
    // One may close another.
    open.into_iter().filter_map(|id| host.find(id)).for_each(|w| w.view.idle());
    // Events can also arrive together with an answer, and then the reader isn't called for them.
    read_events();
}

impl Host {
    /// Plugins may open and close windows themselves while they are called, so nothing stays borrowed.
    fn find(&self, id: Window) -> Option<Rc<PluginWindow>> {
        self.windows.borrow().get(&id).cloned()
    }

    fn create(&self, title: &str, owner: Window, resizable: bool, width: i32, height: i32) -> XResult<Window> {
        let id = self.conn.generate_id()?;
        let events = EventMask::STRUCTURE_NOTIFY
            | EventMask::SUBSTRUCTURE_NOTIFY
            | EventMask::FOCUS_CHANGE
            | EventMask::KEY_PRESS
            | EventMask::KEY_RELEASE;
        let black = self.conn.setup().roots.iter().find(|s| s.root == self.root).map_or(0, |s| s.black_pixel);
        let (w, h) = clamp(width, height);
        let look = CreateWindowAux::new().background_pixel(black).event_mask(events);
        self.conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            id,
            self.root,
            0,
            0,
            w,
            h,
            0,
            WindowClass::INPUT_OUTPUT,
            COPY_FROM_PARENT,
            &look,
        )?;
        let atoms = &self.atoms;
        let set = PropMode::REPLACE;
        self.conn.change_property8(set, id, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes())?;
        self.conn.change_property8(set, id, atoms._NET_WM_NAME, atoms.UTF8_STRING, title.as_bytes())?;
        self.conn.change_property8(set, id, AtomEnum::WM_CLASS, AtomEnum::STRING, b"ghostnote\0Ghostnote\0")?;
        self.conn.change_property32(set, id, atoms.WM_PROTOCOLS, AtomEnum::ATOM, &[atoms.WM_DELETE_WINDOW])?;
        // Stays above Ghostnote's own window.
        let kind = [atoms._NET_WM_WINDOW_TYPE_DIALOG];
        self.conn.change_property32(set, id, atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, &kind)?;
        if owner != NONE {
            self.conn.change_property32(set, id, AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW, &[owner])?;
        }
        WmHints { input: Some(true), ..WmHints::new() }.set(&self.conn, id)?;
        self.resize(id, width, height, resizable)?;
        // The plugin has a connection of its own, and looks for the window there right away.
        self.conn.get_input_focus()?.reply()?;
        Ok(id)
    }

    fn resize(&self, id: Window, width: i32, height: i32, resizable: bool) -> XResult {
        let (w, h) = clamp(width, height);
        let mut hints = WmSizeHints::new();
        if !resizable {
            hints.min_size = Some((w.into(), h.into()));
            hints.max_size = hints.min_size;
        }
        hints.set_normal_hints(&self.conn, id)?;
        self.conn.configure_window(id, &ConfigureWindowAux::new().width(u32::from(w)).height(u32::from(h)))?;
        self.conn.flush()?;
        Ok(())
    }

    /// Takes the note keys before the plugin gets them. It has the keyboard to itself otherwise.
    fn watch_keyboard(&self, id: Window) -> XResult {
        // Caps Lock and Num Lock count as modifiers here.
        for modifiers in [ModMask::default(), ModMask::SHIFT] {
            for locks in [ModMask::default(), ModMask::LOCK, ModMask::M2, ModMask::LOCK | ModMask::M2] {
                for key in (0..=u8::MAX - FIRST_KEY).filter(|k| from_scan_code((*k).into()).is_some()) {
                    self.conn.grab_key(false, id, modifiers | locks, key + FIRST_KEY, GrabMode::ASYNC, GrabMode::ASYNC)?;
                }
            }
        }
        Ok(())
    }

    /// The plugin put its window into ours.
    fn adopt(&self, w: &PluginWindow, child: Window) -> XResult {
        if w.child.get().is_some() {
            return Ok(());
        }
        w.child.set(Some(child));
        self.conn.change_window_attributes(
            child,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        self.tell(w, XEMBED_EMBEDDED_NOTIFY, w.id)?;
        self.show_child(w)
    }

    /// Plugins either show their window themselves, or say that the host should.
    fn show_child(&self, w: &PluginWindow) -> XResult {
        let Some(child) = w.child.get() else { return Ok(()) };
        let info = self.conn.get_property(false, child, self.atoms._XEMBED_INFO, AtomEnum::ANY, 0, 2)?.reply()?;
        if info.value32().and_then(|mut v| v.nth(1)).is_some_and(|flags| flags & XEMBED_MAPPED != 0) {
            self.conn.map_window(child)?;
        }
        Ok(())
    }

    fn tell(&self, w: &PluginWindow, message: u32, data: u32) -> XResult {
        let Some(child) = w.child.get() else { return Ok(()) };
        let event = ClientMessageEvent::new(32, child, self.atoms._XEMBED, [CURRENT_TIME, message, 0, data, 0]);
        self.conn.send_event(false, child, EventMask::NO_EVENT, event)?;
        Ok(())
    }

    fn handle(&self, event: Event) -> XResult {
        match event {
            Event::ClientMessage(e) => {
                let Some(w) = self.find(e.window) else { return Ok(()) };
                let data = e.data.as_data32();
                if e.type_ == self.atoms.WM_PROTOCOLS && data[0] == self.atoms.WM_DELETE_WINDOW {
                    close(w.id as isize);
                } else if e.type_ == self.atoms._XEMBED && data[1] == XEMBED_REQUEST_FOCUS {
                    self.conn.set_input_focus(InputFocus::PARENT, w.id, CURRENT_TIME)?;
                    self.tell(&w, XEMBED_FOCUS_IN, 0)?;
                }
            }
            Event::CreateNotify(e) => {
                if let Some(w) = self.find(e.parent) {
                    self.adopt(&w, e.window)?;
                }
            }
            Event::ReparentNotify(e) => {
                if let Some(w) = self.find(e.parent) {
                    self.adopt(&w, e.window)?;
                }
            }
            Event::PropertyNotify(e) if e.atom == self.atoms._XEMBED_INFO => {
                let owner = self.windows.borrow().values().find(|w| w.child.get() == Some(e.window)).cloned();
                if let Some(w) = owner {
                    self.show_child(&w)?;
                }
            }
            Event::DestroyNotify(e) => {
                if let Some(w) = self.find(e.event) {
                    if e.window == w.id {
                        close(w.id as isize);
                    } else if w.child.get() == Some(e.window) {
                        w.child.set(None);
                    }
                }
            }
            Event::FocusIn(e) => self.focus_changed(e, true)?,
            Event::FocusOut(e) => self.focus_changed(e, false)?,
            Event::KeyPress(e) => self.key(e, true)?,
            Event::KeyRelease(e) => self.key(e, false)?,
            _ => {}
        }
        Ok(())
    }

    fn focus_changed(&self, e: FocusInEvent, here: bool) -> XResult {
        // Grabbing the keyboard moves the focus for a moment, and the plugin's own window may take
        // it from ours. Neither changes which window is in use.
        let grabbing = matches!(e.mode, NotifyMode::GRAB | NotifyMode::UNGRAB);
        let inside = matches!(e.detail, NotifyDetail::INFERIOR | NotifyDetail::POINTER | NotifyDetail::POINTER_ROOT);
        let Some(w) = self.find(e.event).filter(|_| !grabbing && !inside) else { return Ok(()) };
        if here {
            self.tell(&w, XEMBED_WINDOW_ACTIVATE, 0)?;
            self.tell(&w, XEMBED_FOCUS_IN, 0)
        } else {
            self.let_go(&w)?;
            self.tell(&w, XEMBED_FOCUS_OUT, 0)?;
            self.tell(&w, XEMBED_WINDOW_DEACTIVATE, 0)
        }
    }

    /// Ends all notes held in a window.
    fn let_go(&self, w: &PluginWindow) -> XResult {
        if !w.keys.is_empty() {
            w.keys.release_all();
            self.conn.ungrab_keyboard(CURRENT_TIME)?;
        }
        Ok(())
    }

    fn key(&self, e: KeyPressEvent, down: bool) -> XResult {
        let Some(w) = self.find(e.event) else { return Ok(()) };
        let code = e.detail.checked_sub(FIRST_KEY).and_then(|k| from_scan_code(k.into()));
        let modified = e.state.intersects(KeyButMask::CONTROL | KeyButMask::MOD1 | KeyButMask::MOD4);
        if let Some(code) = code {
            if down && !modified {
                let first = w.keys.is_empty();
                if w.keys.press(code) {
                    if first {
                        // The key's own grab ends with it, even while others of a chord are held.
                        let how = GrabMode::ASYNC;
                        self.conn.grab_keyboard(false, w.id, e.time, how, how)?;
                    }
                    return Ok(());
                }
            } else if !down && w.keys.release(code) {
                if w.keys.is_empty() {
                    self.conn.ungrab_keyboard(e.time)?;
                }
                return Ok(());
            }
        }
        // Not for the app: the plugin gets what arrived here instead of there.
        if let Some(child) = w.child.get() {
            let passed_on = KeyPressEvent { event: child, child: NONE, ..e };
            self.conn.send_event(false, child, EventMask::NO_EVENT, passed_on)?;
        }
        Ok(())
    }

    fn show(&self, id: Window) -> XResult {
        self.conn.map_window(id)?;
        self.conn.configure_window(id, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?;
        let manager = self
            .conn
            .get_property(false, self.root, self.atoms._NET_SUPPORTING_WM_CHECK, AtomEnum::WINDOW, 0, 1)?
            .reply()?;
        if manager.value_len > 0 {
            // From the user, not from a program that pushes itself to the front.
            let event = ClientMessageEvent::new(32, id, self.atoms._NET_ACTIVE_WINDOW, [2, CURRENT_TIME, 0, 0, 0]);
            let to = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
            self.conn.send_event(false, self.root, to, event)?;
        } else {
            self.conn.set_input_focus(InputFocus::PARENT, id, CURRENT_TIME)?;
        }
        self.conn.flush()?;
        Ok(())
    }
}

fn clamp(width: i32, height: i32) -> (u16, u16) {
    (width.clamp(64, 16_384) as u16, height.clamp(48, 16_384) as u16)
}

/// Lets a VST3 plugin ask for a different window size, and gives it a part in the main loop: on
/// Linux plugins have no other way to hear from the display.
struct PlugFrame {
    window: Window,
    resizable: bool,
    readers: Mutex<Vec<(ComPtr<IEventHandler>, Source)>>,
    timers: Mutex<Vec<(ComPtr<ITimerHandler>, Source)>>,
}

impl Class for PlugFrame {
    type Interfaces = (IPlugFrame, IRunLoop);
}

impl IPlugFrameTrait for PlugFrame {
    unsafe fn resizeView(&self, view: *mut IPlugView, new_size: *mut ViewRect) -> tresult {
        if new_size.is_null() {
            return kInvalidArgument;
        }
        let Some(host) = host() else { return kResultFalse };
        let r = unsafe { *new_size };
        if host.resize(self.window, r.right - r.left, r.bottom - r.top, self.resizable).is_err() {
            return kResultFalse;
        }
        if let Some(v) = unsafe { ComRef::from_raw(view) } {
            unsafe { v.onSize(new_size) };
        }
        kResultOk
    }
}

impl IRunLoopTrait for PlugFrame {
    unsafe fn registerEventHandler(&self, handler: *mut IEventHandler, fd: c_int) -> tresult {
        let Some(handler) = (unsafe { ComRef::from_raw(handler) }).map(|h| h.to_com_ptr()) else {
            return kInvalidArgument;
        };
        let called = handler.clone();
        let source = Source::reader(fd, move || unsafe { called.onFDIsSet(fd) });
        add(&self.readers, handler, source)
    }

    unsafe fn unregisterEventHandler(&self, handler: *mut IEventHandler) -> tresult {
        remove(&self.readers, |h| h.as_ptr() == handler)
    }

    unsafe fn registerTimer(&self, handler: *mut ITimerHandler, milliseconds: u64) -> tresult {
        let Some(handler) = (unsafe { ComRef::from_raw(handler) }).map(|h| h.to_com_ptr()) else {
            return kInvalidArgument;
        };
        let called = handler.clone();
        let every = u32::try_from(milliseconds).unwrap_or(u32::MAX);
        let source = Source::timer(every, move || unsafe { called.onTimer() });
        add(&self.timers, handler, source)
    }

    unsafe fn unregisterTimer(&self, handler: *mut ITimerHandler) -> tresult {
        remove(&self.timers, |h| h.as_ptr() == handler)
    }
}

fn add<H>(list: &Mutex<Vec<(H, Source)>>, handler: H, source: Result<Source, String>) -> tresult {
    match (list.lock(), source) {
        (Ok(mut list), Ok(source)) => {
            list.push((handler, source));
            kResultOk
        }
        _ => kResultFalse,
    }
}

fn remove<H>(list: &Mutex<Vec<(H, Source)>>, is_it: impl Fn(&H) -> bool) -> tresult {
    let Ok(mut all) = list.lock() else { return kResultFalse };
    let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut *all).into_iter().partition(|(h, _)| is_it(h));
    *all = kept;
    // Letting go of a handler runs the plugin's code, which may come back here.
    drop(all);
    if gone.is_empty() { kResultFalse } else { kResultOk }
}

impl PlugFrame {
    /// Forgets what a plugin left behind.
    fn clear(&self) {
        remove(&self.readers, |_| true);
        remove(&self.timers, |_| true);
    }
}

pub fn open(handle: &EditorHandle, title: &str, owner: isize, tag: u32) -> Result<isize, String> {
    // Ask the plugin for its view before making a window, so failures leave nothing behind.
    let view = PluginView::create(handle)?;
    let host = connect()?;
    let resizable = view.resizable();
    let (width, height) = view.size().unwrap_or((640, 420));
    let refused = |e| format!("The display refused a plugin window: {e}");
    let id = host.create(title, owner as Window, resizable, width, height).map_err(refused)?;

    let frame = ComWrapper::new(PlugFrame { window: id, resizable, readers: Mutex::default(), timers: Mutex::default() });
    let frame_ptr = frame.as_com_ref::<IPlugFrame>().map_or(std::ptr::null_mut(), |f| f.as_ptr());
    if let Err(e) = view.attach(id as usize as *mut c_void, frame_ptr) {
        frame.clear();
        let _ = host.conn.destroy_window(id);
        let _ = host.conn.flush();
        return Err(e);
    }
    let window = PluginWindow { id, child: Cell::new(None), view, frame, keys: HeldKeys::new(tag) };
    let window = Rc::new(window);
    host.windows.borrow_mut().insert(id, window.clone());

    let shown = (|| -> XResult {
        // Some plugins only know their size once they are open.
        if let Some(size) = window.view.size().filter(|s| *s != (width, height)) {
            host.resize(id, size.0, size.1, resizable)?;
        }
        if let Some(child) = host.conn.query_tree(id)?.reply()?.children.first() {
            let _ = host.adopt(&window, *child);
        }
        host.watch_keyboard(id)?;
        host.show(id)
    })();
    let timer = match (shown, &mut *host.timer.borrow_mut()) {
        (Ok(()), Some(_)) => Ok(()),
        (Ok(()), none) => Source::timer(IDLE_INTERVAL, tick).map(|t| *none = Some(t)),
        (Err(e), _) => Err(refused(e)),
    };
    if let Err(e) = timer {
        close(id as isize);
        return Err(e);
    }
    Ok(id as isize)
}

pub fn is_open(id: isize) -> bool {
    host().is_some_and(|h| h.find(id as Window).is_some())
}

pub fn focus(id: isize) {
    if let Some(host) = host().filter(|h| h.find(id as Window).is_some()) {
        let _ = host.show(id as Window);
    }
}

pub fn close(id: isize) {
    let Some(host) = host() else { return };
    let Some(w) = host.windows.borrow_mut().remove(&(id as Window)) else { return };
    let _ = host.let_go(&w);
    w.view.detach();
    w.frame.clear();
    let _ = host.conn.destroy_window(w.id);
    let _ = host.conn.flush();
    if host.windows.borrow().is_empty() {
        host.timer.take();
    }
}
