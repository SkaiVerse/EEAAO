use crate::hid::ConsumerBits;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceOs {
    Windows,
    Linux,
    MacOs,
    IPadOs,
}

impl DeviceOs {
    pub fn current() -> Self {
        #[cfg(target_os = "windows")]
        {
            DeviceOs::Windows
        }
        #[cfg(target_os = "linux")]
        {
            DeviceOs::Linux
        }
        #[cfg(target_os = "macos")]
        {
            DeviceOs::MacOs
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            DeviceOs::Linux
        }
    }

    pub fn is_apple(self) -> bool {
        matches!(self, DeviceOs::MacOs | DeviceOs::IPadOs)
    }

    pub fn is_pc(self) -> bool {
        matches!(self, DeviceOs::Windows | DeviceOs::Linux)
    }

    pub fn label(self) -> &'static str {
        match self {
            DeviceOs::Windows => "Windows",
            DeviceOs::Linux => "Linux",
            DeviceOs::MacOs => "macOS",
            DeviceOs::IPadOs => "iPad / iOS",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LayoutMode {
    #[default]
    Auto,
    ForceMac,
    ForcePc,
}

impl LayoutMode {
    pub fn label(self) -> &'static str {
        match self {
            LayoutMode::Auto => "Auto (PC ↔ Mac/iPad)",
            LayoutMode::ForceMac => "Always Mac / iPad",
            LayoutMode::ForcePc => "Always Windows / Linux",
        }
    }

    pub fn should_swap_alt_win(self, source: DeviceOs, target: DeviceOs) -> bool {
        match self {
            LayoutMode::ForceMac => true,
            LayoutMode::ForcePc => false,
            LayoutMode::Auto => (source.is_pc() && target.is_apple()) || (source.is_apple() && target.is_pc()),
        }
    }
}

/// Returns standard USB HID modifier bit for a Windows virtual-key code:
/// LCtrl=0x01, LShift=0x02, LAlt=0x04, LGui=0x08, RCtrl=0x10, RShift=0x20, RAlt=0x40, RGui=0x80.
pub fn modifier_mask_from_vk(vk: u16, scan: u32, extended: bool) -> u8 {
    match vk {
        0xA2 => 0x01, // VK_LCONTROL
        0xA3 => 0x10, // VK_RCONTROL
        0xA0 => 0x02, // VK_LSHIFT
        0xA1 => 0x20, // VK_RSHIFT
        0xA4 => 0x04, // VK_LMENU (Left Alt)
        0xA5 => 0x40, // VK_RMENU (Right Alt)
        0x5B => 0x08, // VK_LWIN
        0x5C => 0x80, // VK_RWIN
        0x11 => if extended { 0x10 } else { 0x01 }, // VK_CONTROL
        0x10 => if scan == 0x36 { 0x20 } else { 0x02 }, // VK_SHIFT
        0x12 => if extended { 0x40 } else { 0x04 }, // VK_MENU
        _ => 0,
    }
}

/// Swaps Alt (0x04/0x40) <-> GUI/Command (0x08/0x80) when targeting an Apple device from PC (or vice versa).
pub fn remap_modifiers(hid_mods: u8, source: DeviceOs, target: DeviceOs, mode: LayoutMode) -> u8 {
    if !mode.should_swap_alt_win(source, target) {
        return hid_mods;
    }
    let keep = hid_mods & 0x33; // Ctrl & Shift bits unchanged
    let alt_to_gui = (hid_mods & 0x44) << 1;
    let gui_to_alt = (hid_mods & 0x88) >> 1;
    keep | alt_to_gui | gui_to_alt
}

/// Maps Windows hardware media/volume virtual keys to EEAAO Consumer Control bitmask.
pub fn vk_to_consumer_bit(vk: u16) -> Option<u8> {
    match vk {
        0xAF => Some(ConsumerBits::VOL_UP),     // VK_VOLUME_UP (175)
        0xAE => Some(ConsumerBits::VOL_DOWN),   // VK_VOLUME_DOWN (174)
        0xAD => Some(ConsumerBits::MUTE),       // VK_VOLUME_MUTE (173)
        0xB3 => Some(ConsumerBits::PLAY_PAUSE), // VK_MEDIA_PLAY_PAUSE (179)
        0xB0 => Some(ConsumerBits::NEXT),       // VK_MEDIA_NEXT_TRACK (176)
        0xB1 => Some(ConsumerBits::PREV),       // VK_MEDIA_PREV_TRACK (177)
        _ => None,
    }
}

/// Translates a Windows Virtual Key + extended flag into standard USB HID Keyboard Usage (Page 0x07).
pub fn vk_to_hid_usage(vk: u16, _scan: u32, extended: bool) -> Option<u8> {
    if extended && vk == 0x0D {
        return Some(0x58); // Keypad Enter
    }
    let u = match vk {
        0x41..=0x5A => (vk - 0x41 + 0x04) as u8, // A..Z
        0x31..=0x39 => (vk - 0x31 + 0x1E) as u8, // 1..9
        0x30 => 0x27,                            // 0
        0x0D => 0x28,                            // Enter
        0x1B => 0x29,                            // Escape
        0x08 => 0x2A,                            // Backspace
        0x09 => 0x2B,                            // Tab
        0x20 => 0x2C,                            // Space
        0xBD => 0x2D,                            // - _
        0xBB => 0x2E,                            // = +
        0xDB => 0x2F,                            // [ {
        0xDD => 0x30,                            // ] }
        0xDC => 0x31,                            // \ |
        0xBA => 0x33,                            // ; :
        0xDE => 0x34,                            // ' "
        0xC0 => 0x35,                            // ` ~
        0xBC => 0x36,                            // , <
        0xBE => 0x37,                            // . >
        0xBF => 0x38,                            // / ?
        0x14 => 0x39,                            // Caps Lock
        0x70..=0x7B => (vk - 0x70 + 0x3A) as u8, // F1..F12
        0x7C..=0x87 => (vk - 0x7C + 0x68) as u8, // F13..F24
        0x2C => 0x46,                            // PrintScreen
        0x91 => 0x47,                            // ScrollLock
        0x13 => 0x48,                            // Pause
        0x2D => 0x49,                            // Insert
        0x24 => 0x4A,                            // Home
        0x21 => 0x4B,                            // PageUp
        0x2E => 0x4C,                            // Delete Forward
        0x23 => 0x4D,                            // End
        0x22 => 0x4E,                            // PageDown
        0x27 => 0x4F,                            // Right Arrow
        0x25 => 0x50,                            // Left Arrow
        0x28 => 0x51,                            // Down Arrow
        0x26 => 0x52,                            // Up Arrow
        0x90 => 0x53,                            // Num Lock
        0x6F => 0x54,                            // KP /
        0x6A => 0x55,                            // KP *
        0x6D => 0x56,                            // KP -
        0x6B => 0x57,                            // KP +
        0x61..=0x69 => (vk - 0x61 + 0x59) as u8, // KP 1..9
        0x60 => 0x62,                            // KP 0
        0x6E => 0x63,                            // KP .
        0xE2 => 0x64,                            // Non-US \ |
        0x5D => 0x65,                            // Context Menu / Application
        _ => return None,
    };
    Some(u)
}

/// Converts a printable US-ASCII character into `(hid_mods, hid_usage)` for Bluetooth Type-Paste.
pub fn char_to_hid(ch: char) -> Option<(u8, u8)> {
    const SHIFT: u8 = 0x02;
    let res = match ch {
        'a'..='z' => (0, 0x04 + (ch as u8 - b'a')),
        'A'..='Z' => (SHIFT, 0x04 + (ch as u8 - b'A')),
        '1'..='9' => (0, 0x1E + (ch as u8 - b'1')),
        '0' => (0, 0x27),
        '!' => (SHIFT, 0x1E),
        '@' => (SHIFT, 0x1F),
        '#' => (SHIFT, 0x20),
        '$' => (SHIFT, 0x21),
        '%' => (SHIFT, 0x22),
        '^' => (SHIFT, 0x23),
        '&' => (SHIFT, 0x24),
        '*' => (SHIFT, 0x25),
        '(' => (SHIFT, 0x26),
        ')' => (SHIFT, 0x27),
        '\n' => (0, 0x28),
        '\r' => return None, // Windows CRLF (\r\n) should only send one Enter
        '\t' => (0, 0x2B),
        ' ' => (0, 0x2C),
        '-' => (0, 0x2D),
        '_' => (SHIFT, 0x2D),
        '=' => (0, 0x2E),
        '+' => (SHIFT, 0x2E),
        '[' => (0, 0x2F),
        '{' => (SHIFT, 0x2F),
        ']' => (0, 0x30),
        '}' => (SHIFT, 0x30),
        '\\' => (0, 0x31),
        '|' => (SHIFT, 0x31),
        ';' => (0, 0x33),
        ':' => (SHIFT, 0x33),
        '\'' => (0, 0x34),
        '"' => (SHIFT, 0x34),
        '`' => (0, 0x35),
        '~' => (SHIFT, 0x35),
        ',' => (0, 0x36),
        '<' => (SHIFT, 0x36),
        '.' => (0, 0x37),
        '>' => (SHIFT, 0x37),
        '/' => (0, 0x38),
        '?' => (SHIFT, 0x38),
        _ => return None,
    };
    Some(res)
}

/// Converts a USB HID keyboard usage (Page 0x07) back to Windows `(vk, extended)` for SendInput.
pub fn hid_usage_to_vk(usage: u8) -> Option<(u16, bool)> {
    let out = match usage {
        0x04..=0x1D => ((usage - 0x04) as u16 + 0x41, false), // A..Z
        0x1E..=0x26 => ((usage - 0x1E) as u16 + 0x31, false), // 1..9
        0x27 => (0x30, false),                                // 0
        0x28 => (0x0D, false),                                // Enter
        0x29 => (0x1B, false),                                // Escape
        0x2A => (0x08, false),                                // Backspace
        0x2B => (0x09, false),                                // Tab
        0x2C => (0x20, false),                                // Space
        0x2D => (0xBD, false),
        0x2E => (0xBB, false),
        0x2F => (0xDB, false),
        0x30 => (0xDD, false),
        0x31 => (0xDC, false),
        0x33 => (0xBA, false),
        0x34 => (0xDE, false),
        0x35 => (0xC0, false),
        0x36 => (0xBC, false),
        0x37 => (0xBE, false),
        0x38 => (0xBF, false),
        0x39 => (0x14, false),                                // Caps Lock
        0x3A..=0x45 => ((usage - 0x3A) as u16 + 0x70, false), // F1..F12
        0x46 => (0x2C, true),                                 // PrintScreen
        0x47 => (0x91, false),                                // ScrollLock
        0x48 => (0x13, false),                                // Pause
        0x49 => (0x2D, true),                                 // Insert
        0x4A => (0x24, true),                                 // Home
        0x4B => (0x21, true),                                 // PageUp
        0x4C => (0x2E, true),                                 // Delete
        0x4D => (0x23, true),                                 // End
        0x4E => (0x22, true),                                 // PageDown
        0x4F => (0x27, true),                                 // Right
        0x50 => (0x25, true),                                 // Left
        0x51 => (0x28, true),                                 // Down
        0x52 => (0x26, true),                                 // Up
        0x53 => (0x90, true),                                 // NumLock
        0x54 => (0x6F, true),                                 // KP /
        0x55 => (0x6A, false),                                // KP *
        0x56 => (0x6D, false),                                // KP -
        0x57 => (0x6B, false),                                // KP +
        0x58 => (0x0D, true),                                 // KP Enter
        0x59..=0x61 => ((usage - 0x59) as u16 + 0x61, false), // KP 1..9
        0x62 => (0x60, false),                                // KP 0
        0x63 => (0x6E, false),                                // KP .
        0x64 => (0xE2, false),
        0x65 => (0x5D, true),                                 // Menu
        0x68..=0x73 => ((usage - 0x68) as u16 + 0x7C, false), // F13..F24
        _ => return None,
    };
    Some(out)
}

/// Converts a USB HID keyboard usage (Page 0x07) to standard X11 KeySym (unshifted base keysym).
pub fn hid_usage_to_x11_keysym(usage: u8) -> Option<u32> {
    let ks = match usage {
        0x04..=0x1D => 0x0061 + (usage - 0x04) as u32, // 'a'..'z'
        0x1E..=0x26 => 0x0031 + (usage - 0x1E) as u32, // '1'..'9'
        0x27 => 0x0030,                                // '0'
        0x28 => 0xFF0D,                                // Return
        0x29 => 0xFF1B,                                // Escape
        0x2A => 0xFF08,                                // BackSpace
        0x2B => 0xFF09,                                // Tab
        0x2C => 0x0020,                                // space
        0x2D => 0x002D,                                // minus
        0x2E => 0x003D,                                // equal
        0x2F => 0x005B,                                // bracketleft
        0x30 => 0x005D,                                // bracketright
        0x31 => 0x005C,                                // backslash
        0x33 => 0x003B,                                // semicolon
        0x34 => 0x0027,                                // apostrophe
        0x35 => 0x0060,                                // grave
        0x36 => 0x002C,                                // comma
        0x37 => 0x002E,                                // period
        0x38 => 0x002F,                                // slash
        0x39 => 0xFFE5,                                // Caps_Lock
        0x3A..=0x45 => 0xFFBE + (usage - 0x3A) as u32, // F1..F12
        0x46 => 0xFF61,                                // Print
        0x47 => 0xFF14,                                // Scroll_Lock
        0x48 => 0xFF13,                                // Pause
        0x49 => 0xFF63,                                // Insert
        0x4A => 0xFF50,                                // Home
        0x4B => 0xFF55,                                // Page_Up
        0x4C => 0xFFFF,                                // Delete
        0x4D => 0xFF57,                                // End
        0x4E => 0xFF56,                                // Page_Down
        0x4F => 0xFF53,                                // Right
        0x50 => 0xFF51,                                // Left
        0x51 => 0xFF54,                                // Down
        0x52 => 0xFF52,                                // Up
        0x53 => 0xFF7F,                                // Num_Lock
        0x54 => 0xFFAF,                                // KP_Divide
        0x55 => 0xFFAA,                                // KP_Multiply
        0x56 => 0xFFAD,                                // KP_Subtract
        0x57 => 0xFFAB,                                // KP_Add
        0x58 => 0xFF8D,                                // KP_Enter
        0x59..=0x61 => 0xFFB1 + (usage - 0x59) as u32, // KP_1..KP_9
        0x62 => 0xFFB0,                                // KP_0
        0x63 => 0xFFAE,                                // KP_Decimal
        0x65 => 0xFF67,                                // Menu
        0x68..=0x73 => 0xFFCA + (usage - 0x68) as u32, // F13..F24
        _ => return None,
    };
    Some(ks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_layout_swaps_alt_and_win_for_apple_targets_only() {
        let lalt = modifier_mask_from_vk(0xA4, 0, false);
        let lwin = modifier_mask_from_vk(0x5B, 0, false);
        let lctrl = modifier_mask_from_vk(0xA2, 0, false);
        assert_eq!(lalt, 0x04);
        assert_eq!(lwin, 0x08);
        assert_eq!(lctrl, 0x01);

        // Windows -> iPad in Auto mode: Alt -> Cmd (0x08), Win -> Option (0x04), Ctrl stays 0x01
        assert_eq!(
            remap_modifiers(lalt | lctrl, DeviceOs::Windows, DeviceOs::IPadOs, LayoutMode::Auto),
            0x08 | 0x01
        );
        assert_eq!(
            remap_modifiers(lwin, DeviceOs::Windows, DeviceOs::IPadOs, LayoutMode::Auto),
            0x04
        );
        // Windows -> Linux in Auto mode: unchanged
        assert_eq!(
            remap_modifiers(lalt | lctrl, DeviceOs::Windows, DeviceOs::Linux, LayoutMode::Auto),
            lalt | lctrl
        );
        // ForcePc overrides Auto even for iPad
        assert_eq!(
            remap_modifiers(lalt, DeviceOs::Windows, DeviceOs::IPadOs, LayoutMode::ForcePc),
            0x04
        );
        // Mac -> Windows reverses cleanly
        assert_eq!(
            remap_modifiers(0x08, DeviceOs::MacOs, DeviceOs::Windows, LayoutMode::Auto),
            0x04
        );
    }

    #[test]
    fn type_paste_and_volume_map_cleanly() {
        assert_eq!(char_to_hid('A'), Some((0x02, 0x04)));
        assert_eq!(char_to_hid(':'), Some((0x02, 0x33)));
        assert_eq!(vk_to_consumer_bit(0xAF), Some(ConsumerBits::VOL_UP));
        assert_eq!(vk_to_consumer_bit(0xAE), Some(ConsumerBits::VOL_DOWN));
        assert_eq!(hid_usage_to_vk(0x04), Some((0x41, false)));
        assert_eq!(hid_usage_to_x11_keysym(0x04), Some(0x0061));
        assert_eq!(hid_usage_to_x11_keysym(0x3A), Some(0xFFBE)); // F1
    }
}
