use crate::keymap::LayoutMode;
use crate::topology::ScreenTopology;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A random, per-install 6-digit PIN. Never a fixed constant: a constant
/// default in a public repository would be guessable by anyone.
pub fn generate_random_pin() -> String {
    let n: u32 = rand::thread_rng().gen_range(0..1_000_000);
    format!("{n:06}")
}

/// Bitmask: 1=Alt, 2=Ctrl, 4=Shift, 8=Win
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    pub mods: u8,
    pub vk: u16,
}

impl Shortcut {
    pub const fn new(mods: u8, vk: u16) -> Self {
        Self { mods, vk }
    }

    /// Match against raw physical USB HID modifier mask (0x01=LCtrl..0x80=RGui) and Windows VK.
    pub fn matches_hid(self, vk: u16, physical_hid_mods: u8) -> bool {
        if vk != self.vk {
            return false;
        }
        let mut m = 0u8;
        if (physical_hid_mods & 0x44) != 0 {
            m |= 1; // Alt
        }
        if (physical_hid_mods & 0x11) != 0 {
            m |= 2; // Ctrl
        }
        if (physical_hid_mods & 0x22) != 0 {
            m |= 4; // Shift
        }
        if (physical_hid_mods & 0x88) != 0 {
            m |= 8; // Win
        }
        m == self.mods
    }

    pub fn format_label(self) -> String {
        let mut parts = Vec::new();
        if (self.mods & 2) != 0 {
            parts.push("Ctrl");
        }
        if (self.mods & 1) != 0 {
            parts.push("Alt");
        }
        if (self.mods & 4) != 0 {
            parts.push("Shift");
        }
        if (self.mods & 8) != 0 {
            parts.push("Win");
        }
        let key = vk_name(self.vk);
        if parts.is_empty() {
            key
        } else {
            format!("{} + {}", parts.join(" + "), key)
        }
    }
}

