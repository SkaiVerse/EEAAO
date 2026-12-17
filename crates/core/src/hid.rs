//! Standard Bluetooth LE HID descriptors and report builders for EEAAO.

pub const HID_SERVICE_UUID: u16 = 0x1812;
pub const HID_INFORMATION_UUID: u16 = 0x2A4A;
pub const REPORT_MAP_UUID: u16 = 0x2A4B;
pub const HID_CONTROL_POINT_UUID: u16 = 0x2A4C;
pub const REPORT_UUID: u16 = 0x2A4D;
pub const PROTOCOL_MODE_UUID: u16 = 0x2A4E;
pub const REPORT_REFERENCE_UUID: u16 = 0x2908;

pub const BATTERY_SERVICE_UUID: u16 = 0x180F;
pub const BATTERY_LEVEL_UUID: u16 = 0x2A19;

pub const DEVICE_INFO_SERVICE_UUID: u16 = 0x180A;
pub const MANUFACTURER_NAME_UUID: u16 = 0x2A29;
pub const MODEL_NUMBER_UUID: u16 = 0x2A24;
pub const PNP_ID_UUID: u16 = 0x2A50;

/// HID Information: bcdHID = 1.11 (0x0111), CountryCode = 0, Flags = 0x02 (Normally Connectable).
pub const HID_INFORMATION_VALUE: [u8; 4] = [0x11, 0x01, 0x00, 0x02];

