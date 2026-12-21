//! The editor as a child window of whatever window the host gives us (Windows only).
//!
//! VST3 calls every method here on the host's GUI thread, which also runs the message loop that
//! dispatches to `wnd_proc`, so nothing in this file is ever used by two threads.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use vst3::Steinberg::*;
use vst3::Class;
use windows_sys::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, DIB_RGB_COLORS, EndPaint, InvalidateRect, PAINTSTRUCT, SRCCOPY,
    ScreenToClient, StretchDIBits,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::guitar;
use super::paint::Fonts;
use super::{Changed, Editor, HEIGHT, WIDTH};
use crate::plugin::Edits;

const CLASS_NAME: &str = "GhostnoteGuitarEditor";
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER: usize = 1;

struct Content {
    editor: Editor,
    /// The frame as Windows wants it: BGRA.
    pixels: Vec<u32>,
    size: (i32, i32),
}

type SharedContent = Rc<RefCell<Content>>;

/// The `IPlugView` handed to the host.
pub struct EditorView {
    content: SharedContent,
    hwnd: Cell<HWND>,
    size: Cell<(i32, i32)>,
    sized_by_host: Cell<bool>,
}

impl Class for EditorView {
    type Interfaces = (IPlugView, IPlugViewContentScaleSupport);
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The module this code is in: the plugin, not the host's executable.
fn module() -> HMODULE {
    let mut h = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    unsafe { GetModuleHandleExW(flags, wnd_proc as *const () as *const u16, &mut h) };
    h
}

fn register() {
    let name = wide(CLASS_NAME);
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: module(),
        hIcon: std::ptr::null_mut(),
        hCursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: name.as_ptr(),
        hIconSm: std::ptr::null_mut(),
    };
    // Fails harmlessly when another instance has already registered it.
    unsafe { RegisterClassExW(&class) };
}

/// Forgets the window class before the plugin is unloaded.
pub fn unregister() {
    unsafe { UnregisterClassW(wide(CLASS_NAME).as_ptr(), module()) };
}

fn scaled(scale: f32) -> (i32, i32) {
    ((WIDTH * scale).round() as i32, (HEIGHT * scale).round() as i32)
}

impl EditorView {
    pub fn new(edits: Edits) -> Option<Self> {
        let editor = Editor::new(edits, Fonts::system()?);
        let size = scaled(unsafe { GetDpiForSystem() }.max(96) as f32 / 96.0);
        Some(Self {
            content: Rc::new(RefCell::new(Content { editor, pixels: Vec::new(), size })),
            hwnd: Cell::new(std::ptr::null_mut()),
            size: Cell::new(size),
            sized_by_host: Cell::new(false),
        })
    }

    fn resize(&self, w: i32, h: i32) {
        self.size.set((w, h));
        let hwnd = self.hwnd.get();
        if !hwnd.is_null() {
            unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE) };
        }
    }

    fn close(&self) {
        let hwnd = self.hwnd.replace(std::ptr::null_mut());
        if !hwnd.is_null() {
            unsafe { DestroyWindow(hwnd) };
        }
    }
}

impl Drop for EditorView {
    fn drop(&mut self) {
        self.close();
    }
}

impl IPlugViewTrait for EditorView {
    unsafe fn isPlatformTypeSupported(&self, kind: FIDString) -> tresult {
        let hwnd = !kind.is_null()
            && unsafe { std::ffi::CStr::from_ptr(kind) == std::ffi::CStr::from_ptr(kPlatformTypeHWND) };
        if hwnd { kResultTrue } else { kResultFalse }
    }