pub fn vk_name(vk: u16) -> String {
    match vk {
        0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x26 => "Up".into(),
        0x28 => "Down".into(),
        0x25 => "Left".into(),
        0x27 => "Right".into(),
        0x20 => "Space".into(),
        0x1B => "Esc".into(),
        _ => format!("Key(0x{vk:02X})"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    SwitchNext,
    ReturnHome,
    TypePaste,
    VolUp,
    VolDown,
    VolMute,
    PlayPause,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShortcutConfig {
    pub switch_next: Shortcut,
    pub return_home: Shortcut,
    pub type_paste: Shortcut,
    pub vol_up: Shortcut,
    pub vol_down: Shortcut,
    pub vol_mute: Shortcut,
    pub play_pause: Shortcut,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            switch_next: Shortcut::new(2 | 4, b'I' as u16),  // Ctrl + Shift + I
            return_home: Shortcut::new(2 | 4, b'Q' as u16),  // Ctrl + Shift + Q
            type_paste: Shortcut::new(2 | 4, b'V' as u16),   // Ctrl + Shift + V
            vol_up: Shortcut::new(2, 0x7B),                  // Ctrl + F12
            vol_down: Shortcut::new(2, 0x7A),                // Ctrl + F11
            vol_mute: Shortcut::new(2, 0x79),                // Ctrl + F10
            play_pause: Shortcut::new(2, 0x78),              // Ctrl + F9
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EdgePushLevel {
    Light,
    #[default]
    Normal,
    Firm,
}

impl EdgePushLevel {
    pub fn label(self) -> &'static str {
        match self {
            EdgePushLevel::Light => "Light push",
            EdgePushLevel::Normal => "Normal push",
            EdgePushLevel::Firm => "Firm push",
        }
    }

    /// `(local_win_distance, local_min_ms, remote_ble_after_wall_distance, remote_min_ms)`
    pub fn thresholds(self) -> (f64, u64, f64, u64) {
        match self {
            EdgePushLevel::Light => (90.0, 45, 190.0, 90),
            EdgePushLevel::Normal => (165.0, 75, 320.0, 130),
            EdgePushLevel::Firm => (320.0, 115, 520.0, 180),
        }
    }
}

pub const CURRENT_CONFIG_VERSION: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DeviceRole {
    #[default]
    Unselected,
    Server,
    Client,
}

impl DeviceRole {
    pub fn label(self) -> &'static str {
        match self {
            DeviceRole::Unselected => "Choose Mode",
            DeviceRole::Server => "Server (Host)",
            DeviceRole::Client => "Client",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_zero() -> u32 {
    0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_zero")]
    pub config_version: u32,
    #[serde(default)]
    pub role: DeviceRole,
    #[serde(default)]
    pub paired_host_id: Option<String>,
    #[serde(default)]
    pub paired_host_name: Option<String>,
    #[serde(default)]
    pub client_server_ip: String,
    #[serde(default)]
    pub preferred_local_ip: String,
    pub app_name: String,
    pub layout_mode: LayoutMode,
    pub edge_switching: bool,
    #[serde(default = "default_true")]
    pub ipad_edge_exit: bool,
    #[serde(default)]
    pub edge_push_level: EdgePushLevel,
    #[serde(default = "default_true")]
    pub smart_auto_paste: bool,
    #[serde(default = "default_true")]
    pub auto_clipboard_sync: bool,
    #[serde(default)]
    pub auto_start: bool,
    pub edge_dwell_ms: u64,
    pub pointer_speed: f32,
    pub scroll_speed: f32,
    pub web_port: u16,
    pub lan_port: u16,
    pub pin: String,
    pub share_folder: PathBuf,
    pub topology: ScreenTopology,
    pub shortcuts: ShortcutConfig,
}

impl Default for AppSettings {
    fn default() -> Self {
        let downloads = default_share_folder();
        Self {
            config_version: CURRENT_CONFIG_VERSION,
            role: DeviceRole::Unselected,
            paired_host_id: None,
            paired_host_name: None,
            client_server_ip: String::new(),
            preferred_local_ip: String::new(),
            app_name: "EEAAO".into(),
            layout_mode: LayoutMode::Auto,
            edge_switching: true,
            ipad_edge_exit: true,
            edge_push_level: EdgePushLevel::Normal,
            smart_auto_paste: true,
            auto_clipboard_sync: true,
            auto_start: false,
            edge_dwell_ms: 180,
            pointer_speed: 1.0,
            scroll_speed: 1.0,
            web_port: 8765,
            lan_port: 24810,
            pin: generate_random_pin(),
            share_folder: downloads,
            topology: ScreenTopology::default(),
            shortcuts: ShortcutConfig::default(),
        }
    }
}

pub fn default_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("EEAAO");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config").join("EEAAO");
    }
    PathBuf::from(".").join("eeaao_data")
}

pub fn default_share_folder() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        return PathBuf::from(profile).join("Downloads").join("EEAAO");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join("Downloads").join("EEAAO");
    }
    PathBuf::from(".").join("EEAAO-Shared")
}

impl AppSettings {
    pub fn settings_path() -> PathBuf {
        default_data_dir().join("settings.json")
    }

    pub fn is_paired_to_other_host(&self) -> bool {
        self.role == DeviceRole::Client && self.paired_host_id.is_some()
    }

    pub fn load_or_default() -> Self {
        let path = Self::settings_path();
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(mut parsed) = serde_json::from_str::<Self>(&text) {
                if parsed.config_version < CURRENT_CONFIG_VERSION {
                    let prev = parsed.config_version;
                    parsed.config_version = CURRENT_CONFIG_VERSION;
                    if prev < 2 {
                        parsed.role = DeviceRole::Unselected;
                        parsed.paired_host_id = None;
                        parsed.paired_host_name = None;
                    }
                    if prev < 3 {
                        if parsed.lan_port == 24800 {
                            parsed.lan_port = 24810;
                        }
                        for dev in &mut parsed.topology.devices {
                            if let crate::topology::DeviceTransport::LanPeer { port, .. } =
                                &mut dev.transport
                            {
                                if *port == 24800 {
                                    *port = 24810;
                                }
                            }
                        }
                    }
                    let _ = parsed.save();
                }
                return parsed;
            }
        }
        let s = Self::default();
        let _ = s.save();
        s
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::settings_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_matches_and_formats_cleanly() {
        let s = Shortcut::new(2 | 4, b'I' as u16);
        assert_eq!(s.format_label(), "Ctrl + Shift + I");
        assert!(s.matches_hid(b'I' as u16, 0x01 | 0x02));
        assert!(!s.matches_hid(b'I' as u16, 0x01));
    }

    #[test]
    fn pairing_lock_and_role_flag_behave_correctly() {
        let mut s = AppSettings::default();
        assert_eq!(s.role, DeviceRole::Unselected);
        assert!(!s.is_paired_to_other_host());

        s.role = DeviceRole::Client;
        assert!(!s.is_paired_to_other_host());

        s.paired_host_id = Some("windows".into());
        assert!(s.is_paired_to_other_host());

        // Host unpairs client -> lock clears
        s.paired_host_id = None;
        assert!(!s.is_paired_to_other_host());
    }
}
