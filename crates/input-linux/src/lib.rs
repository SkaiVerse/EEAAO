pub mod clipfiles_x11;

#[cfg(target_os = "linux")]
use eeaao_core::ClipboardContent;
use eeaao_core::{AppSettings, DeviceOs, DeviceRole};
use eeaao_net::lan::{LanInboundEvent, LanServiceHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct LinuxStateSnapshot {
    pub active_device_id: String,
    pub active_device_name: String,
    pub active_os: DeviceOs,
    pub layout_swapping_active: bool,
    pub controlled_by_peer: Option<String>,
    pub paired_host_id: Option<String>,
    pub paired_host_name: Option<String>,
    pub pairing_seq: u64,
    pub last_event: String,
    pub running: bool,
}

impl Default for LinuxStateSnapshot {
    fn default() -> Self {
        Self {
            active_device_id: "linux".into(),
            active_device_name: "Linux Mint (Hub)".into(),
            active_os: DeviceOs::Linux,
            layout_swapping_active: false,
            controlled_by_peer: None,
            paired_host_id: None,
            paired_host_name: None,
            pairing_seq: 0,
            last_event: "Control is on Linux Mint".into(),
            running: false,
        }
    }
}

pub enum LinuxCommand {
    SwitchTo(String),
    ReturnLocal(String),
    ToggleNext,
    SendConsumerTap(u8),
    LanEvent(LanInboundEvent),
    Shutdown,
}

pub struct LinuxEngineHandle {
    settings: Arc<Mutex<AppSettings>>,
    snapshot: Arc<Mutex<LinuxStateSnapshot>>,
    cmd_tx: std::sync::mpsc::Sender<LinuxCommand>,
    stop: Arc<AtomicBool>,
}

impl LinuxEngineHandle {
    pub fn snapshot(&self) -> LinuxStateSnapshot {
        self.snapshot.lock().unwrap().clone()
    }

    pub fn switch_to(&self, id: &str) {
        let _ = self.cmd_tx.send(LinuxCommand::SwitchTo(id.to_string()));
    }

    pub fn return_local(&self, reason: &str) {
        let _ = self.cmd_tx.send(LinuxCommand::ReturnLocal(reason.to_string()));
    }

    pub fn toggle_next(&self) {
        let _ = self.cmd_tx.send(LinuxCommand::ToggleNext);
    }

    pub fn send_consumer_tap(&self, bit: u8) {
        let _ = self.cmd_tx.send(LinuxCommand::SendConsumerTap(bit));
    }

    pub fn handle_lan_event(&self, ev: LanInboundEvent) {
        let _ = self.cmd_tx.send(LinuxCommand::LanEvent(ev));
    }

    pub fn update_settings(&self, mut new_settings: AppSettings) {
        let mut guard = self.settings.lock().unwrap();
        if new_settings.role == DeviceRole::Client
            && new_settings.paired_host_id.is_none()
            && guard.paired_host_id.is_some()
        {
            new_settings.paired_host_id = guard.paired_host_id.clone();
            new_settings.paired_host_name = guard.paired_host_name.clone();
        }
        *guard = new_settings;
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.cmd_tx.send(LinuxCommand::Shutdown);
    }
}

/// Converts a standard X11 KeySym (unshifted base keysym) into a USB HID Keyboard usage (0x07).
pub fn x11_keysym_to_hid(ks: u32) -> Option<(u8, u8)> {
    // Returns `(mod_bit, hid_usage)` where mod_bit is non-zero for modifier keys.
    let mod_bit = match ks {
        0xFFE3 => 0x01, // Control_L
        0xFFE4 => 0x10, // Control_R
        0xFFE1 => 0x02, // Shift_L
        0xFFE2 => 0x20, // Shift_R
        0xFFE9 | 0xFFE7 => 0x04, // Alt_L / Meta_L
        0xFFEA | 0xFE03 => 0x40, // Alt_R / ISO_Level3_Shift
        0xFFEB => 0x08, // Super_L
        0xFFEC => 0x80, // Super_R
        _ => 0,
    };
    if mod_bit != 0 {
        return Some((mod_bit, 0));
    }
    let usage = match ks {
        0x0061..=0x007A => (ks - 0x0061 + 0x04) as u8, // 'a'..'z'
        0x0041..=0x005A => (ks - 0x0041 + 0x04) as u8, // 'A'..'Z'
        0x0031..=0x0039 => (ks - 0x0031 + 0x1E) as u8, // '1'..'9'
        0x0030 => 0x27,                                // '0'
        0xFF0D => 0x28,                                // Return
        0xFF1B => 0x29,                                // Escape
        0xFF08 => 0x2A,                                // BackSpace
        0xFF09 => 0x2B,                                // Tab
        0x0020 => 0x2C,                                // space
        0x002D => 0x2D,                                // minus
        0x003D => 0x2E,                                // equal
        0x005B => 0x2F,                                // bracketleft
        0x005D => 0x30,                                // bracketright
        0x005C => 0x31,                                // backslash
        0x003B => 0x33,                                // semicolon
        0x0027 => 0x34,                                // apostrophe
        0x0060 => 0x35,                                // grave
        0x002C => 0x36,                                // comma
        0x002E => 0x37,                                // period
        0x002F => 0x38,                                // slash
        0xFFE5 => 0x39,                                // Caps_Lock
        0xFFBE..=0xFFC9 => (ks - 0xFFBE + 0x3A) as u8, // F1..F12
        0xFFCA..=0xFFD5 => (ks - 0xFFCA + 0x68) as u8, // F13..F24
        0xFF61 => 0x46,                                // Print
        0xFF14 => 0x47,                                // Scroll_Lock
        0xFF13 => 0x48,                                // Pause
        0xFF63 => 0x49,                                // Insert
        0xFF50 => 0x4A,                                // Home
        0xFF55 => 0x4B,                                // Page_Up
        0xFFFF => 0x4C,                                // Delete
        0xFF57 => 0x4D,                                // End
        0xFF56 => 0x4E,                                // Page_Down
        0xFF53 => 0x4F,                                // Right
        0xFF51 => 0x50,                                // Left
        0xFF54 => 0x51,                                // Down
        0xFF52 => 0x52,                                // Up
        0xFF7F => 0x53,                                // Num_Lock
        0xFFAF => 0x54,                                // KP_Divide
        0xFFAA => 0x55,                                // KP_Multiply
        0xFFAD => 0x56,                                // KP_Subtract
        0xFFAB => 0x57,                                // KP_Add
        0xFF8D => 0x58,                                // KP_Enter
        0xFFB1..=0xFFB9 => (ks - 0xFFB1 + 0x59) as u8, // KP_1..KP_9
        0xFFB0 => 0x62,                                // KP_0
        0xFFAE => 0x63,                                // KP_Decimal
        0xFF67 => 0x65,                                // Menu
        _ => return None,
    };
    Some((0, usage))
}

/// Maps XF86 multimedia keysyms when Linux is acting as controller.
pub fn x11_keysym_to_consumer_bit(ks: u32) -> Option<u8> {
    use eeaao_core::ConsumerBits;
    match ks {
        0x1008FF13 => Some(ConsumerBits::VOL_UP),     // XF86AudioRaiseVolume
        0x1008FF11 => Some(ConsumerBits::VOL_DOWN),   // XF86AudioLowerVolume
        0x1008FF12 => Some(ConsumerBits::MUTE),       // XF86AudioMute
        0x1008FF14 => Some(ConsumerBits::PLAY_PAUSE), // XF86AudioPlay
        0x1008FF17 => Some(ConsumerBits::NEXT),       // XF86AudioNext
        0x1008FF16 => Some(ConsumerBits::PREV),       // XF86AudioPrev
        _ => None,
    }
}

/// Converts EEAAO protocol mouse button ID (`1=Left, 2=Right, 3=Middle`)
/// to X11 button numbering (`1=Left, 2=Middle, 3=Right`).
pub fn proto_btn_to_x11(btn: u8) -> u8 {
    match btn {
        2 => 3,
        3 => 2,
        other => other,
    }
}

/// Converts X11 mouse button numbering (`1=Left, 2=Middle, 3=Right`)
/// to EEAAO protocol mouse button ID (`1=Left, 2=Right, 3=Middle`).
pub fn x11_btn_to_proto(btn: u8) -> u8 {
    match btn {
        2 => 3,
        3 => 2,
        other => other,
    }
}

#[cfg(target_os = "linux")]
mod linux_x11 {
    use super::*;
    use crate::clipfiles_x11;
    use eeaao_core::{
        hid_usage_to_x11_keysym, remap_modifiers, ConsumerBits, DeviceTransport, EscapeCounter,
        LanPacket, ScreenEdge, SustainedEdgeGuard,
    };
    use eeaao_net::lan::LanInboundKind;
    use sha2::{Digest, Sha256};
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::Instant;
    use x11rb::connection::Connection;
    use x11rb::protocol::xfixes::{self, SelectionEventMask};
    use x11rb::protocol::xinput::{self, DeviceId, EventMask as XIEventMaskStruct, XIEventMask};
    use x11rb::protocol::xproto::{
        ChangeWindowAttributesAux, ConnectionExt, CreateWindowAux, EventMask, GrabMode,
        WindowClass, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    };
    use x11rb::protocol::xtest;
    use x11rb::protocol::Event;
    use x11rb::rust_connection::RustConnection;

    fn hash_bytes(bytes: &[u8]) -> u64 {
        let mut h = Sha256::new();
        h.update(bytes);
        let d = h.finalize();
        u64::from_le_bytes(d[..8].try_into().unwrap())
    }

    fn hash_clip(c: &ClipboardContent) -> u64 {
        match c {
            ClipboardContent::Text(t) => hash_bytes(t.as_bytes()),
            ClipboardContent::Png(b) => hash_bytes(b),
            ClipboardContent::Files(paths) => {
                let mut h = Sha256::new();
                for p in paths {
                    if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                        h.update(n.as_bytes());
                        h.update(b"\0");
                    }
                }
                let d = h.finalize();
                u64::from_le_bytes(d[..8].try_into().unwrap())
            }
        }
    }

    struct X11KeyMap {
        min_kc: u8,
        keysyms_per_kc: usize,
        keysyms: Vec<u32>,
        sym_to_kc: BTreeMap<u32, u8>,
        kc_to_base_sym: BTreeMap<u8, u32>,
    }

    impl X11KeyMap {
        fn load(conn: &RustConnection) -> Self {
            let min_kc = conn.setup().min_keycode;
            let max_kc = conn.setup().max_keycode;
            let count = max_kc.saturating_sub(min_kc).saturating_add(1);
            let mut sym_to_kc = BTreeMap::new();
            let mut kc_to_base_sym = BTreeMap::new();
            let mut keysyms_per_kc = 1usize;
            let mut keysyms = Vec::new();
            if let Ok(Ok(rep)) = conn.get_keyboard_mapping(min_kc, count).map(|c| c.reply()) {
                keysyms_per_kc = (rep.keysyms_per_keycode as usize).max(1);
                keysyms = rep.keysyms;
                for i in 0..count as usize {
                    let kc = min_kc + i as u8;
                    let base = i * keysyms_per_kc;
                    if base < keysyms.len() {
                        let s0 = keysyms[base];
                        if s0 != 0 {
                            kc_to_base_sym.insert(kc, s0);
                            sym_to_kc.entry(s0).or_insert(kc);
                        }
                        if keysyms_per_kc > 1 && base + 1 < keysyms.len() {
                            let s1 = keysyms[base + 1];
                            if s1 != 0 {
                                sym_to_kc.entry(s1).or_insert(kc);
                            }
                        }
                    }
                }
            }
            Self {
                min_kc,
                keysyms_per_kc,
                keysyms,
                sym_to_kc,
                kc_to_base_sym,
            }
        }

        fn keycode_for_sym(&self, ks: u32) -> Option<u8> {
            let _ = (&self.min_kc, &self.keysyms_per_kc, &self.keysyms);
            self.sym_to_kc.get(&ks).copied()
        }

        fn base_sym_for_keycode(&self, kc: u8) -> Option<u32> {
            self.kc_to_base_sym.get(&kc).copied()
        }
    }

    struct LinuxRuntime {
        conn: RustConnection,
        root: u32,
        helper_win: u32,
        a_clip: u32,
        a_gnome: u32,
        a_urilist: u32,
        a_prop: u32,
        screen_w: u16,
        screen_h: u16,
        keymap: X11KeyMap,

        settings: Arc<Mutex<AppSettings>>,
        lan: Arc<LanServiceHandle>,
        snapshot: Arc<Mutex<LinuxStateSnapshot>>,
        cmd_rx: std::sync::mpsc::Receiver<LinuxCommand>,
        stop: Arc<AtomicBool>,
        start: Instant,

        active_id: String,
        active_os: DeviceOs,
        active_transport: DeviceTransport,
        via_relay_id: Option<String>,
        esc_counter: EscapeCounter,
        physical_mods: u8,
        down_keycodes: BTreeSet<u8>,
        cursor_hidden: bool,
        local_edge: Option<ScreenEdge>,
        local_edge_guard: SustainedEdgeGuard,
        last_edge_switch_ms: u64,
        local_exit: Option<(ScreenEdge, f32)>,

        // Target mode state (when Windows / another PC controls Linux)
        controlled_by_peer: Option<String>,
        controlled_peer_name: Option<String>,
        injected_mods: u8,
        guest_x: f64,
        guest_y: f64,
        guest_last_edge: Option<ScreenEdge>,
        guest_edge_guard: SustainedEdgeGuard,
        allowed_guest_edges: u8,
        pairing_seq: u64,

        // Clipboard sync
        clip_seq: u64,
        last_clip_hash: u64,
        suppress_clip_hash: Option<(u64, u64)>,
        suppress_all_clip_until: u64,
        clip_dirty: bool,
    }

    impl LinuxRuntime {
        fn now_ms(&self) -> u64 {
            self.start.elapsed().as_millis() as u64
        }

        fn local_id(&self) -> String {
            self.settings.lock().unwrap().topology.local_id().to_string()
        }

        fn is_remote(&self) -> bool {
            !matches!(self.active_transport, DeviceTransport::LocalHost)
        }

        fn refresh_snapshot(&self, event: Option<&str>) {
            let s = self.settings.lock().unwrap();
            let name = s
                .topology
                .find(&self.active_id)
                .map(|d| d.name.clone())
                .unwrap_or_else(|| self.active_id.clone());
            let swap = self.is_remote()
                && s.layout_mode
                    .should_swap_alt_win(DeviceOs::Linux, self.active_os);
            let mut snap = self.snapshot.lock().unwrap();
            snap.active_device_id = self.active_id.clone();
            snap.active_device_name = name;
            snap.active_os = self.active_os;
            snap.layout_swapping_active = swap;
            snap.controlled_by_peer = self.controlled_peer_name.clone();
            snap.paired_host_id = s.paired_host_id.clone();
            snap.paired_host_name = s.paired_host_name.clone();
            snap.pairing_seq = self.pairing_seq;
            snap.running = true;
            if let Some(ev) = event {
                snap.last_event = ev.to_string();
            }
        }

        fn grab_input(&mut self) {
            let _ = xfixes::hide_cursor(&self.conn, self.root);
            self.cursor_hidden = true;
            let _ = self.conn.warp_pointer(
                x11rb::NONE,
                self.root,
                0,
                0,
                0,
                0,
                (self.screen_w / 2) as i16,
                (self.screen_h / 2) as i16,
            );
            let _ = self.conn.grab_pointer(
                false,
                self.root,
                EventMask::POINTER_MOTION | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
                x11rb::NONE,
                x11rb::NONE,
                x11rb::CURRENT_TIME,
            );
            let _ = self.conn.grab_keyboard(
                false,
                self.root,
                x11rb::CURRENT_TIME,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            );
            let _ = self.conn.flush();
        }

        fn ungrab_input(&mut self) {
            let _ = self.conn.ungrab_pointer(x11rb::CURRENT_TIME);
            let _ = self.conn.ungrab_keyboard(x11rb::CURRENT_TIME);
            if self.cursor_hidden {
                let _ = xfixes::show_cursor(&self.conn, self.root);
                self.cursor_hidden = false;
            }
            let _ = self.conn.flush();
        }

        fn normalized_cursor_along_edge(&self, edge: Option<ScreenEdge>) -> f32 {
            let Some(e) = edge else { return 0.5 };
            let Ok(Ok(qp)) = self.conn.query_pointer(self.root).map(|c| c.reply()) else {
                return 0.5;
            };
            let w = (self.screen_w as f32).max(1.0);
            let h = (self.screen_h as f32).max(1.0);
            match e {
                ScreenEdge::Left | ScreenEdge::Right => (qp.root_y as f32 / h).clamp(0.0, 1.0),
                ScreenEdge::Top | ScreenEdge::Bottom => (qp.root_x as f32 / w).clamp(0.0, 1.0),
            }
        }

        fn local_edge_point(&self, edge: ScreenEdge, pos: f32) -> (i16, i16) {
            let w = (self.screen_w as f32).max(1.0);
            let h = (self.screen_h as f32).max(1.0);
            let p = pos.clamp(0.0, 1.0);
            match edge {
                ScreenEdge::Left => (0, (p * (h - 1.0)) as i16),
                ScreenEdge::Right => ((w - 1.0).max(0.0) as i16, (p * (h - 1.0)) as i16),
                ScreenEdge::Top => ((p * (w - 1.0)) as i16, 0),
                ScreenEdge::Bottom => ((p * (w - 1.0)) as i16, (h - 1.0).max(0.0) as i16),
            }
        }

        fn switch_to(&mut self, target_id: &str, from_edge: Option<ScreenEdge>) {
            self.switch_to_with_pos(target_id, from_edge, None);
        }

        fn switch_to_with_pos(
            &mut self,
            target_id: &str,
            from_edge: Option<ScreenEdge>,
            from_pos: Option<f32>,
        ) {
            let (role, target, edge_mask) = {
                let s = self.settings.lock().unwrap();
                let tgt = s.topology.find(target_id).cloned();
                let mask = tgt
                    .as_ref()
                    .map(|d| s.topology.edge_mask_for(&d.id))
                    .unwrap_or(0);
                (s.role, tgt, mask)
            };
            if role != DeviceRole::Server {
                self.refresh_snapshot(Some("Only the Server (Host) can switch devices"));
                return;
            }
            let Some(target) = target else { return };

            if matches!(target.transport, DeviceTransport::LocalHost) {
                let entry = from_edge.map(|e| (e.opposite(), from_pos));
                self.return_local_with_entry("Returned to Linux Mint", entry);
                return;
            }
            let mut next_relay: Option<String> = None;
            match &target.transport {
                DeviceTransport::BluetoothHid => {
                    if let Some(win_id) = self.lan.find_connected_peer_by_os(DeviceOs::Windows) {
                        next_relay = Some(win_id);
                    } else {
                        self.refresh_snapshot(Some(
                            "Connect Windows PC on LAN to control iPad from Linux",
                        ));
                        return;
                    }
                }
                DeviceTransport::LanPeer { host, .. } => {
                    if !self.lan.is_peer_connected(&target.id) {
                        self.refresh_snapshot(Some(&format!(
                            "Waiting for {} ({host}) — ensure EEAAO is open with same PIN",
                            target.name
                        )));
                        return;
                    }
                }
                DeviceTransport::LocalHost => {}
            }

            let was_local = !self.is_remote();
            if !was_local {
                self.send_out_packet(LanPacket::Leave);
            }

            let pos_norm = if was_local {
                self.normalized_cursor_along_edge(from_edge)
            } else {
                from_pos.unwrap_or_else(|| self.normalized_cursor_along_edge(from_edge))
            };
            if was_local {
                if let Some(edge) = from_edge {
                    self.local_exit = Some((edge, pos_norm));
                }
            }
            self.esc_counter.reset();
            self.local_edge = None;
            self.local_edge_guard.reset();
            self.last_edge_switch_ms = self.now_ms();
            self.physical_mods = 0;
            self.down_keycodes.clear();

            self.active_id = target.id.clone();
            self.active_os = target.os;
            self.active_transport = target.transport.clone();
            self.via_relay_id = next_relay;

            let edge = from_edge.unwrap_or(ScreenEdge::Right);
            self.send_out_packet(LanPacket::Enter {
                from_edge: edge,
                pos_norm,
            });
            self.send_out_packet(LanPacket::ActiveEdges(edge_mask));
            self.grab_input();
            let msg = if self.via_relay_id.is_some() {
                format!("Controlling {} (via Windows BLE bridge)", target.name)
            } else {
                format!("Controlling {}", target.name)
            };
            self.refresh_snapshot(Some(&msg));
        }

        fn return_local(&mut self, reason: &str) {
            self.return_local_with_entry(reason, None);
        }

        fn return_local_with_entry(
            &mut self,
            reason: &str,
            entry: Option<(ScreenEdge, Option<f32>)>,
        ) {
            if !self.is_remote() {
                if self.cursor_hidden {
                    let _ = xfixes::show_cursor(&self.conn, self.root);
                    self.cursor_hidden = false;
                }
                return;
            }
            self.send_out_packet(LanPacket::Leave);
            self.ungrab_input();
            self.active_id = self.local_id();
            self.active_os = DeviceOs::Linux;
            self.active_transport = DeviceTransport::LocalHost;
            self.via_relay_id = None;
            self.physical_mods = 0;
            self.down_keycodes.clear();
            self.esc_counter.reset();
            self.local_edge = None;
            self.local_edge_guard.reset();
            self.last_edge_switch_ms = self.now_ms();

            // Re-enter from the edge/point where control was handed back,
            // falling back to where this PC was last left.
            let restored = entry
                .map(|(e, p)| (e, p.unwrap_or(0.5)))
                .or_else(|| self.local_exit.take());
            self.local_exit = None;
            if let Some((e, p)) = restored {
                let (px, py) = self.local_edge_point(e, p);
                let _ = self
                    .conn
                    .warp_pointer(x11rb::NONE, self.root, 0, 0, 0, 0, px, py);
                let _ = self.conn.flush();
            }
            self.refresh_snapshot(Some(reason));
        }

        fn send_out_packet(&self, pkt: LanPacket) {
            if let Some(ref relay_id) = self.via_relay_id {
                let _ = self.lan.send_to_device(
                    relay_id,
                    LanPacket::RelayToTarget {
                        target_id: self.active_id.clone(),
                        inner: Box::new(pkt),
                    },
                );
            } else if self.is_remote() {
                let _ = self.lan.send_to_device(&self.active_id, pkt);
            }
        }

        fn toggle_next(&mut self) {
            if self.is_remote() {
                self.return_local("Returned to Linux Mint via shortcut");
                return;
            }
            let has_bridge = self.lan.find_connected_peer_by_os(DeviceOs::Windows).is_some();
            let first = {
                let s = self.settings.lock().unwrap();
                s.topology
                    .devices
                    .iter()
                    .find(|d| {
                        matches!(d.transport, DeviceTransport::LanPeer { .. })
                            || (has_bridge && matches!(d.transport, DeviceTransport::BluetoothHid))
                    })
                    .map(|d| d.id.clone())
            };
            if let Some(id) = first {
                self.switch_to(&id, None);
            }
        }

        fn send_consumer_tap(&self, bit: u8) {
            if self.is_remote() {
                self.send_out_packet(LanPacket::Consumer { bit, down: true });
            }
        }

        fn current_border_edge(&self, only_if_local_neighbor: bool) -> Option<ScreenEdge> {
            let Ok(Ok(qp)) = self.conn.query_pointer(self.root).map(|c| c.reply()) else {
                return None;
            };
            let s = self.settings.lock().unwrap();
            let edge = s.topology.hit_local_edge(
                qp.root_x as i32,
                qp.root_y as i32,
                0,
                0,
                self.screen_w as i32,
                self.screen_h as i32,
            )?;
            if only_if_local_neighbor {
                let lid = s.topology.local_id();
                if s.topology.step_edge(lid, edge).is_none() {
                    return None;
                }
            }
            Some(edge)
        }

        fn force_release_all_mods(&mut self) {
            let map = [
                0xFFE3u32, // Control_L
                0xFFE4u32, // Control_R
                0xFFE1u32, // Shift_L
                0xFFE2u32, // Shift_R
                0xFFE9u32, // Alt_L
                0xFFEAu32, // Alt_R
                0xFFEBu32, // Super_L
                0xFFECu32, // Super_R
            ];
            for sym in map {
                if let Some(kc) = self.keymap.keycode_for_sym(sym) {
                    let _ = xtest::fake_input(
                        &self.conn,
                        KEY_RELEASE_EVENT,
                        kc,
                        0,
                        self.root,
                        0,
                        0,
                        0,
                    );
                }
            }
            let _ = self.conn.flush();
            self.injected_mods = 0;
        }

        fn sync_x11_mods(&mut self, target_mods: u8) {
            let map = [
                (0x01u8, 0xFFE3u32), // Control_L
                (0x10u8, 0xFFE4u32), // Control_R
                (0x02u8, 0xFFE1u32), // Shift_L
                (0x20u8, 0xFFE2u32), // Shift_R
                (0x04u8, 0xFFE9u32), // Alt_L
                (0x40u8, 0xFFEAu32), // Alt_R
                (0x08u8, 0xFFEBu32), // Super_L
                (0x80u8, 0xFFECu32), // Super_R
            ];
            for (bit, sym) in map {
                let was = (self.injected_mods & bit) != 0;
                let now = (target_mods & bit) != 0;
                if was != now {
                    eeaao_core::applog::info(
                        "keyboard",
                        format!(
                            "client Linux mod {bit:02X} {} (mods={target_mods:02X})",
                            if now { "down" } else { "up" }
                        ),
                    );
                    if let Some(kc) = self.keymap.keycode_for_sym(sym) {
                        let ev_type = if now { KEY_PRESS_EVENT } else { KEY_RELEASE_EVENT };
                        let _ = xtest::fake_input(&self.conn, ev_type, kc, 0, self.root, 0, 0, 0);
                    }
                }
            }
            let _ = self.conn.flush();
            self.injected_mods = target_mods;
        }

        fn inject_consumer(&self, bit: u8) {
            let sym = match bit {
                ConsumerBits::VOL_UP => 0x1008FF13,
                ConsumerBits::VOL_DOWN => 0x1008FF11,
                ConsumerBits::MUTE => 0x1008FF12,
                ConsumerBits::PLAY_PAUSE => 0x1008FF14,
                ConsumerBits::NEXT => 0x1008FF17,
                ConsumerBits::PREV => 0x1008FF16,
                _ => return,
            };
            if let Some(kc) = self.keymap.keycode_for_sym(sym) {
                let _ = xtest::fake_input(&self.conn, KEY_PRESS_EVENT, kc, 0, self.root, 0, 0, 0);
                let _ = xtest::fake_input(&self.conn, KEY_RELEASE_EVENT, kc, 0, self.root, 0, 0, 0);
                let _ = self.conn.flush();
                return;
            }
            // Fallback straight to PipeWire / PulseAudio on Linux Mint 22.3
            let arg = match bit {
                ConsumerBits::VOL_UP => Some("5%+"),
                ConsumerBits::VOL_DOWN => Some("5%-"),
                ConsumerBits::MUTE => None,
                _ => return,
            };
            if let Some(step) = arg {
                let _ = std::process::Command::new("wpctl")
                    .args(["set-volume", "@DEFAULT_AUDIO_SINK@", step])
                    .spawn();
            } else {
                let _ = std::process::Command::new("wpctl")
                    .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
                    .spawn();
            }
        }

        fn poll_clipboard_changes(&mut self) {
            if !self.clip_dirty {
                return;
            }
            self.clip_dirty = false;
            if !self.settings.lock().unwrap().auto_clipboard_sync {
                return;
            }
            let now = self.now_ms();
            let suppress = self
                .suppress_clip_hash
                .is_some_and(|(_, until)| now <= until);
            let suppress_all = now <= self.suppress_all_clip_until;

            // 1. Check Nemo / GTK file copy (`x-special/gnome-copied-files` or `text/uri-list`)
            if let Some(files) = clipfiles_x11::try_read_x11_copied_files(
                &self.conn,
                self.helper_win,
                self.a_clip,
                self.a_gnome,
                self.a_prop,
            )
            .or_else(|| {
                clipfiles_x11::try_read_x11_copied_files(
                    &self.conn,
                    self.helper_win,
                    self.a_clip,
                    self.a_urilist,
                    self.a_prop,
                )
            }) {
                let c = ClipboardContent::Files(files);
                let h = hash_clip(&c);
                if h != self.last_clip_hash
                    && !(suppress && self.suppress_clip_hash.is_some_and(|(sh, _)| sh == h))
                    && !suppress_all
                {
                    self.last_clip_hash = h;
                    self.clip_seq += 1;
                    self.lan.broadcast_clipboard(self.clip_seq, c);
                }
                return;
            }

            // 2. Check plain text or RGBA image (PNG encoding runs off the X11 input thread)
            if let Ok(mut cb) = arboard::Clipboard::new() {
                if let Ok(text) = cb.get_text() {
                    if !text.is_empty() {
                        let c = ClipboardContent::Text(text);
                        let h = hash_clip(&c);
                        if h != self.last_clip_hash
                            && !(suppress && self.suppress_clip_hash.is_some_and(|(sh, _)| sh == h))
                            && !suppress_all
                        {
                            self.last_clip_hash = h;
                            self.clip_seq += 1;
                            self.lan.broadcast_clipboard(self.clip_seq, c);
                        }
                        return;
                    }
                }
                if let Ok(img) = cb.get_image() {
                    let w = img.width as u32;
                    let h_px = img.height as u32;
                    let rgba = img.bytes.into_owned();
                    let raw_h = hash_bytes(&rgba);
                    if raw_h != self.last_clip_hash && !suppress_all {
                        self.last_clip_hash = raw_h;
                        self.clip_seq += 1;
                        let seq = self.clip_seq;
                        let sup = if suppress {
                            self.suppress_clip_hash.map(|(sh, _)| sh)
                        } else {
                            None
                        };
                        let lan = Arc::clone(&self.lan);
                        std::thread::spawn(move || {
                            if let Some(ib) = image::RgbaImage::from_raw(w, h_px, rgba) {
                                let mut out = std::io::Cursor::new(Vec::new());
                                if ib.write_to(&mut out, image::ImageFormat::Png).is_ok() {
                                    let png = out.into_inner();
                                    let ph = hash_bytes(&png);
                                    if sup != Some(ph) {
                                        lan.broadcast_clipboard(seq, ClipboardContent::Png(png));
                                    }
                                }
                            }
                        });
                    }
                }
            }
        }

        fn handle_lan_inbound(&mut self, ev: LanInboundEvent) {
            let now = self.now_ms();
            match ev.kind {
                LanInboundKind::Connected {
                    peer_name,
                    peer_role,
                    ..
                } => {
                    {
                        let mut s = self.settings.lock().unwrap();
                        if s.role == DeviceRole::Client {
                            if peer_role == DeviceRole::Server {
                                if s.paired_host_id.as_deref() != Some(ev.peer_id.as_str()) {
                                    s.paired_host_id = Some(ev.peer_id.clone());
                                    s.paired_host_name = Some(peer_name.clone());
                                    let _ = s.save();
                                    self.pairing_seq += 1;
                                }
                            } else if s.paired_host_id.as_deref() == Some(ev.peer_id.as_str()) {
                                s.paired_host_id = None;
                                s.paired_host_name = None;
                                let _ = s.save();
                                self.pairing_seq += 1;
                            }
                        }
                    }
                    self.refresh_snapshot(Some(&format!(
                        "Connected to {peer_name} ({})",
                        peer_role.label()
                    )));
                }
                LanInboundKind::Disconnected => {
                    if (self.is_remote() && self.active_id == ev.peer_id)
                        || (self.via_relay_id.as_deref() == Some(ev.peer_id.as_str()))
                    {
                        self.return_local("Peer disconnected — returned to Linux Mint");
                    }
                    if self.controlled_by_peer.as_deref() == Some(&ev.peer_id) {
                        self.force_release_all_mods();
                        self.controlled_by_peer = None;
                        self.controlled_peer_name = None;
                        self.refresh_snapshot(None);
                    }
                }
                LanInboundKind::HostUnpaired => {
                    if self.is_remote() {
                        self.return_local("Unpaired by host");
                    }
                    self.force_release_all_mods();
                    self.controlled_by_peer = None;
                    self.controlled_peer_name = None;
                    {
                        let mut s = self.settings.lock().unwrap();
                        s.paired_host_id = None;
                        s.paired_host_name = None;
                        let _ = s.save();
                    }
                    self.pairing_seq += 1;
                    self.refresh_snapshot(Some("Host unpaired all devices — you can choose a new role"));
                }
                LanInboundKind::Enter {
                    from_edge,
                    pos_norm,
                } => {
                    // Start every session from a clean modifier state.
                    self.force_release_all_mods();
                    self.controlled_by_peer = Some(ev.peer_id);
                    self.controlled_peer_name = Some(ev.peer_host);
                    self.allowed_guest_edges = 0x0F;
                    self.guest_edge_guard.reset();
                    self.guest_last_edge = None;
                    let enter_edge = from_edge.opposite();
                    let w = self.screen_w as f64;
                    let h = self.screen_h as f64;
                    let (gx, gy) = match enter_edge {
                        ScreenEdge::Left => (2.0, (pos_norm as f64) * (h - 1.0)),
                        ScreenEdge::Right => ((w - 3.0).max(0.0), (pos_norm as f64) * (h - 1.0)),
                        ScreenEdge::Top => ((pos_norm as f64) * (w - 1.0), 2.0),
                        ScreenEdge::Bottom => ((pos_norm as f64) * (w - 1.0), (h - 3.0).max(0.0)),
                    };
                    self.guest_x = gx;
                    self.guest_y = gy;
                    let _ = xfixes::show_cursor(&self.conn, self.root);
                    let _ = self.conn.warp_pointer(
                        x11rb::NONE,
                        self.root,
                        0,
                        0,
                        0,
                        0,
                        gx as i16,
                        gy as i16,
                    );
                    let _ = self.conn.flush();
                    self.refresh_snapshot(Some("Controlled over LAN"));
                }
                LanInboundKind::ActiveEdges(mask) => {
                    self.allowed_guest_edges = mask;
                    self.guest_edge_guard.reset();
                }
                LanInboundKind::Leave => {
                    self.force_release_all_mods();
                    self.controlled_by_peer = None;
                    self.controlled_peer_name = None;
                    self.refresh_snapshot(Some("LAN controller left Linux Mint"));
                }
                LanInboundKind::MouseRel { dx, dy } => {
                    let speed = self.settings.lock().unwrap().pointer_speed as f64;
                    let sdx = dx as f64 * speed;
                    let sdy = dy as f64 * speed;
                    let max_x = (self.screen_w as f64 - 1.0).max(0.0);
                    let max_y = (self.screen_h as f64 - 1.0).max(0.0);
                    self.guest_x = (self.guest_x + sdx).clamp(0.0, max_x);
                    self.guest_y = (self.guest_y + sdy).clamp(0.0, max_y);
                    let _ = self.conn.warp_pointer(
                        x11rb::NONE,
                        self.root,
                        0,
                        0,
                        0,
                        0,
                        self.guest_x.round() as i16,
                        self.guest_y.round() as i16,
                    );
                    let _ = self.conn.flush();

                    if let Some(ref ctrl_id) = self.controlled_by_peer.clone() {
                        let edge_now = if self.guest_x <= 0.0 {
                            Some(ScreenEdge::Left)
                        } else if self.guest_x >= max_x {
                            Some(ScreenEdge::Right)
                        } else if self.guest_y <= 0.0 {
                            Some(ScreenEdge::Top)
                        } else if self.guest_y >= max_y {
                            Some(ScreenEdge::Bottom)
                        } else {
                            None
                        };
                        if edge_now != self.guest_last_edge {
                            self.guest_last_edge = edge_now;
                            self.guest_edge_guard.reset();
                        } else if let Some(edge) = edge_now {
                            if (self.allowed_guest_edges & edge.bit()) != 0 {
                                let (dist, ms, _, _) =
                                    self.settings.lock().unwrap().edge_push_level.thresholds();
                                if self.guest_edge_guard.observe_threshold(
                                    edge, sdx, sdy, now, true, ms, dist,
                                ) {
                                    let max_x = (self.screen_w as f32 - 1.0).max(1.0);
                                    let max_y = (self.screen_h as f32 - 1.0).max(1.0);
                                    let pos_norm = match edge {
                                        ScreenEdge::Left | ScreenEdge::Right => {
                                            (self.guest_y as f32 / max_y).clamp(0.0, 1.0)
                                        }
                                        ScreenEdge::Top | ScreenEdge::Bottom => {
                                            (self.guest_x as f32 / max_x).clamp(0.0, 1.0)
                                        }
                                    };
                                    let _ = self.lan.send_to_device(
                                        ctrl_id,
                                        LanPacket::EdgeReturn {
                                            edge,
                                            pos_norm: Some(pos_norm),
                                        },
                                    );
                                }
                            } else {
                                self.guest_edge_guard.reset();
                            }
                        }
                    }
                }
                LanInboundKind::MouseButton { button, down } => {
                    let ev_type = if down {
                        BUTTON_PRESS_EVENT
                    } else {
                        BUTTON_RELEASE_EVENT
                    };
                    let xbtn = proto_btn_to_x11(button);
                    let _ = xtest::fake_input(&self.conn, ev_type, xbtn, 0, self.root, 0, 0, 0);
                    let _ = self.conn.flush();
                }
                LanInboundKind::MouseScroll { dx, dy } => {
                    for _ in 0..dy.abs().min(10) {
                        let btn = if dy > 0 { 4u8 } else { 5u8 };
                        let _ = xtest::fake_input(
                            &self.conn,
                            BUTTON_PRESS_EVENT,
                            btn,
                            0,
                            self.root,
                            0,
                            0,
                            0,
                        );
                        let _ = xtest::fake_input(
                            &self.conn,
                            BUTTON_RELEASE_EVENT,
                            btn,
                            0,
                            self.root,
                            0,
                            0,
                            0,
                        );
                    }
                    for _ in 0..dx.abs().min(10) {
                        let btn = if dx > 0 { 7u8 } else { 6u8 };
                        let _ = xtest::fake_input(
                            &self.conn,
                            BUTTON_PRESS_EVENT,
                            btn,
                            0,
                            self.root,
                            0,
                            0,
                            0,
                        );
                        let _ = xtest::fake_input(
                            &self.conn,
                            BUTTON_RELEASE_EVENT,
                            btn,
                            0,
                            self.root,
                            0,
                            0,
                            0,
                        );
                    }
                    let _ = self.conn.flush();
                }
                LanInboundKind::Key {
                    source_os,
                    hid_usage,
                    hid_mods,
                    down,
                } => {
                    let mode = self.settings.lock().unwrap().layout_mode;
                    let mapped = remap_modifiers(hid_mods, source_os, DeviceOs::Linux, mode);
                    self.sync_x11_mods(mapped);
                    if hid_usage != 0 {
                        if let Some(ks) = hid_usage_to_x11_keysym(hid_usage) {
                            if let Some(kc) = self.keymap.keycode_for_sym(ks) {
                                let ev_type = if down {
                                    KEY_PRESS_EVENT
                                } else {
                                    KEY_RELEASE_EVENT
                                };
                                let _ = xtest::fake_input(
                                    &self.conn, ev_type, kc, 0, self.root, 0, 0, 0,
                                );
                                let _ = self.conn.flush();
                            }
                        }
                    }
                }
                LanInboundKind::Consumer { bit, down } => {
                    if down {
                        self.inject_consumer(bit);
                    }
                }
                LanInboundKind::Clipboard(c) => {
                    let h = hash_clip(&c);
                    self.last_clip_hash = h;
                    self.suppress_clip_hash = Some((h, now + 2200));
                    // Never echo our own clipboard write back to peers.
                    self.suppress_all_clip_until = now + 1500;
                    match c {
                        ClipboardContent::Text(txt) => {
                            std::thread::spawn(move || {
                                if let Ok(mut cb) = arboard::Clipboard::new() {
                                    let _ = cb.set_text(txt);
                                }
                            });
                            self.refresh_snapshot(Some("Clipboard text synced from LAN"));
                        }
                        ClipboardContent::Png(png) => {
                            std::thread::spawn(move || {
                                if let Ok(dyn_img) = image::load_from_memory(&png) {
                                    let rgba = dyn_img.to_rgba8();
                                    let (w, hp) = rgba.dimensions();
                                    if let Ok(mut cb) = arboard::Clipboard::new() {
                                        let _ = cb.set_image(arboard::ImageData {
                                            width: w as usize,
                                            height: hp as usize,
                                            bytes: std::borrow::Cow::Owned(rgba.into_raw()),
                                        });
                                    }
                                }
                            });
                            self.refresh_snapshot(Some("Clipboard image synced from LAN"));
                        }
                        ClipboardContent::Files(paths) => {
                            let n = paths.len();
                            clipfiles_x11::set_x11_copied_files(paths);
                            self.refresh_snapshot(Some(&format!(
                                "Copied {n} file(s) from LAN — press Ctrl+V in Nemo to paste"
                            )));
                        }
                    }
                }
                LanInboundKind::EdgeReturn { edge, pos_norm } => {
                    if self.is_remote() {
                        let next = {
                            let s = self.settings.lock().unwrap();
                            if s.role == DeviceRole::Server {
                                s.topology
                                    .step_edge(&self.active_id, edge)
                                    .map(|d| d.id.clone())
                            } else {
                                None
                            }
                        };
                        if let Some(nid) = next {
                            self.switch_to_with_pos(&nid, Some(edge), pos_norm);
                        }
                    }
                }
                LanInboundKind::RelayToTarget { .. } => {}
            }
        }

        fn process_x11_events(&mut self) {
            let now = self.now_ms();
            let (role, enabled, push_level, ptr_speed) = {
                let s = self.settings.lock().unwrap();
                (s.role, s.edge_switching, s.edge_push_level, s.pointer_speed as f64)
            };
            let (local_dist, local_ms, _, _) = push_level.thresholds();
            let cx = (self.screen_w / 2) as i16;
            let cy = (self.screen_h / 2) as i16;
            let mut last_x = cx;
            let mut last_y = cy;
            let mut accum_dx = 0i32;
            let mut accum_dy = 0i32;
            let mut moved_remote = false;
            let send_motion_only = |rt: &Self, dx: &mut i32, dy: &mut i32| {
                if *dx != 0 || *dy != 0 {
                    let sdx = (*dx as f64 * ptr_speed).round() as i32;
                    let sdy = (*dy as f64 * ptr_speed).round() as i32;
                    if sdx != 0 || sdy != 0 {
                        rt.send_out_packet(LanPacket::MouseRel { dx: sdx, dy: sdy });
                    }
                    *dx = 0;
                    *dy = 0;
                }
            };

            while let Ok(Some(ev)) = self.conn.poll_for_event() {
                match ev {
                    Event::XfixesSelectionNotify(_) => {
                        self.clip_dirty = true;
                    }
                    Event::XinputRawMotion(rm)
                        if !self.is_remote() && enabled && role == DeviceRole::Server =>
                    {
                        if now.saturating_sub(self.last_edge_switch_ms) < 850 {
                            continue;
                        }
                        let mut dx = 0.0f64;
                        let mut dy = 0.0f64;
                        let mut idx = 0usize;
                        let mask = rm.valuator_mask.first().copied().unwrap_or(0);
                        if (mask & 1) != 0 {
                            if let Some(v) = rm.axisvalues_raw.get(idx) {
                                dx = v.integral as f64 + (v.frac as f64 / 4294967296.0);
                            }
                            idx += 1;
                        }
                        if (mask & 2) != 0 {
                            if let Some(v) = rm.axisvalues_raw.get(idx) {
                                dy = v.integral as f64 + (v.frac as f64 / 4294967296.0);
                            }
                        }
                        let edge_now = self.current_border_edge(true);
                        if edge_now != self.local_edge {
                            self.local_edge = edge_now;
                            self.local_edge_guard.reset();
                        } else if let Some(edge) = edge_now {
                            if self.local_edge_guard.observe_threshold(
                                edge, dx, dy, now, true, local_ms, local_dist,
                            ) {
                                let target_id = {
                                    let s = self.settings.lock().unwrap();
                                    let lid = s.topology.local_id();
                                    s.topology.step_edge(lid, edge).map(|d| d.id.clone())
                                };
                                if let Some(tid) = target_id {
                                    self.switch_to(&tid, Some(edge));
                                }
                            }
                        }
                    }
                    Event::MotionNotify(mn) if self.is_remote() => {
                        if mn.root_x == cx && mn.root_y == cy {
                            last_x = cx;
                            last_y = cy;
                        } else {
                            accum_dx += (mn.root_x - last_x) as i32;
                            accum_dy += (mn.root_y - last_y) as i32;
                            last_x = mn.root_x;
                            last_y = mn.root_y;
                            moved_remote = true;
                        }
                    }
                    Event::ButtonPress(bp) | Event::ButtonRelease(bp) if self.is_remote() => {
                        send_motion_only(self, &mut accum_dx, &mut accum_dy);
                        let down = bp.response_type == BUTTON_PRESS_EVENT;
                        if (1..=3).contains(&bp.detail) {
                            self.send_out_packet(LanPacket::MouseButton {
                                button: x11_btn_to_proto(bp.detail),
                                down,
                            });
                        } else if down && (4..=7).contains(&bp.detail) {
                            let (dx, dy) = match bp.detail {
                                4 => (0, 1),
                                5 => (0, -1),
                                6 => (-1, 0),
                                7 => (1, 0),
                                _ => (0, 0),
                            };
                            self.send_out_packet(LanPacket::MouseScroll { dx, dy });
                        }
                    }
                    Event::KeyPress(kp) | Event::KeyRelease(kp) if self.is_remote() => {
                        send_motion_only(self, &mut accum_dx, &mut accum_dy);
                        let down = kp.response_type == KEY_PRESS_EVENT;
                        let was_down = !self.down_keycodes.insert(kp.detail);
                        if !down {
                            self.down_keycodes.remove(&kp.detail);
                        }
                        if let Some(ks) = self.keymap.base_sym_for_keycode(kp.detail) {
                            if down
                                && !was_down
                                && self
                                    .esc_counter
                                    .record_press(if ks == 0xFF1B { 0x1B } else { 0 }, now)
                            {
                                self.return_local("Returned to Linux Mint (Esc × 3)");
                                continue;
                            }
                            if let Some(cbit) = x11_keysym_to_consumer_bit(ks) {
                                if down {
                                    self.send_consumer_tap(cbit);
                                }
                                continue;
                            }
                            if let Some((mod_bit, usage)) = x11_keysym_to_hid(ks) {
                                if mod_bit != 0 {
                                    if down {
                                        self.physical_mods |= mod_bit;
                                    } else {
                                        self.physical_mods &= !mod_bit;
                                    }
                                }
                                if down
                                    && !was_down
                                    && usage == 0x14
                                    && (self.physical_mods & 0x11) != 0
                                    && (self.physical_mods & 0x22) != 0
                                {
                                    self.return_local("Returned to Linux Mint (Ctrl+Shift+Q)");
                                    continue;
                                }
                                self.send_out_packet(LanPacket::Key {
                                    source_os: DeviceOs::Linux,
                                    hid_usage: usage,
                                    hid_mods: self.physical_mods,
                                    down,
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
            if self.is_remote() {
                send_motion_only(self, &mut accum_dx, &mut accum_dy);
                if moved_remote {
                    let _ = self
                        .conn
                        .warp_pointer(x11rb::NONE, self.root, 0, 0, 0, 0, cx, cy);
                    let _ = self.conn.flush();
                }
            }
        }

        fn step(&mut self) -> bool {
            let mut pending_mouse: Option<LanInboundEvent> = None;
            let flush_pending_mouse = |rt: &mut Self, pm: &mut Option<LanInboundEvent>| {
                if let Some(ev) = pm.take() {
                    rt.handle_lan_inbound(ev);
                }
            };
            while let Ok(cmd) = self.cmd_rx.try_recv() {
                match cmd {
                    LinuxCommand::LanEvent(mut ev) => {
                        if let LanInboundKind::MouseRel { dx, dy } = ev.kind {
                            if let Some(ref mut prev) = pending_mouse {
                                if prev.peer_id == ev.peer_id {
                                    if let LanInboundKind::MouseRel { dx: pdx, dy: pdy } = prev.kind
                                    {
                                        prev.kind = LanInboundKind::MouseRel {
                                            dx: pdx + dx,
                                            dy: pdy + dy,
                                        };
                                        continue;
                                    }
                                }
                                flush_pending_mouse(self, &mut pending_mouse);
                            }
                            ev.kind = LanInboundKind::MouseRel { dx, dy };
                            pending_mouse = Some(ev);
                        } else {
                            flush_pending_mouse(self, &mut pending_mouse);
                            self.handle_lan_inbound(ev);
                        }
                    }
                    other => {
                        flush_pending_mouse(self, &mut pending_mouse);
                        match other {
                            LinuxCommand::SwitchTo(id) => self.switch_to(&id, None),
                            LinuxCommand::ReturnLocal(r) => self.return_local(&r),
                            LinuxCommand::ToggleNext => self.toggle_next(),
                            LinuxCommand::SendConsumerTap(b) => self.send_consumer_tap(b),
                            LinuxCommand::Shutdown => {
                                self.return_local("Shutting down");
                                self.stop.store(true, Ordering::SeqCst);
                                return false;
                            }
                            LinuxCommand::LanEvent(_) => unreachable!(),
                        }
                    }
                }
            }
            flush_pending_mouse(self, &mut pending_mouse);
            self.process_x11_events();
            self.poll_clipboard_changes();
            if !self.is_remote() && self.settings.lock().unwrap().role == DeviceRole::Server {
                let edge_now = self.current_border_edge(true);
                if edge_now != self.local_edge {
                    self.local_edge = edge_now;
                    self.local_edge_guard.reset();
                }
            }
            !self.stop.load(Ordering::SeqCst)
        }
    }

    pub fn spawn_linux_engine(
        settings: AppSettings,
        lan: Arc<LanServiceHandle>,
    ) -> LinuxEngineHandle {
        let local_id = settings.topology.local_id().to_string();
        let settings_arc = Arc::new(Mutex::new(settings));
        let snapshot_arc = Arc::new(Mutex::new(LinuxStateSnapshot::default()));
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
        let stop_arc = Arc::new(AtomicBool::new(false));

        let s_t = Arc::clone(&settings_arc);
        let snap_t = Arc::clone(&snapshot_arc);
        let stop_t = Arc::clone(&stop_arc);

        std::thread::Builder::new()
            .name("eeaao-linux-x11".into())
            .spawn(move || {
                let Ok((conn, screen_num)) = x11rb::connect(None) else {
                    let mut snap = snap_t.lock().unwrap();
                    snap.last_event = "Could not connect to X11 display ($DISPLAY)".into();
                    return;
                };
                let screen = &conn.setup().roots[screen_num];
                let root = screen.root;
                let screen_w = screen.width_in_pixels;
                let screen_h = screen.height_in_pixels;
                lan.update_local_screen(screen_w as u32, screen_h as u32);

                let _ = xfixes::query_version(&conn, 5, 0);
                let _ = xtest::get_version(&conn, 2, 2);
                let _ = xinput::xi_query_version(&conn, 2, 0);
                let _ = xinput::xi_select_events(
                    &conn,
                    root,
                    &[XIEventMaskStruct {
                        deviceid: DeviceId::from(1u16), // AllMasterDevices
                        mask: vec![XIEventMask::RAW_MOTION],
                    }],
                );

                let helper_win = conn.generate_id().unwrap_or(0);
                let _ = conn.create_window(
                    x11rb::COPY_DEPTH_FROM_PARENT,
                    helper_win,
                    root,
                    0,
                    0,
                    1,
                    1,
                    0,
                    WindowClass::INPUT_OUTPUT,
                    0,
                    &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
                );
                let _ = conn.change_window_attributes(
                    helper_win,
                    &ChangeWindowAttributesAux::new(),
                );
                let a_clip = conn
                    .intern_atom(false, b"CLIPBOARD")
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|r| r.atom)
                    .unwrap_or(0);
                let a_gnome = conn
                    .intern_atom(false, b"x-special/gnome-copied-files")
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|r| r.atom)
                    .unwrap_or(0);
                let a_urilist = conn
                    .intern_atom(false, b"text/uri-list")
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|r| r.atom)
                    .unwrap_or(0);
                let a_prop = conn
                    .intern_atom(false, b"EEAAO_CLIP_BUF")
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|r| r.atom)
                    .unwrap_or(0);
                if a_clip != 0 {
                    let _ = xfixes::select_selection_input(
                        &conn,
                        helper_win,
                        a_clip,
                        SelectionEventMask::SET_SELECTION_OWNER,
                    );
                }
                let _ = conn.flush();

                let keymap = X11KeyMap::load(&conn);
                let mut rt = LinuxRuntime {
                    conn,
                    root,
                    helper_win,
                    a_clip,
                    a_gnome,
                    a_urilist,
                    a_prop,
                    screen_w,
                    screen_h,
                    keymap,
                    settings: s_t,
                    lan,
                    snapshot: snap_t,
                    cmd_rx,
                    stop: stop_t,
                    start: Instant::now(),
                    active_id: local_id,
                    active_os: DeviceOs::Linux,
                    active_transport: DeviceTransport::LocalHost,
                    via_relay_id: None,
                    esc_counter: EscapeCounter::default(),
                    physical_mods: 0,
                    down_keycodes: BTreeSet::new(),
                    cursor_hidden: false,
                    local_edge: None,
                    local_edge_guard: SustainedEdgeGuard::default(),
                    last_edge_switch_ms: 0,
                    local_exit: None,
                    controlled_by_peer: None,
                    controlled_peer_name: None,
                    injected_mods: 0,
                    guest_x: (screen_w / 2) as f64,
                    guest_y: (screen_h / 2) as f64,
                    guest_last_edge: None,
                    guest_edge_guard: SustainedEdgeGuard::default(),
                    allowed_guest_edges: 0x0F,
                    pairing_seq: 0,
                    clip_seq: 1,
                    last_clip_hash: 0,
                    suppress_clip_hash: None,
                    suppress_all_clip_until: 0,
                    clip_dirty: true,
                };
                rt.refresh_snapshot(Some(&format!(
                    "Linux X11 ready ({screen_w}x{screen_h})"
                )));

                while rt.step() {
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
                rt.ungrab_input();
            })
            .expect("Failed to spawn EEAAO Linux X11 engine");

        LinuxEngineHandle {
            settings: settings_arc,
            snapshot: snapshot_arc,
            cmd_tx,
            stop: stop_arc,
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux_x11::spawn_linux_engine;

#[cfg(not(target_os = "linux"))]
pub fn spawn_linux_engine(
    settings: AppSettings,
    _lan: Arc<LanServiceHandle>,
) -> LinuxEngineHandle {
    let (_tx, _rx) = std::sync::mpsc::channel();
    LinuxEngineHandle {
        settings: Arc::new(Mutex::new(settings)),
        snapshot: Arc::new(Mutex::new(LinuxStateSnapshot::default())),
        cmd_tx: _tx,
        stop: Arc::new(AtomicBool::new(false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x11_keysym_roundtrip_core_keys() {
        assert_eq!(x11_keysym_to_hid(0x0061), Some((0, 0x04))); // a
        assert_eq!(x11_keysym_to_hid(0xFFE3), Some((0x01, 0))); // Control_L
        assert_eq!(x11_keysym_to_hid(0xFFBE), Some((0, 0x3A))); // F1
        assert_eq!(
            x11_keysym_to_consumer_bit(0x1008FF13),
            Some(eeaao_core::ConsumerBits::VOL_UP)
        );
    }

    #[test]
    fn x11_mouse_button_mapping_swaps_middle_and_right() {
        // Protocol: 1=Left, 2=Right, 3=Middle; X11: 1=Left, 2=Middle, 3=Right
        assert_eq!(proto_btn_to_x11(1), 1);
        assert_eq!(proto_btn_to_x11(2), 3);
        assert_eq!(proto_btn_to_x11(3), 2);
        assert_eq!(x11_btn_to_proto(1), 1);
        assert_eq!(x11_btn_to_proto(3), 2);
        assert_eq!(x11_btn_to_proto(2), 3);
    }
}