    unsafe fn attached(&self, parent: *mut c_void, kind: FIDString) -> tresult {
        if parent.is_null() || unsafe { self.isPlatformTypeSupported(kind) } != kResultTrue || !self.hwnd.get().is_null() {
            return kResultFalse;
        }
        register();
        let parent = parent as HWND;
        if !self.sized_by_host.get() {
            self.size.set(scaled(unsafe { GetDpiForWindow(parent) }.max(96) as f32 / 96.0));
        }
        let (w, h) = self.size.get();
        // The window owns a reference to the content, returned in WM_NCDESTROY.
        let content = Rc::into_raw(Rc::clone(&self.content));
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                wide(CLASS_NAME).as_ptr(),
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                0,
                0,
                w,
                h,
                parent,
                std::ptr::null_mut(),
                module(),
                content as *const c_void,
            )
        };
        if hwnd.is_null() {
            return kResultFalse;
        }
        self.hwnd.set(hwnd);
        unsafe { SetTimer(hwnd, TIMER, 16, None) };
        kResultOk
    }

    unsafe fn removed(&self) -> tresult {
        self.close();
        kResultOk
    }

    unsafe fn onWheel(&self, _distance: f32) -> tresult {
        kResultFalse
    }

    unsafe fn onKeyDown(&self, _key: char16, _code: int16, _modifiers: int16) -> tresult {
        kResultFalse
    }

    unsafe fn onKeyUp(&self, _key: char16, _code: int16, _modifiers: int16) -> tresult {
        kResultFalse
    }

    unsafe fn getSize(&self, size: *mut ViewRect) -> tresult {
        let Some(r) = (unsafe { size.as_mut() }) else { return kInvalidArgument };
        let (w, h) = self.size.get();
        *r = ViewRect { left: 0, top: 0, right: w, bottom: h };
        kResultOk
    }

    unsafe fn onSize(&self, size: *mut ViewRect) -> tresult {
        let Some(r) = (unsafe { size.as_ref() }) else { return kInvalidArgument };
        self.sized_by_host.set(true);
        self.resize(r.right - r.left, r.bottom - r.top);
        kResultOk
    }

    unsafe fn onFocus(&self, _state: TBool) -> tresult {
        kResultOk
    }

    unsafe fn setFrame(&self, _frame: *mut IPlugFrame) -> tresult {
        kResultOk
    }

    unsafe fn canResize(&self) -> tresult {
        kResultTrue
    }

    unsafe fn checkSizeConstraint(&self, rect: *mut ViewRect) -> tresult {
        let Some(r) = (unsafe { rect.as_mut() }) else { return kInvalidArgument };
        // Any shape works (the picture is centred); it just has to stay readable.
        let (w, h) = scaled(0.6);
        r.right = r.left + (r.right - r.left).max(w);
        r.bottom = r.top + (r.bottom - r.top).max(h);
        kResultTrue
    }
}

impl IPlugViewContentScaleSupportTrait for EditorView {
    unsafe fn setContentScaleFactor(&self, factor: IPlugViewContentScaleSupport_::ScaleFactor) -> tresult {
        if !(0.5..=8.0).contains(&factor) {
            return kInvalidArgument;
        }
        let (w, h) = scaled(factor);
        self.resize(w, h);
        self.sized_by_host.set(true);
        kResultOk
    }
}

impl Content {
    /// Scale and top left corner of the picture inside the window.
    fn fit(&self) -> (f32, i32, i32) {
        let (w, h) = self.size;
        let scale = (w as f32 / WIDTH).min(h as f32 / HEIGHT).max(0.1);
        let (pw, ph) = scaled(scale);
        (scale, (w - pw) / 2, (h - ph) / 2)
    }

    fn to_units(&self, x: i32, y: i32) -> (f32, f32) {
        let (scale, ox, oy) = self.fit();
        ((x - ox) as f32 / scale, (y - oy) as f32 / scale)
    }