/// Complete HID Report Map with:
/// - Report ID 1: Standard 8-byte Keyboard (0x07, usages 0x00..0xDF) + 5 LED bits
/// - Report ID 2: 7-byte Mouse (3 buttons, 16-bit X/Y, 8-bit V-Wheel, 8-bit Consumer AC Pan)
/// - Report ID 3: 1-byte Consumer Control (0x0C: Vol+, Vol-, Mute, Play/Pause, Next, Prev, AC Home, AC Search)
#[rustfmt::skip]
pub const REPORT_MAP_VALUE: &[u8] = &[
    // --- Report ID 1: Keyboard ---
    0x05, 0x01,       // Usage Page (Generic Desktop)
    0x09, 0x06,       // Usage (Keyboard)
    0xA1, 0x01,       // Collection (Application)
    0x85, 0x01,       //   Report ID (1)
    0x05, 0x07,       //   Usage Page (Keyboard/Keypad)
    0x19, 0xE0,       //   Usage Minimum (Left Control)
    0x29, 0xE7,       //   Usage Maximum (Right GUI)
    0x15, 0x00,       //   Logical Minimum (0)
    0x25, 0x01,       //   Logical Maximum (1)
    0x75, 0x01,       //   Report Size (1)
    0x95, 0x08,       //   Report Count (8)
    0x81, 0x02,       //   Input (Data, Variable, Absolute) - Modifiers
    0x95, 0x01,       //   Report Count (1)
    0x75, 0x08,       //   Report Size (8)
    0x81, 0x01,       //   Input (Constant) - Reserved
    0x95, 0x05,       //   Report Count (5)
    0x75, 0x01,       //   Report Size (1)
    0x05, 0x08,       //   Usage Page (LEDs)
    0x19, 0x01,       //   Usage Minimum (Num Lock)
    0x29, 0x05,       //   Usage Maximum (Kana)
    0x91, 0x02,       //   Output (Data, Variable, Absolute) - LEDs
    0x95, 0x01,       //   Report Count (1)
    0x75, 0x03,       //   Report Size (3)
    0x91, 0x01,       //   Output (Constant) - Padding
    0x95, 0x06,       //   Report Count (6)
    0x75, 0x08,       //   Report Size (8)
    0x15, 0x00,       //   Logical Minimum (0)
    0x26, 0xDF, 0x00, //   Logical Maximum (223)
    0x05, 0x07,       //   Usage Page (Keyboard/Keypad)
    0x19, 0x00,       //   Usage Minimum (0)
    0x2A, 0xDF, 0x00, //   Usage Maximum (223)
    0x81, 0x00,       //   Input (Data, Array) - Keys
    0xC0,             // End Collection

    // --- Report ID 2: Mouse + Horizontal Scroll ---
    0x05, 0x01,       // Usage Page (Generic Desktop)
    0x09, 0x02,       // Usage (Mouse)
    0xA1, 0x01,       // Collection (Application)
    0x85, 0x02,       //   Report ID (2)
    0x09, 0x01,       //   Usage (Pointer)
    0xA1, 0x00,       //   Collection (Physical)
    0x05, 0x09,       //     Usage Page (Button)
    0x19, 0x01,       //     Usage Minimum (Button 1)
    0x29, 0x03,       //     Usage Maximum (Button 3)
    0x15, 0x00,       //     Logical Minimum (0)
    0x25, 0x01,       //     Logical Maximum (1)
    0x95, 0x03,       //     Report Count (3)
    0x75, 0x01,       //     Report Size (1)
    0x81, 0x02,       //     Input (Data, Variable, Absolute)
    0x95, 0x01,       //     Report Count (1)
    0x75, 0x05,       //     Report Size (5)
    0x81, 0x01,       //     Input (Constant)
    0x05, 0x01,       //     Usage Page (Generic Desktop)
    0x09, 0x30,       //     Usage (X)
    0x09, 0x31,       //     Usage (Y)
    0x16, 0x01, 0x80, //     Logical Minimum (-32767)
    0x26, 0xFF, 0x7F, //     Logical Maximum (32767)
    0x75, 0x10,       //     Report Size (16)
    0x95, 0x02,       //     Report Count (2)
    0x81, 0x06,       //     Input (Data, Variable, Relative)
    0x09, 0x38,       //     Usage (Wheel)
    0x15, 0x81,       //     Logical Minimum (-127)
    0x25, 0x7F,       //     Logical Maximum (127)
    0x75, 0x08,       //     Report Size (8)
    0x95, 0x01,       //     Report Count (1)
    0x81, 0x06,       //     Input (Data, Variable, Relative)
    0x05, 0x0C,       //     Usage Page (Consumer)
    0x0A, 0x38, 0x02, //     Usage (AC Pan)
    0x81, 0x06,       //     Input (Data, Variable, Relative)
    0xC0,             //   End Collection (Physical)
    0xC0,             // End Collection (Mouse)

    // --- Report ID 3: Consumer Control (Media & Volume) ---
    0x05, 0x0C,       // Usage Page (Consumer)
    0x09, 0x01,       // Usage (Consumer Control)
    0xA1, 0x01,       // Collection (Application)
    0x85, 0x03,       //   Report ID (3)
    0x15, 0x00,       //   Logical Minimum (0)
    0x25, 0x01,       //   Logical Maximum (1)
    0x75, 0x01,       //   Report Size (1)
    0x95, 0x08,       //   Report Count (8)
    0x09, 0xE9,       //   Usage (Volume Increment)     - bit 0
    0x09, 0xEA,       //   Usage (Volume Decrement)     - bit 1
    0x09, 0xE2,       //   Usage (Mute)                 - bit 2
    0x09, 0xCD,       //   Usage (Play/Pause)           - bit 3
    0x09, 0xB5,       //   Usage (Scan Next Track)      - bit 4
    0x09, 0xB6,       //   Usage (Scan Previous Track)  - bit 5
    0x0A, 0x23, 0x02, //   Usage (AC Home)              - bit 6
    0x0A, 0x21, 0x02, //   Usage (AC Search)            - bit 7
    0x81, 0x02,       //   Input (Data, Variable, Absolute)
    0xC0,             // End Collection
];

