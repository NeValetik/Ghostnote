//! Native windows that host a plugin's own editor.
//!
//! Everything here must run on the app's main thread: the window belongs to the thread that
//! created it, and its messages are dispatched by that thread's event loop (Tauri's).

mod keys;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
#[path = "unsupported.rs"]
mod system;
#[cfg(target_os = "linux")]
mod glib;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod view;

use crate::EditorHandle;

/// An open editor window. Dropping this does not close it; call [`EditorWindow::close`].
pub struct EditorWindow {
    id: isize,
}

impl EditorWindow {
    /// The system's own name for the window: an `HWND` on Windows, the window number on macOS, an
    /// X11 window on Linux.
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

#[cfg_attr(not(any(windows, target_os = "macos", target_os = "linux")), allow(dead_code))]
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

/// The note keys held down in one window, so that none is left sounding when the window closes or
/// loses the keyboard before the key is let go.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
struct HeldKeys {
    tag: u32,
    down: std::cell::RefCell<Vec<&'static str>>,
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
impl HeldKeys {
    fn new(tag: u32) -> Self {
        Self { tag, down: Default::default() }
    }

    /// Whether the app took the key.
    fn press(&self, code: &'static str) -> bool {
        let repeat = self.down.borrow().contains(&code);
        let taken = forward_key(self.tag, code, true, repeat);
        if taken && !repeat {
            self.down.borrow_mut().push(code);
        }
        taken
    }

    /// Whether it was the app that took the key when it was pressed.
    fn release(&self, code: &'static str) -> bool {
        let mut down = self.down.borrow_mut();
        let Some(i) = down.iter().position(|c| *c == code) else { return false };
        down.remove(i);
        drop(down);
        forward_key(self.tag, code, false, false);
        true
    }

    #[cfg(target_os = "linux")]
    fn is_empty(&self) -> bool {
        self.down.borrow().is_empty()
    }

    fn release_all(&self) {
        for code in self.down.take() {
            forward_key(self.tag, code, false, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn held_keys_repeat_and_are_let_go_once() {
        let keys = HeldKeys::new(7);
        assert!(!keys.press("KeyZ"), "nobody listens yet, so the plugin keeps its keys");
        assert!(!keys.release("KeyZ"));

        let heard = Arc::new(Mutex::new(Vec::new()));
        let log = heard.clone();
        set_key_forwarder(Box::new(move |tag, code, down, repeat| log.lock().unwrap().push((tag, code, down, repeat))));
        assert!(keys.press("KeyZ") && keys.press("KeyZ") && keys.press("KeyX"));
        assert!(keys.release("KeyZ"));
        assert!(!keys.release("KeyZ"));
        keys.release_all();
        keys.release_all();
        assert_eq!(
            *heard.lock().unwrap(),
            [
                (7, "KeyZ", true, false),
                (7, "KeyZ", true, true),
                (7, "KeyX", true, false),
                (7, "KeyZ", false, false),
                (7, "KeyX", false, false),
            ]
        );
    }
}
