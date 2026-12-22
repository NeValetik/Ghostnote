//! Native windows that host a plugin's own editor.
//!
//! Everything here must run on the app's main thread: the window belongs to the thread that
//! created it, and its messages are dispatched by that thread's event loop (Tauri's).

mod keys;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(not(windows))]
#[path = "unsupported.rs"]
mod system;

use crate::EditorHandle;

/// An open editor window. Dropping this does not close it; call [`EditorWindow::close`].
pub struct EditorWindow {
    id: isize,
}

impl EditorWindow {
    /// The system's own name for the window: an `HWND` on Windows.
    pub fn id(&self) -> isize {
        self.id
    }

    pub fn is_open(&self) -> bool {
        system::is_open(self.id)
    }

    pub fn focus(&self) {
        system::focus(self.id);
    }

    /// Detaches the plugin's view and destroys the window.
    pub fn close(&self) {
        system::close(self.id);
    }
}

/// Opens the plugin's editor in a new window owned by `owner` (the app's main window).
/// `tag` comes back with keys forwarded from this window.
pub fn open(handle: &EditorHandle, title: &str, owner: isize, tag: u32) -> Result<EditorWindow, String> {
    system::open(handle, title, owner, tag).map(|id| EditorWindow { id })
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
