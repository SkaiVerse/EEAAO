use crate::config::DeviceRole;
use crate::keymap::DeviceOs;
use crate::topology::ScreenEdge;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const LAN_PROTOCOL_VERSION: u16 = 2;

/// Plaintext Diffie-Hellman pre-key message exchanged at TCP connect before encryption begins.
/// Neither the user's PIN nor any password ever travels across the network.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandshakeInit {
    pub protocol_ver: u16,
    pub device_id: String,
    pub name: String,
    pub os: DeviceOs,
    pub role: DeviceRole,
    pub screen_w: u32,
    pub screen_h: u32,
    pub nonce: [u8; 16],
    pub pubkey: [u8; 32],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanFileMeta {
    pub name: String,
    pub size: u64,
}

/// Encrypted ChaCha20-Poly1305 LAN KVM protocol packets.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum LanPacket {
    /// Proves both sides derived the exact same X25519 + PIN session key.
    AuthVerify {
        device_id: String,
        name: String,
        os: DeviceOs,
        role: DeviceRole,
        screen_w: u32,
        screen_h: u32,
        proof: [u8; 32],
    },
    Enter {
        from_edge: ScreenEdge,
        pos_norm: f32,
    },
    /// Informs the controlled target which screen edges currently lead somewhere in the Server grid.
    ActiveEdges(u8),
    Leave,
    MouseRel {
        dx: i32,
        dy: i32,
    },
    MouseButton {
        button: u8,
        down: bool,
    },
    MouseScroll {
        dx: i32,
        dy: i32,
    },
    Key {
        source_os: DeviceOs,
        hid_usage: u8,
        hid_mods: u8,
        down: bool,
    },
    Consumer {
        bit: u8,
        down: bool,
    },
    ClipboardText {
        seq: u64,
        text: String,
    },
    ClipboardPng {
        seq: u64,
        png_bytes: Vec<u8>,
    },
    ClipboardFilesStart {
        seq: u64,
        transfer_id: u64,
        files: Vec<LanFileMeta>,
    },
    FileChunk {
        transfer_id: u64,
        file_index: u32,
        offset: u64,
        data: Vec<u8>,
    },
    ClipboardFilesReady {
        seq: u64,
        transfer_id: u64,
    },
    /// Sent by an active target if its cursor crosses an edge while controlled over LAN.
    EdgeReturn {
        edge: ScreenEdge,
        /// Optional normalized position along the exited edge (0..1). Lets the
        /// controlling PC re-enter from the matching point instead of the middle
        /// of the screen. Older peers omit it (`None`).
        #[serde(default)]
        pos_norm: Option<f32>,
    },
    /// Relays input or enter/leave control to a secondary target (e.g., iPad connected to Windows via BLE)
    RelayToTarget {
        target_id: String,
        inner: Box<LanPacket>,
    },
    /// Sent by a Server (Host) when it unpairs every device so Clients can unlock role switching.
    HostUnpaired,
    Ping(u64),
    Pong(u64),
}

/// Clipboard item captured locally or received over LAN (for automatic PC <-> PC copy/paste).
#[derive(Debug, Clone)]
pub enum ClipboardContent {
    Text(String),
    Png(Vec<u8>),
    Files(Vec<PathBuf>),
}

/// Live connection status shown in the EEAAO GUI grid for each LAN peer.
#[derive(Debug, Clone)]
pub struct LanPeerStatus {
    pub host: String,
    pub port: u16,
    pub connected: bool,
    pub peer_name: String,
    pub peer_os: Option<DeviceOs>,
    pub peer_role: Option<DeviceRole>,
    pub screen_w: u32,
    pub screen_h: u32,
    pub last_status: String,
}

/// Directory where files copied (`Ctrl+C`) on another PC are staged before `Ctrl+V`.
pub fn default_clip_drop_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("EEAAO").join("clip_drop");
    }
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
        return PathBuf::from(xdg).join("EEAAO").join("clip_drop");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".cache").join("EEAAO").join("clip_drop");
    }
    PathBuf::from(".").join("eeaao_clip_drop")
}

/// Sanitizes a transferred filename so it can never escape `clip_drop/<id>/`.
pub fn sanitize_clip_filename(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("file.bin")
        .trim();
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        "shared_file".into()
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_clip_filename_strips_traversal() {
        assert_eq!(sanitize_clip_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_clip_filename("C:\\temp\\notes.txt"), "notes.txt");
        assert_eq!(sanitize_clip_filename(".."), "shared_file");
    }
}
