//! Systems without plugin windows. The app shows the plugin's parameters instead.

use crate::EditorHandle;

pub fn open(_handle: &EditorHandle, _title: &str, _owner: isize, _tag: u32) -> Result<isize, String> {
    Err("Plugin windows are not supported on this system".into())
}

pub fn is_open(_id: isize) -> bool {
    false
}

pub fn focus(_id: isize) {}

pub fn close(_id: isize) {}