    fn paint(&mut self, hwnd: HWND) {
        let (scale, ox, oy) = self.fit();
        let (w, h) = self.size;
        let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
        let dc = unsafe { BeginPaint(hwnd, &mut ps) };
        if w > 0 && h > 0 {
            self.pixels.resize((w * h) as usize, 0);
            if let Some(frame) = self.editor.render(scale) {
                let (fw, fh) = (frame.width() as i32, frame.height() as i32);
                if (fw, fh) != (w, h) {
                    self.pixels.fill(0xff0f0f0f);
                }
                for y in 0..fh.min(h - oy) {
                    let src = &frame.pixels()[(y * fw) as usize..][..fw.min(w - ox) as usize];
                    let dst = &mut self.pixels[((y + oy) * w + ox) as usize..];
                    for (d, s) in dst.iter_mut().zip(src) {
                        *d = 0xff00_0000 | (s.red() as u32) << 16 | (s.green() as u32) << 8 | s.blue() as u32;
                    }
                }
                let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
                info.bmiHeader = BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    // Negative: the first row is the top one.
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..info.bmiHeader
                };
                let bits = self.pixels.as_ptr() as *const c_void;
                unsafe { StretchDIBits(dc, 0, 0, w, h, 0, 0, w, h, bits, &info, DIB_RGB_COLORS, SRCCOPY) };
            }
        }
        unsafe { EndPaint(hwnd, &ps) };
    }

    fn invalidate(&self, hwnd: HWND, changed: Changed) {
        let (scale, ox, oy) = self.fit();
        let px = |v: f32, o: i32| (v * scale) as i32 + o;
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| RECT {
            left: px(x0, ox),
            top: px(y0, oy),
            right: px(x1, ox) + 1,
            bottom: px(y1, oy) + 1,
        };
        match changed {
            Changed::Nothing => {}
            Changed::All => unsafe {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            },
            Changed::Motion => unsafe {
                InvalidateRect(hwnd, &rect(0.0, guitar::Y, WIDTH, guitar::Y + guitar::H), 0);
                InvalidateRect(hwnd, &rect(WIDTH - 180.0, 12.0, WIDTH, 34.0), 0);
            },
        }
    }
}

fn point(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xffff) as i16 as i32, (lp >> 16 & 0xffff) as i16 as i32)
}

fn handle(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, content: &SharedContent) -> Option<LRESULT> {
    let shift = || unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
    // Telling the host about a change can make it send this window another message before the
    // first is done; those are left to Windows.
    let mut c = content.try_borrow_mut().ok()?;
    match msg {
        WM_PAINT => c.paint(hwnd),
        WM_ERASEBKGND => return Some(1),
        WM_TIMER => {
            let changed = c.editor.tick();
            c.invalidate(hwnd, changed);
        }
        WM_SIZE => {
            c.size = point(lp);
            c.invalidate(hwnd, Changed::All);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = point(lp);
            let (x, y) = c.to_units(x, y);
            if msg == WM_LBUTTONDOWN { c.editor.mouse_down(x, y) } else { c.editor.double_click(x, y) }
            drop(c);
            unsafe {
                SetFocus(hwnd);
                SetCapture(hwnd);
            }
        }
        WM_MOUSEMOVE => {
            let (x, y) = point(lp);
            let (x, y) = c.to_units(x, y);
            c.editor.mouse_move(x, y, shift());
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe { TrackMouseEvent(&mut track) };
        }
        WM_LBUTTONUP => {
            c.editor.mouse_up();
            drop(c);
            unsafe { ReleaseCapture() };
        }
        // Another window took the mouse in the middle of a drag.
        WM_CAPTURECHANGED => c.editor.mouse_up(),
        WM_MOUSELEAVE => c.editor.mouse_leave(),
        WM_MOUSEWHEEL => {
            let (x, y) = point(lp);
            let mut p = windows_sys::Win32::Foundation::POINT { x, y };
            unsafe { ScreenToClient(hwnd, &mut p) };
            let (x, y) = c.to_units(p.x, p.y);
            let notches = (wp >> 16 & 0xffff) as i16 as f32 / 120.0;
            if !c.editor.wheel(x, y, notches, shift()) {
                return None;
            }
        }
        _ => return None,
    }
    Some(0)
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let create = unsafe { &*(lp as *const CREATESTRUCTW) };
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize) };
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<Content>;
    if !ptr.is_null() {
        if msg == WM_NCDESTROY {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Rc::from_raw(ptr));
            }
        } else {
            // Kept alive through the message even if handling it closes the window.
            let content = unsafe {
                Rc::increment_strong_count(ptr);
                Rc::from_raw(ptr)
            };
            // A panic must not unwind into the host.
            let done = catch_unwind(AssertUnwindSafe(|| handle(hwnd, msg, wp, lp, &content)));
            if let Ok(Some(result)) = done {
                return result;
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
