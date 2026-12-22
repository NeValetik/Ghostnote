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

/// By virtual key code.
#[cfg(any(target_os = "macos", test))]
pub fn from_mac_key_code(key: u16) -> Option<&'static str> {
    Some(match key {
        6 => "KeyZ",
        1 => "KeyS",
        7 => "KeyX",
        2 => "KeyD",
        8 => "KeyC",
        9 => "KeyV",
        5 => "KeyG",
        11 => "KeyB",
        4 => "KeyH",
        45 => "KeyN",
        38 => "KeyJ",
        46 => "KeyM",
        12 => "KeyQ",
        19 => "Digit2",
        13 => "KeyW",
        20 => "Digit3",
        14 => "KeyE",
        15 => "KeyR",
        23 => "Digit5",
        17 => "KeyT",
        22 => "Digit6",
        16 => "KeyY",
        26 => "Digit7",
        32 => "KeyU",
        34 => "KeyI",
        33 => "BracketLeft",
        30 => "BracketRight",
        49 => "Space",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_system_forwards_the_same_keys() {
        let pc: Vec<_> = (0..256).filter_map(from_scan_code).collect();
        let mac: Vec<_> = (0..256).filter_map(from_mac_key_code).collect();
        assert_eq!(pc.len(), 28);
        assert_eq!(pc.iter().collect::<BTreeSet<_>>().len(), pc.len(), "each key once");
        assert_eq!(pc.len(), mac.len());
        assert_eq!(pc.into_iter().collect::<BTreeSet<_>>(), mac.into_iter().collect());
    }
}
