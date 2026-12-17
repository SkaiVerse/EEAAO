pub mod applog;
pub mod config;
pub mod hid;
pub mod keymap;
pub mod proto;
pub mod topology;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub use config::{AppSettings, DeviceRole, EdgePushLevel, Shortcut, ShortcutAction};
pub use hid::{
    ConsumerBits, ConsumerReport, HidFrame, KeyboardReport, MouseReport, BATTERY_LEVEL_UUID,
    BATTERY_SERVICE_UUID, DEVICE_INFO_SERVICE_UUID, HID_CONTROL_POINT_UUID, HID_INFORMATION_UUID,
    HID_INFORMATION_VALUE, HID_SERVICE_UUID, MANUFACTURER_NAME_UUID, MODEL_NUMBER_UUID,
    PNP_ID_UUID, PROTOCOL_MODE_UUID, REPORT_MAP_UUID, REPORT_MAP_VALUE, REPORT_REFERENCE_UUID,
    REPORT_UUID,
};
pub use keymap::{
    char_to_hid, hid_usage_to_vk, hid_usage_to_x11_keysym, modifier_mask_from_vk,
    remap_modifiers, vk_to_consumer_bit, vk_to_hid_usage, DeviceOs, LayoutMode,
};
pub use proto::{
    default_clip_drop_dir, sanitize_clip_filename, ClipboardContent, HandshakeInit, LanFileMeta,
    LanPacket, LanPeerStatus, LAN_PROTOCOL_VERSION,
};
pub use topology::{
    DeviceNode, DeviceTransport, EscapeCounter, ScreenEdge, ScreenTopology, SustainedEdgeGuard,
    VirtualScreenCursor,
};