#[allow(non_snake_case)]
pub mod ConsumerBits {
    pub const VOL_UP: u8 = 1 << 0;
    pub const VOL_DOWN: u8 = 1 << 1;
    pub const MUTE: u8 = 1 << 2;
    pub const PLAY_PAUSE: u8 = 1 << 3;
    pub const NEXT: u8 = 1 << 4;
    pub const PREV: u8 = 1 << 5;
    pub const AC_HOME: u8 = 1 << 6;
    pub const AC_SEARCH: u8 = 1 << 7;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HidFrame {
    Keyboard([u8; 8]),
    Mouse([u8; 7]),
    Consumer([u8; 1]),
    /// Press `mask`, pause briefly (~22ms), then release `[0]` so iPad never coalesces rotary ticks.
    ConsumerTap(u8),
    /// Type plain text over BLE keyboard with awaited GATT notifications so characters aren't dropped.
    TypeText(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyboardReport;
impl KeyboardReport {
    pub fn build(mods: u8, keys: &[u8]) -> [u8; 8] {
        let mut out = [0u8; 8];
        out[0] = mods;
        let mut idx = 2usize;
        for &k in keys {
            if k == 0 {
                continue;
            }
            if out[2..idx].contains(&k) {
                continue;
            }
            out[idx] = k;
            idx += 1;
            if idx >= 8 {
                break;
            }
        }
        out
    }

    pub fn release_all() -> [u8; 8] {
        [0u8; 8]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MouseReport;
impl MouseReport {
    pub fn build(buttons: u8, dx: i32, dy: i32, wheel: i32, pan: i32) -> [u8; 7] {
        let mut out = [0u8; 7];
        out[0] = buttons & 0x07;
        let cx = dx.clamp(-32767, 32767) as i16;
        let cy = dy.clamp(-32767, 32767) as i16;
        out[1..3].copy_from_slice(&cx.to_le_bytes());
        out[3..5].copy_from_slice(&cy.to_le_bytes());
        out[5] = wheel.clamp(-127, 127) as i8 as u8;
        out[6] = pan.clamp(-127, 127) as i8 as u8;
        out
    }

    pub fn release_all() -> [u8; 7] {
        [0u8; 7]
    }

    /// Combines two consecutive 7-byte mouse reports when button state is identical and
    /// relative deltas fit without overflow, preventing BLE queue latency buildup.
    pub fn coalesce(first: [u8; 7], next: [u8; 7]) -> Option<[u8; 7]> {
        if first[0] != next[0] {
            return None;
        }
        let dx = i16::from_le_bytes([first[1], first[2]]) as i32
            + i16::from_le_bytes([next[1], next[2]]) as i32;
        let dy = i16::from_le_bytes([first[3], first[4]]) as i32
            + i16::from_le_bytes([next[3], next[4]]) as i32;
        let wheel = first[5] as i8 as i32 + next[5] as i8 as i32;
        let pan = first[6] as i8 as i32 + next[6] as i8 as i32;
        if !(-32767..=32767).contains(&dx)
            || !(-32767..=32767).contains(&dy)
            || !(-127..=127).contains(&wheel)
            || !(-127..=127).contains(&pan)
        {
            return None;
        }
        Some(Self::build(first[0], dx, dy, wheel, pan))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConsumerReport;
impl ConsumerReport {
    pub fn build(mask: u8) -> [u8; 1] {
        [mask]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_map_fits_gatt_limit_and_contains_all_three_reports() {
        assert!(REPORT_MAP_VALUE.len() <= 512);
        // Check Report ID markers: 0x85 0x01, 0x85 0x02, 0x85 0x03
        assert!(REPORT_MAP_VALUE.windows(2).any(|w| w == [0x85, 0x01]));
        assert!(REPORT_MAP_VALUE.windows(2).any(|w| w == [0x85, 0x02]));
        assert!(REPORT_MAP_VALUE.windows(2).any(|w| w == [0x85, 0x03]));
    }

    #[test]
    fn keyboard_and_mouse_reports_encode_cleanly() {
        let kb = KeyboardReport::build(0x08, &[0x06, 0x06, 0x04]);
        assert_eq!(kb, [0x08, 0, 0x06, 0x04, 0, 0, 0, 0]);

        let m = MouseReport::build(0x01, 300, -400, 1, -2);
        assert_eq!(m[0], 0x01);
        assert_eq!(i16::from_le_bytes([m[1], m[2]]), 300);
        assert_eq!(i16::from_le_bytes([m[3], m[4]]), -400);
        assert_eq!(m[5] as i8, 1);
        assert_eq!(m[6] as i8, -2);

        assert_eq!(ConsumerReport::build(ConsumerBits::VOL_UP), [0x01]);
        assert_eq!(ConsumerReport::build(ConsumerBits::VOL_DOWN), [0x02]);
        assert_eq!(ConsumerReport::build(ConsumerBits::MUTE), [0x04]);

        let a = MouseReport::build(0x00, 12, -5, 1, 0);
        let b = MouseReport::build(0x00, -4, 9, 2, -1);
        assert_eq!(MouseReport::coalesce(a, b), Some(MouseReport::build(0x00, 8, 4, 3, -1)));
        let click = MouseReport::build(0x01, 2, 0, 0, 0);
        assert_eq!(MouseReport::coalesce(a, click), None);
    }
}
