//! The keys the app plays notes with, by the name `KeyboardEvent.code` gives them. They are told
//! apart by their place on the keyboard, whatever the layout, like in the browser.

/// By PC scan code. Linux numbers these keys the same way.
#[cfg(any(windows, target_os = "linux", test))]
pub fn from_scan_code(scan: u32) -> Option<&'static str> {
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
