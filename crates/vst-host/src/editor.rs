//! Native windows that host a plugin's own editor.
//!
//! Everything here must run on the app's main thread: the window belongs to the thread that
//! created it, and its messages are dispatched by that thread's event loop (Tauri's).

#[cfg(not(windows))]
use crate::EditorHandle;

/// An open editor window. Dropping this does not close it; call [`EditorWindow::close`].
pub struct EditorWindow {
    #[cfg_attr(not(windows), allow(dead_code))]
    hwnd: isize,
}

/// A key the app plays notes with, pressed while a plugin window had focus:
/// `(tag passed to open, KeyboardEvent.code-style name, pressed, auto-repeat)`.
pub type KeyForwarder = Box<dyn Fn(u32, &'static str, bool, bool) + Send + 'static>;

static KEY_FORWARDER: std::sync::Mutex<Option<KeyForwarder>> = std::sync::Mutex::new(None);

/// Sets where note keys typed into plugin windows go. Plugin editors (JUCE ones especially)
/// often have their own on-screen keyboard with a different layout; forwarding keeps the app's
/// computer-keyboard mapping working while a plugin window has focus.
pub fn set_key_forwarder(f: KeyForwarder) {
    if let Ok(mut slot) = KEY_FORWARDER.lock() {
        *slot = Some(f);
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn forward_key(tag: u32, code: &'static str, down: bool, repeat: bool) -> bool {
    match KEY_FORWARDER.try_lock() {
        Ok(slot) => match slot.as_ref() {
            Some(f) => {
                f(tag, code, down, repeat);
                true
            }
            None => false,
        },
        Err(_) => false,
    }
}

#[cfg(not(windows))]
pub fn open(
    _handle: &EditorHandle,
    _title: &str,
    _owner: isize,
    _tag: u32,
) -> Result<EditorWindow, String> {
    Err("Plugin editor windows are only supported on Windows so far".into())
}

#[cfg(not(windows))]
impl EditorWindow {
    pub fn is_open(&self) -> bool {
        false
    }
    pub fn focus(&self) {}
    pub fn close(&self) {}
}

#[cfg(windows)]
pub use win::open;

#[cfg(windows)]
mod win {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::{Mutex, Once};

    use vst3::Steinberg::{
        IPlugFrame, IPlugFrameTrait, IPlugView, IPlugViewTrait, ViewRect, kPlatformTypeHWND,
        kResultOk, kResultTrue, tresult,
    };
    use vst3::Steinberg::Vst::IEditControllerTrait;
    use vst3::{Class, ComPtr, ComRef, ComWrapper};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, GetKeyState, VK_CONTROL, VK_MENU};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    use super::EditorWindow;
    use crate::EditorHandle;
    use crate::vst2::Vst2Editor;

    const CLASS_NAME: &str = "DepecheStudioPluginEditor";
    const IDLE_TIMER: usize = 1;

    /// Open editor windows and the tag (channel id) each was opened with.
    static WINDOW_TAGS: Mutex<Option<HashMap<isize, u32>>> = Mutex::new(None);

    fn tag_of(root: HWND) -> Option<u32> {
        WINDOW_TAGS.try_lock().ok()?.as_ref()?.get(&(root as isize)).copied()
    }

    /// Physical key (scan code) to the `KeyboardEvent.code` name the app's note keys use, so
    /// it's independent of keyboard layout, like the browser's `code`.
    fn key_code(scan: u32) -> Option<&'static str> {
        Some(match scan {
            0x2C => "KeyZ",
            0x1F => "KeyS",
            0x2D => "KeyX",
            0x20 => "KeyD",
            0x2E => "KeyC",
            0x2F => "KeyV",
            0x22 => "KeyG",
            0x30 => "KeyB",
            0x23 => "KeyH",
            0x31 => "KeyN",
            0x24 => "KeyJ",
            0x32 => "KeyM",
            0x10 => "KeyQ",
            0x03 => "Digit2",
            0x11 => "KeyW",
            0x04 => "Digit3",
            0x12 => "KeyE",
            0x13 => "KeyR",
            0x06 => "Digit5",
            0x14 => "KeyT",
            0x07 => "Digit6",
            0x15 => "KeyY",
            0x08 => "Digit7",
            0x16 => "KeyU",
            0x17 => "KeyI",
            0x1A => "BracketLeft",
            0x1B => "BracketRight",
            0x39 => "Space",
            _ => return None,
        })
    }

    /// Sees keyboard messages on the main thread before any window does.
    unsafe extern "system" fn keyboard_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let focus = unsafe { GetFocus() };
            let root = if focus.is_null() {
                focus
            } else {
                unsafe { GetAncestor(focus, GA_ROOT) }
            };
            let modifier = unsafe { GetKeyState(VK_CONTROL as i32) < 0 || GetKeyState(VK_MENU as i32) < 0 };
            let scan = ((lp >> 16) & 0xff) as u32;
            let extended = (lp >> 24) & 1 == 1;
            if !root.is_null() && !modifier && !extended {
                if let (Some(tag), Some(name)) = (tag_of(root), key_code(scan)) {
                    let down = (lp >> 31) & 1 == 0;
                    let repeat = down && (lp >> 30) & 1 == 1;
                    if super::forward_key(tag, name, down, repeat) {
                        // Swallow it so the plugin's own keyboard doesn't play a second note.
                        return 1;
                    }
                }
            }
        }
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wp, lp) }
    }

    fn install_keyboard_hook() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| unsafe {
            SetWindowsHookExW(WH_KEYBOARD, Some(keyboard_hook), std::ptr::null_mut(), GetCurrentThreadId());
        });
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// What's attached to a window; owned by the window through GWLP_USERDATA.
    enum Attached {
        Vst3 {
            view: ComPtr<IPlugView>,
            _frame: ComWrapper<PlugFrame>,
            resizable: bool,
        },
        Vst2(Vst2Editor),
    }

    /// Lets a VST3 editor ask for a different window size.
    struct PlugFrame {
        hwnd: std::cell::Cell<isize>,
        style: u32,
    }

    unsafe impl Send for PlugFrame {}
    unsafe impl Sync for PlugFrame {}

    impl Class for PlugFrame {
        type Interfaces = (IPlugFrame,);
    }

    impl IPlugFrameTrait for PlugFrame {
        unsafe fn resizeView(&self, view: *mut IPlugView, new_size: *mut ViewRect) -> tresult {
            let hwnd = self.hwnd.get() as HWND;
            if hwnd.is_null() || new_size.is_null() {
                return vst3::Steinberg::kInvalidArgument;
            }
            let r = unsafe { *new_size };
            set_client_size(hwnd, self.style, r.right - r.left, r.bottom - r.top);
            if let Some(v) = unsafe { ComRef::from_raw(view) } {
                unsafe { v.onSize(new_size) };
            }
            kResultOk
        }
    }

    fn set_client_size(hwnd: HWND, style: u32, w: i32, h: i32) {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: w.max(64),
            bottom: h.max(48),
        };
        unsafe {
            AdjustWindowRectEx(&mut rect, style, 0, 0);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    fn register_class() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| unsafe {
            let name = wide(CLASS_NAME);
            let class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: GetModuleHandleW(std::ptr::null()),
                hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: GetStockObject(BLACK_BRUSH) as HBRUSH,
                lpszMenuName: std::ptr::null(),
                lpszClassName: name.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            RegisterClassExW(&class);
            // The class keeps a pointer to the name; keep it alive for the process lifetime.
            std::mem::forget(name);
        });
    }

    fn attached(hwnd: HWND) -> Option<&'static mut Attached> {
        unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Attached).as_mut() }
    }

    fn detach(hwnd: HWND) {
        let Some(att) = attached(hwnd) else { return };
        unsafe {
            match att {
                Attached::Vst3 { view, .. } => {
                    view.setFrame(std::ptr::null_mut());
                    view.removed();
                }
                Attached::Vst2(ed) => {
                    KillTimer(hwnd, IDLE_TIMER);
                    ed.close();
                }
            }
        }
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_TIMER if wp == IDLE_TIMER => {
                if let Some(Attached::Vst2(ed)) = attached(hwnd) {
                    ed.idle();
                }
                0
            }
            WM_SIZE => {
                // A resizable VST3 view follows the window when the user drags its border.
                if let Some(Attached::Vst3 { view, resizable: true, .. }) = attached(hwnd) {
                    let (w, h) = ((lp & 0xffff) as i32, ((lp >> 16) & 0xffff) as i32);
                    unsafe {
                        let mut cur: ViewRect = std::mem::zeroed();
                        view.getSize(&mut cur);
                        if cur.right - cur.left != w || cur.bottom - cur.top != h {
                            let mut r = ViewRect { left: 0, top: 0, right: w, bottom: h };
                            // The plugin may round the size to what it supports.
                            view.checkSizeConstraint(&mut r);
                            view.onSize(&mut r);
                        }
                    }
                }
                0
            }
            WM_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                0
            }
            // Also reached when the app window is destroyed with editors still open (owned
            // windows get no WM_CLOSE). The plugin's own child window still exists here, so
            // the plugin can tear it down properly.
            WM_DESTROY => {
                detach(hwnd);
                0
            }
            WM_NCDESTROY => {
                if let Ok(mut tags) = WINDOW_TAGS.lock() {
                    if let Some(map) = tags.as_mut() {
                        map.remove(&(hwnd as isize));
                    }
                }
                let ptr = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) } as *mut Attached;
                if !ptr.is_null() {
                    drop(unsafe { Box::from_raw(ptr) });
                }
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    /// Opens the plugin's editor in a new window owned by `owner` (the app's main window).
    /// `tag` comes back with keys forwarded from this window.
    pub fn open(
        handle: &EditorHandle,
        title: &str,
        owner: isize,
        tag: u32,
    ) -> Result<EditorWindow, String> {
        register_class();
        install_keyboard_hook();
        let base_style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;

        // Ask the plugin for its view before creating a window, so failures leave nothing behind.
        enum Pending {
            Vst3(ComPtr<IPlugView>, bool),
            Vst2(Vst2Editor),
        }
        let pending = match handle {
            EditorHandle::Vst3(ed) => {
                let ctrl = ed.controller.as_ref().ok_or("This plugin has no editor")?;
                let view = unsafe { ComPtr::from_raw(ctrl.createView(c"editor".as_ptr())) }
                    .ok_or("This plugin has no editor")?;
                if unsafe { view.isPlatformTypeSupported(kPlatformTypeHWND) } != kResultTrue {
                    return Err("This plugin's editor doesn't support Windows".into());
                }
                let resizable = unsafe { view.canResize() } == kResultTrue;
                Pending::Vst3(view, resizable)
            }
            EditorHandle::Vst2(ed) => {
                if !ed.has_editor {
                    return Err("This plugin has no editor".into());
                }
                Pending::Vst2(ed.clone_handle())
            }
            EditorHandle::None => return Err("This plugin has no editor".into()),
        };
        let style = match &pending {
            Pending::Vst3(_, true) => base_style | WS_THICKFRAME | WS_MAXIMIZEBOX,
            _ => base_style,
        };

        let title_w = wide(title);
        let class_w = wide(CLASS_NAME);
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_w.as_ptr(),
                title_w.as_ptr(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                640,
                420,
                owner as HWND,
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err("Could not create the editor window".into());
        }

        let attached = match pending {
            Pending::Vst3(view, resizable) => {
                let frame = ComWrapper::new(PlugFrame {
                    hwnd: std::cell::Cell::new(hwnd as isize),
                    style,
                });
                unsafe {
                    if let Some(f) = frame.as_com_ref::<IPlugFrame>() {
                        view.setFrame(f.as_ptr());
                    }
                    if view.attached(hwnd as *mut c_void, kPlatformTypeHWND) != kResultOk {
                        view.setFrame(std::ptr::null_mut());
                        DestroyWindow(hwnd);
                        return Err("The plugin's editor failed to open".into());
                    }
                    let mut r: ViewRect = std::mem::zeroed();
                    if view.getSize(&mut r) == kResultOk {
                        set_client_size(hwnd, style, r.right - r.left, r.bottom - r.top);
                    }
                }
                Attached::Vst3 {
                    view,
                    _frame: frame,
                    resizable,
                }
            }
            Pending::Vst2(ed) => {
                ed.open(hwnd as *mut c_void);
                if let Some((w, h)) = ed.size() {
                    set_client_size(hwnd, style, w, h);
                }
                unsafe { SetTimer(hwnd, IDLE_TIMER, 30, None) };
                Attached::Vst2(ed)
            }
        };

        if let Ok(mut tags) = WINDOW_TAGS.lock() {
            tags.get_or_insert_with(HashMap::new).insert(hwnd as isize, tag);
        }
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(Box::new(attached)) as isize);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
        Ok(EditorWindow { hwnd: hwnd as isize })
    }

    impl EditorWindow {
        pub fn is_open(&self) -> bool {
            unsafe { IsWindow(self.hwnd as HWND) != 0 }
        }

        pub fn focus(&self) {
            unsafe {
                let hwnd = self.hwnd as HWND;
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
            }
        }

        /// Detaches the plugin's view and destroys the window.
        pub fn close(&self) {
            if self.is_open() {
                unsafe { SendMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0) };
            }
        }
    }
}
